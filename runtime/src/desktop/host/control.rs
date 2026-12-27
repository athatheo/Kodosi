//! The control of a window as it goes from the agent to a person and back, and how it ends.

use std::{mem::DropGuard, time::Duration};

use ::desktop::{Client, Failure, Observation, Open, Outcome, VERSION, Window};
use kodosi_os::process::Identity;
use screen::{Binding, Catalog};
use tokio::time::{Instant, timeout};
use uuid::Uuid;

use super::{
    CALL, Caller, Desktop, Session, lock,
    operate::{self, HANDOFF_FRESH},
    run::{Geometry, Grant, WindowRun},
    viewer::Viewer,
};
use crate::{
    desktop::{DesktopActivity as Activity, DesktopCode as Code, DesktopPhase as Phase},
    local_host,
};

impl Session {
    /// Starts the helper for the window and gives the control to the agent, or to the owner who directs it.
    pub(super) async fn begin(
        &self,
        binding: &Binding,
        grant: &Grant,
        refresh: bool,
        director: Option<&Viewer>,
    ) -> Result<(), Code> {
        binding
            .fence(grant.generation, None)
            .await
            .map_err(|_| Code::TargetGone)?;
        let start = async {
            let (stream, app) = local_host::desktop::connect(
                &self.host.0.root,
                #[cfg(target_os = "linux")]
                binding.listing.login.as_deref().ok_or(Code::Unsupported)?,
            )
            .await
            .ok_or(Code::Unsupported)?;
            self.during(grant, |run| run.helped_by(app))
                .filter(|helped| *helped)
                .ok_or(Code::Refused)?;
            let window = Open {
                version: VERSION,
                window: Window {
                    pid: binding.target.pid,
                    id: binding.target.native,
                },
                generation: Uuid::now_v7().simple().to_string(),
                directed: director.is_some(),
            };
            let mut client =
                Client::open(stream, window)
                    .await
                    .map_err(|failure| match failure {
                        Failure::Refused => Code::PermissionRequired,
                        Failure::TargetGone => Code::TargetGone,
                        _ => Code::Unsupported,
                    })?;
            if !refresh {
                return Ok((client, None));
            }
            match client.call(operate::READ).await {
                Ok(Outcome::Observed { observation }) => Ok((client, Some(observation))),
                Ok(Outcome::Failed {
                    code: Failure::TargetGone,
                }) => Err(Code::TargetGone),
                _ => Err(Code::Refused),
            }
        };
        let (client, read) = tokio::select! {
            biased;
            () = grant.ended.cancelled() => return Err(Code::Refused),
            started = timeout(CALL, start) => started.map_err(|_| Code::Unsupported)??,
        };
        *self.host.0.worker.lock().await = Some(client);
        self.during(grant, |run| {
            let source = run.source().filter(|_| !run.expired());
            let source = source.ok_or(Code::TargetGone)?;
            if let Some(owner) = director {
                if !owner.present(&binding.listing.current.borrow().watchers) || !self.open() {
                    return Err(Code::Refused);
                }
                run.owner = Some(owner.clone());
            }
            run.state.phase = match director {
                Some(_) => Phase::Live,
                None => Phase::Agent,
            };
            if let Some(observation) = read {
                run.remember(&observation, &source);
                run.hand_off(observation);
                run.state.activity = Some(Activity::Inspect);
                run.state.result = Some(Code::Observed);
            }
            Ok(())
        })
        .unwrap_or(Err(Code::Refused))
    }

