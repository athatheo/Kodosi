//! The owner who works in a window by voice or by pointing, in the place of the agent.

use std::sync::Arc;

use ::desktop::{Observation, Operation};
use screen::link::Window as Source;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{
    Session, lock,
    operate::{READ, Writer},
    run::WindowRun,
    viewer::Viewer,
    words::{FRESH, Proposal, rebind},
};
use crate::{
    agents::{
        Launcher,
        decisions::{Account, Decisions},
    },
    desktop::{
        DesktopCode as Code, DesktopIntent as Intent, DesktopPhase as Phase, DesktopReply as Reply,
        DesktopState as State, LiveControl,
    },
};

const MOST_CHOICES: usize = 9;

/// The controls that the owner may have meant. The model of the session may choose among them once.
pub(super) struct Offered {
    pub(super) viewer: Viewer,
    at: Instant,
    words: String,
    controls: Vec<LiveControl>,
    superseded: CancellationToken,
}

impl Offered {
    pub(super) fn expired(&self) -> bool {
        self.at.elapsed() > FRESH
    }
}

impl Drop for Offered {
    fn drop(&mut self) {
        self.superseded.cancel();
    }
}

impl WindowRun {
    pub(super) fn live_owner(&self, viewer: &Viewer, generation: u64) -> bool {
        self.state.phase == Phase::Live
            && self.state.generation == generation
            && self.owner.as_ref().is_some_and(|owner| owner.same(viewer))
            && self.target.as_ref().is_some_and(|target| {
                viewer.present(&target.binding.listing.current.borrow().watchers)
            })
    }

    /// The owner acts only on what was proposed for these words, and once.
    pub(super) fn proposed(&mut self, op: &Operation, source: &Source) -> bool {
        let stands = self.view_of(source).is_some();
        let proposal = self.view.as_mut().and_then(|view| view.proposal.take());
        match op {
            op if *op == READ => true,
            Operation::Act {
                control,
                change,
                expect: None,
            } => {
                stands
                    && proposal.is_some_and(|proposal| {
                        !proposal.expired()
                            && proposal.change == *change
                            && proposal.control(control).is_some()
                    })
            }
            _ => false,
        }
    }
}

impl Session {
    /// Lets the model of this account find the control that the owner means.
    pub(crate) fn decide_with(&self, launcher: &Arc<Launcher>, account: Option<Account>) {
        let mut decisions = lock(&self.channel.decisions);
        if decisions.as_ref().map(|known| &known.account) == account.as_ref() {
            return;
        }
        *decisions = account.map(|account| Arc::new(Decisions::new(launcher.clone(), account)));
        drop(decisions);
        self.held(|_| true, |run| run.offered = None);
    }

    /// The model that may still decide for this owner.
    fn decisions(&self, viewer: &Viewer) -> Option<Arc<Decisions>> {
        let allowed = viewer.live() && self.open() && self.channel.origin.is_none();
        lock(&self.channel.decisions).clone().filter(|_| allowed)
    }

    fn still_decides(&self, viewer: &Viewer, model: &Arc<Decisions>) -> bool {
        self.decisions(viewer)
            .is_some_and(|now| Arc::ptr_eq(&now, model))
    }

    pub(super) async fn decides(&self, viewer: &Viewer) -> State {
        let decisions = match self.decisions(viewer) {
            Some(model) => model.ready().await && self.still_decides(viewer, &model),
            None => false,
        };
        State {
            decisions,
            ..State::default()
        }
    }

    async fn read_view(
        &self,
        viewer: &Viewer,
        run: &str,
        generation: u64,
    ) -> Result<Observation, Code> {
        let request = Uuid::now_v7().to_string();
        let writer = Writer::Live(viewer, generation);
        match self.execute(writer, &request, run, READ).await? {
            Reply::Observed { observation } => Ok(observation),
            _ => Err(Code::StaleView),
        }
    }

    pub(super) async fn live_read(
        &self,
        viewer: &Viewer,
        run: &str,
        generation: u64,
        words: Option<&str>,
        previous: Option<&LiveControl>,
    ) -> Result<State, Code> {
        let observation = self.read_view(viewer, run, generation).await?;
        let read = |held: &WindowRun| {
            held.id == run
                && held.live_owner(viewer, generation)
                && !held.inflight
                && held.view.as_ref().is_some_and(|view| {
                    let known = |c: &::desktop::Control| view.controls.contains_key(&c.reference);
                    observation.controls.iter().all(known)
                })
        };
        let proposal =
            words.and_then(|words| Proposal::new(words, previous, &observation.controls));
        self.held(read, |held| {
            let mut state = held.visible(viewer, self.watchable());
            if let Some(proposal) = &proposal {
                proposal.present(&mut state);
            }
            if words.is_none() {
                held.hand_off(observation.clone());
            }
            if let Some(view) = &mut held.view {
                view.proposal = proposal;
            }
            state
        })
        .ok_or(Code::StaleView)
    }