    /// Looks after the window until it ends: who looks at it, whether it still is there, and whether the
    /// owner touched it.
    pub(super) fn monitor(&self, id: &str, binding: &Binding) {
        let (session, id) = (self.clone(), id.to_owned());
        let mut catalog = binding.listing.current.clone();
        let mut before = catalog.borrow_and_update().clone();
        let mut screen = self.host.0.screen.state();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(1));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            let mut checked = Instant::now();
            loop {
                let gone = tokio::select! {
                    changed = catalog.changed() => changed.is_err().then_some(Code::TargetGone),
                    changed = screen.changed() => changed.is_err().then_some(Code::Refused),
                    _ = tick.tick() => None,
                };
                let now = catalog.borrow_and_update().clone();
                if let Some(reason) = now.stopped.then_some(Code::Stopped).or(gone) {
                    session.stop(|run| run.id == id, reason);
                    return;
                }
                let watchable = session.watchable();
                let looked = session.held(
                    |run| run.id == id && run.ends.is_none(),
                    |run| run.look(&now, &before, watchable, &mut checked),
                );
                match looked {
                    None => return,
                    Some(Looked::Fine) => {}
                    Some(Looked::Unsure(grant)) => session.check_view(grant),
                    Some(Looked::Interrupted(grant)) => {
                        let physical = now.physical != before.physical;
                        let obstructed = now.obstructed && now.interruption != before.interruption;
                        session.interrupt(&grant, physical, obstructed).await;
                    }
                }
                before = now;
            }
        });
    }

    /// Asks the helper whether the window still shows what the agent read.
    fn check_view(&self, grant: Grant) {
        let session = self.clone();
        tokio::spawn(async move {
            let Ok(mut worker) = session.host.0.worker.try_lock() else {
                return;
            };
            let Some(client) = worker.as_mut() else {
                return;
            };
            let idle = |run: &mut WindowRun| !run.inflight && run.view.is_some() && !run.expired();
            if session.during(&grant, idle) != Some(true) {
                return;
            }
            let checked = tokio::select! {
                biased;
                () = grant.ended.cancelled() => return,
                checked = timeout(CALL, client.check()) => checked.unwrap_or(Err(Failure::OutcomeUnknown)),
            };
            session.during(&grant, |run| match checked {
                Ok(()) => {}
                Err(Failure::StaleView) if run.view.is_some() => run.invalidate(),
                Err(Failure::StaleView) => {}
                Err(Failure::TargetGone) => drop(run.end(Code::TargetGone)),
                Err(_) => drop(run.end(Code::OutcomeUnknown)),
            });
        });
    }

    pub(super) async fn interrupt(&self, grant: &Grant, physical: bool, obstructed: bool) {
        let (run, generation) = (&grant.run, grant.generation);
        if physical && self.channel.origin.is_some() {
            // The person at a routed destination has no session UI to hand control back.
            // Do not give that decision to a spectator on the originating computer.
            self.stop(|held| held.id == *run, Code::Stopped);
        } else if physical {
            let local = Some(Viewer::Local);
            let _ = self.change(run, generation, Phase::Human, local).await;
        } else if self
            .change(run, generation, Phase::Paused, None)
            .await
            .is_ok()
            && obstructed
        {
            self.held(
                |held| held.is(run, generation + 1) && held.state.phase == Phase::Paused,
                |held| held.state.result = Some(Code::Obstructed),
            );
        }
    }

    /// Takes the control from whoever has it and gives it to the next one, unless something happened meanwhile.
    pub(super) async fn change(
        &self,
        run: &str,
        generation: u64,
        next: Phase,
        viewer: Option<Viewer>,
    ) -> Result<(), Code> {
        if !self.open() || viewer.as_ref().is_some_and(|viewer| !viewer.live()) {
            return Err(Code::Refused);
        }
        let given = self.held(
            |held| held.is(run, generation),
            |run| run.give_up(next, viewer.as_ref()),
        );
        let (binding, grant) = given.ok_or(Code::StaleView)??;
        let abandoned = self.guard(&grant, Code::OutcomeUnknown);
        let _transition = self.host.0.transitions.lock().await;
        // Whoever has the control by now: without certainty about the input, nobody keeps the window.
        let uncertain = || self.stop(|held| held.id == run, Code::OutcomeUnknown);
        if !self.host.drain().await {
            uncertain();
            return Err(Code::OutcomeUnknown);
        }
        self.during(&grant, |_| ()).ok_or(Code::Refused)?;
        if matches!(next, Phase::Agent | Phase::Live) {
            let director = viewer.as_ref().filter(|_| next == Phase::Live);
            let begun = self
                .begin(&binding, &grant, next == Phase::Agent, director)
                .await;
            DropGuard::dismiss(abandoned);
            if let Err(reason) = begun {
                self.during(&grant, |run| run.end(reason));
            }
            return begun;
        }
        let writer = viewer
            .as_ref()
            .filter(|_| next == Phase::Human)
            .and_then(Viewer::seat);
        if binding.fence(grant.generation, writer).await.is_err() {
            uncertain();
            return Err(Code::OutcomeUnknown);
        }
        let live = viewer.as_ref().is_none_or(Viewer::live);
        let changed = self.during(&grant, |run| {
            if live {
                run.owner = viewer;
                run.state.phase = next;
                run.watched_by(&binding.listing.current.borrow().watchers);
            }
        });
        changed.filter(|()| live).ok_or(Code::Refused)?;
        DropGuard::dismiss(abandoned);
        Ok(())
    }
}

impl Desktop {
    async fn drain(&self) -> bool {
        match self.0.worker.lock().await.take() {
            Some(client) => client.stop().await,
            None => true,
        }
    }