    pub(super) async fn live_act(
        &self,
        viewer: &Viewer,
        run: &str,
        generation: u64,
        reference: &str,
    ) -> Result<(), Code> {
        let ready = |held: &WindowRun| {
            held.id == run && held.live_owner(viewer, generation) && !held.inflight
        };
        let interruption = |held: &WindowRun| {
            let target = held.target.as_ref()?;
            Some(target.binding.listing.current.borrow().interruption)
        };
        let (mut proposal, chosen, before) = self
            .held(ready, |held| {
                let source = held.source();
                let stands = source.is_some_and(|source| held.view_of(&source).is_some());
                let proposal = held.view.as_mut()?.proposal.take()?;
                let chosen = proposal.control(reference)?.clone();
                (stands && !proposal.expired()).then(|| (proposal, chosen, interruption(held)))
            })
            .flatten()
            .ok_or(Code::StaleView)?;
        // A control can change meaning while the owner is speaking. Rebind
        // on the native host, without another network or model round trip.
        let observation = self.read_view(viewer, run, generation).await?;
        let current = rebind(&observation.controls, &chosen)?;
        let action = Operation::Act {
            control: current.reference.clone(),
            change: proposal.change.clone(),
            expect: None,
        };
        let untouched = |held: &WindowRun| {
            let view = held.view.as_ref();
            ready(held)
                && view.is_some_and(|view| view.controls.contains_key(&current.reference))
                && interruption(held) == before
        };
        self.held(untouched, |held| {
            proposal.controls = vec![current.clone()];
            if let Some(view) = &mut held.view {
                view.proposal = Some(proposal);
            }
        })
        .ok_or(Code::StaleView)?;
        let request = Uuid::now_v7().to_string();
        let writer = Writer::Live(viewer, generation);
        self.execute(writer, &request, run, action).await.map(drop)
    }

    /// Keeps the controls that a read left open, for the model that the owner may ask next.
    pub(super) fn offer(&self, viewer: &Viewer, state: &State) {
        let (Some(run), Some(words)) = (&state.run, &state.target) else {
            return;
        };
        if !state.mine
            || state.phase != Phase::Live
            || state.controls.is_empty()
            || state.choice.is_some()
            || self.decisions(viewer).is_none()
        {
            return;
        }
        self.held(
            |held| held.is(run, state.generation),
            |held| {
                held.offered = Some(Offered {
                    viewer: viewer.clone(),
                    at: Instant::now(),
                    words: words.clone(),
                    controls: state.controls.clone(),
                    superseded: CancellationToken::new(),
                });
            },
        );
    }

    /// Let the session's model choose. Give it only the owner's words and the last control names
    /// offered by this computer. Exclude lists supplied by a device.
    pub(super) async fn live_choose(
        &self,
        viewer: &Viewer,
        run: &str,
        generation: u64,
        basis: &str,
    ) -> Result<State, Code> {
        let model = self.decisions(viewer).ok_or(Code::Unsupported)?;
        let offered = self.held(
            |held| held.is(run, generation),
            |held| {
                let offered = held.offered.as_mut().filter(|offered| {
                    let first = offered.controls.first();
                    offered.viewer.same(viewer)
                        && !offered.expired()
                        && first.is_some_and(|control| control.reference == basis)
                })?;
                Some((
                    std::mem::take(&mut offered.words),
                    std::mem::take(&mut offered.controls),
                    offered.at + FRESH,
                    offered.superseded.clone(),
                ))
            },
        );
        let (words, mut controls, expires, superseded) =
            offered.flatten().ok_or(Code::StaleView)?;
        let mut state = match self.route() {
            Some(route) => route.owner(viewer, Intent::State {}).await?,
            None => self.state(viewer),
        };
        if !state.mine
            || state.phase != Phase::Live
            || state.run.as_deref() != Some(run)
            || state.generation != generation
            || !self.still_decides(viewer, &model)
        {
            return Err(Code::StaleView);
        }
        if controls.len() > MOST_CHOICES {
            let said = words.to_lowercase();
            controls.retain(|control| {
                let label = control.label.to_lowercase();
                label
                    .split_whitespace()
                    .any(|word| word.len() > 2 && said.contains(word))
            });
        }
        if (1..=MOST_CHOICES).contains(&controls.len()) {
            let labels = controls.iter().map(|control| control.label.clone());
            let choice = tokio::select! {
                biased;
                () = superseded.cancelled() => return Err(Code::StaleView),
                () = tokio::time::sleep_until(expires) => return Err(Code::StaleView),
                choice = model.choose(words, labels.collect()) => choice,
            };
            if !self.still_decides(viewer, &model) || Instant::now() >= expires {
                return Err(Code::StaleView);
            }
            state.choice = choice
                .and_then(|index| controls.get(index))
                .map(|control| control.reference.clone());
        }
        Ok(state)
    }
}