    /// Carries out that a window ends: the helper goes, then the window is free, and only then the place.
    pub(super) fn finish(&self, run: &mut WindowRun) {
        run.retire(Phase::Stopping);
        if let Some(route) = run.route.take() {
            route.end();
        }
        let binding = run.target.as_ref().map(|target| target.binding.clone());
        let host = self.clone();
        tokio::spawn(async move {
            let _transition = host.0.transitions.lock().await;
            let drained = host.drain().await;
            let released = match binding {
                Some(binding) => binding.end().await.is_ok(),
                None => true,
            };
            let certain = |reason: &Code| {
                drained && (released || matches!(reason, Code::TargetGone | Code::Stopped))
            };
            // The next window of this session must not start before this one said why it ended.
            let mut held = lock(&host.0.run);
            let Some(run) = held.take() else {
                return;
            };
            *lock(&run.channel.ended) =
                Some(run.ends.filter(certain).unwrap_or(Code::OutcomeUnknown));
            run.channel.revision.send_replace(None);
            run.stopped.cancel();
        });
    }
}

enum Looked {
    Fine,
    Unsure(Grant),
    Interrupted(Grant),
}

impl WindowRun {
    /// The helper that starts for this window. It must be the one from before and not the window's own program.
    fn helped_by(&mut self, app: Identity) -> bool {
        let Some(target) = &mut self.target else {
            return false;
        };
        let fits = target.app.is_none_or(|before| before == app)
            && target.process != app
            && target.source().is_some();
        if fits {
            target.app = Some(app);
        }
        fits
    }

    pub(super) fn hand_off(&mut self, observation: Observation) {
        if let Some(view) = &mut self.view {
            view.handoff = Some((Instant::now(), observation));
        }
    }

    /// Leaves the control for the next one, if that one may have it.
    fn give_up(&mut self, next: Phase, viewer: Option<&Viewer>) -> Result<(Binding, Grant), Code> {
        if !Viewer::may_change(self.state.phase, self.owner.as_ref(), next, viewer)
            || self.expired()
            || next == Phase::Agent && self.program == Caller::Takeover
        {
            return Err(Code::Refused);
        }
        let target = self.target.as_ref().ok_or(Code::TargetGone)?;
        let binding = target.binding.clone();
        if matches!(next, Phase::Human | Phase::Live)
            && let Some(viewer) = viewer
            && !viewer.present(&binding.listing.current.borrow().watchers)
        {
            return Err(Code::StaleView);
        }
        self.retire(Phase::Pausing);
        if next == Phase::Human {
            self.owner = viewer.cloned();
        }
        Ok((binding, self.grant()))
    }

    fn look(
        &mut self,
        now: &Catalog,
        before: &Catalog,
        watchable: bool,
        checked: &mut Instant,
    ) -> Looked {
        let source = self.source();
        if self.state.phase == Phase::Human
            && let Some(at) = now.last_input
        {
            self.active = self.active.max(at.into());
        }
        if self.expired() || source.is_none() || self.program == Caller::Peer && !watchable {
            self.end(if source.is_none() {
                Code::TargetGone
            } else {
                Code::Refused
            });
            return Looked::Fine;
        }
        self.state.watchable = watchable;
        self.watched_by(&now.watchers);
        self.offered.take_if(|offered| offered.expired());
        if let Some(view) = &mut self.view {
            view.handoff.take_if(|(at, _)| at.elapsed() > HANDOFF_FRESH);
            view.proposal.take_if(|proposal| proposal.expired());
            if source.as_ref().map(Geometry::of) != Some(view.geometry) {
                self.invalidate();
            }
        }
        let lost = self.owner.as_ref().is_some_and(|owner| {
            !owner.present(&now.watchers) || !watchable && matches!(owner, Viewer::Remote { .. })
        });
        let mut interrupted = now.interruption != before.interruption;
        if interrupted
            && matches!(self.state.phase, Phase::Human | Phase::Live)
            && matches!(self.owner, Some(Viewer::Local))
        {
            // The owner has the control already, so nobody has to give it up.
            if self.state.phase == Phase::Live {
                self.offered = None;
                self.forget_view();
                self.state.result = Some(Code::Interrupted);
            }
            self.active = Instant::now();
            interrupted = false;
        }
        if lost || interrupted {
            return Looked::Interrupted(self.grant());
        }
        let pause = match self.active.elapsed().as_secs() {
            0..=10 => 1,
            11..=60 => 2,
            _ => 5,
        };
        if self.state.phase != Phase::Agent
            || self.inflight
            || self.view.is_none()
            || (*checked).max(self.active).elapsed() < Duration::from_secs(pause)
        {
            return Looked::Fine;
        }
        *checked = Instant::now();
        Looked::Unsure(self.grant())
    }
}
