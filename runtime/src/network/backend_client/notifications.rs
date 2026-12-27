//! Follows what changes on the server, and reads again only what is new.

use std::collections::{BTreeMap, BTreeSet};

use uuid::Uuid;

use super::{
    BackendClient, Credentials, Duration, Error, Result, invalid,
    pass::Over,
    projects::Lookups,
    terminal_connections::{self, Wait},
    wire::{Change, Elsewhere, Notice, TerminalNotice},
};
use crate::network::{Backoff, Moment, NetworkEvent};

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Scope {
    All,
    Projects(BTreeSet<Uuid>),
}

#[derive(Debug, Default)]
pub(super) struct Waiting {
    surfaces: BTreeSet<&'static str>,
    projects: Option<Scope>,
    marks: BTreeMap<Uuid, bool>,
    content: BTreeMap<Uuid, Option<u64>>,
    terminals: BTreeMap<Uuid, TerminalNotice>,
    hosts: Option<Vec<String>>,
    elsewhere: Option<Elsewhere>,
    reported: BTreeMap<&'static str, String>,
}

impl Waiting {
    fn take(&mut self, notice: Notice) -> Result<()> {
        match notice {
            Notice::Changed(change) => self.add(&change),
            Notice::Terminal(terminal) => {
                if !self.surfaces.contains("sessions") {
                    self.terminals.insert(terminal.session, terminal);
                }
                Ok(())
            }
            Notice::Hosts(hosts) => {
                self.hosts = Some(hosts);
                Ok(())
            }
            Notice::Elsewhere(elsewhere) => {
                self.elsewhere = Some(elsewhere);
                Ok(())
            }
        }
    }

    pub(super) fn add(&mut self, change: &Change) -> Result<()> {
        match change.surface.as_str() {
            "devices" => self.surfaces.insert("devices"),
            "friends" => self.surfaces.insert("friends"),
            "sessions" => {
                self.terminals.clear();
                self.surfaces.insert("sessions")
            }
            "projects" => {
                match (change.project, &mut self.projects) {
                    (Some(project), Some(Scope::Projects(projects))) => {
                        projects.insert(project);
                    }
                    (Some(project), projects @ None) => {
                        *projects = Some(Scope::Projects(BTreeSet::from([project])));
                    }
                    (Some(_), Some(Scope::All)) => {}
                    (None, projects) => *projects = Some(Scope::All),
                }
                true
            }
            "projectRead" | "projectUnread" => {
                let project = change
                    .project
                    .ok_or_else(|| invalid("The mark has no project."))?;
                self.marks
                    .insert(project, change.surface == "projectUnread");
                true
            }
            "projectContent" => {
                let project = change
                    .project
                    .ok_or_else(|| invalid("A project change does not name its project."))?;
                let wanted = self.content.entry(project).or_insert(change.sequence);
                *wanted = wanted
                    .zip(change.sequence)
                    .map(|(known, new)| known.max(new));
                true
            }
            _ => return Err(invalid("Unsupported notification surface.")),
        };
        Ok(())
    }

    fn is_empty(&self) -> bool {
        self.surfaces.is_empty()
            && self.projects.is_none()
            && self.marks.is_empty()
            && self.content.is_empty()
            && self.terminals.is_empty()
            && self.hosts.is_none()
            && self.elsewhere.is_none()
    }

    fn told_at_once(&mut self, network: &BackendClient, admitted: &Credentials) {
        for (project, unread) in std::mem::take(&mut self.marks) {
            network.emit_as(admitted, NetworkEvent::ProjectMark { project, unread });
        }
        if let Some(hosts) = self.hosts.take() {
            network.emit_hosts(admitted, Some(hosts));
        }
        if let Some(elsewhere) = self.elsewhere.take() {
            network.emit_as(admitted, NetworkEvent::Elsewhere(Some(elsewhere)));
        }
    }
}

fn retried(error: &Error) -> bool {
    error.unanswered() || matches!(error, Error::Backend { status: 409, .. })
}

fn ends_connection(error: &Error) -> bool {
    let refused = matches!(
        error,
        Error::Stale
            | Error::EnrollmentRequired
            | Error::UpdateRequired
            | Error::ServerOutdated
            | Error::Backend {
                status: 401 | 403,
                ..
            }
    );
    refused || Over::of(&error).is_some()
}

impl BackendClient {
    pub(super) async fn start_notifications(&self) -> Result<()> {
        let credentials = self.credentials()?;
        if !credentials.enrolled {
            return Ok(());
        }
        self.register_project_key(&credentials).await?;
        let cancel = credentials.account.lifetime.child_token();
        {
            let notices = &mut credentials.account.state().notices;
            if notices.as_ref().is_some_and(|other| !other.is_cancelled()) {
                return Ok(());
            }
            *notices = Some(cancel.clone());
        }
        let network = self.clone();
        tokio::spawn(async move {
            cancel
                .run_until_cancelled(network.stay_connected(&credentials))
                .await;
            cancel.cancel();
        });
        Ok(())
    }

    /// Keeps the connection of this device to the server, unless the app is in the background.
    async fn stay_connected(&self, admitted: &Credentials) {
        let link = &self.inner.link;
        loop {
            link.until_background(false).await;
            let _wanted = link.want();
            tokio::select! {
                biased;
                () = link.until_background(true) => {}
                () = self.connect_again(admitted) => return,
            }
        }
    }

    /// Connects again after each end, until this device is not approved any more.
    async fn connect_again(&self, admitted: &Credentials) {
        let mut backoff = Backoff::between(Duration::from_secs(1), Duration::from_secs(15));
        let mut hurried = false;
        let mut failure = crate::diagnostics::Repeats::new();
        while self.credentials().is_ok_and(|current| current.enrolled) {
            let started = Moment::now();
            let result = self.notification_connection(admitted).await;
            // The link can break while no app is there to report a change of network.
            self.inner.http.forget_connections();
            if started.monotonic.elapsed() >= terminal_connections::STABLE_CONNECTION
                || started.slept_until(Moment::now())
            {
                backoff.worked();
                hurried = false;
                failure.worked();
            }
            if let Err(error) = result
                && failure.new_failure(&error)
            {
                tracing::warn!(%error, "notification stream interrupted");
            }
            // Whoever needs the connection hurries it once, and then lets it take its time.
            let link = &self.inner.link;
            let ended = link.wait_to_reconnect(backoff.wait(), !hurried).await;
            hurried = ended == Wait::Needed;
            if ended == Wait::Anew {
                backoff.worked();
            }
        }
    }

    async fn notification_connection(&self, admitted: &Credentials) -> Result<()> {
        let credentials = self.credentials()?;
        admitted.check()?;
        let (sender, mut notices) = tokio::sync::mpsc::unbounded_channel::<Notice>();
        let refresh = async {
            let mut waiting = Waiting::default();
            let mut retry = None;
            let mut backoff = Backoff::new();
            loop {
                if waiting.is_empty() {
                    let Some(notice) = notices.recv().await else {
                        return Ok(());
                    };
                    waiting.take(notice)?;
                }
                if let Some(at) = retry {
                    loop {
                        tokio::select! {
                            notice = notices.recv() => match notice {
                                Some(notice) => waiting.take(notice)?,
                                None => return Ok(()),
                            },
                            () = tokio::time::sleep_until(at) => break,
                        }
                        waiting.told_at_once(self, admitted);
                    }
                }
                while let Ok(notice) = notices.try_recv() {
                    waiting.take(notice)?;
                }
                match self.refresh_waiting(admitted, &mut waiting).await {
                    Ok(()) => {
                        retry = None;
                        backoff.worked();
                    }
                    Err(error) if retried(&error) => {
                        tracing::debug!(%error, "the refresh will be tried again");
                        retry = Some(tokio::time::Instant::now() + backoff.wait());
                    }
                    Err(error) => return Err(error),
                }
            }
        };
        let result = tokio::select! {
            biased;
            result = terminal_connections::run_link(self, &credentials, &sender) => result,
            result = refresh => result,
        };
        self.emit_hosts(admitted, None);
        self.emit_as(admitted, NetworkEvent::Elsewhere(None));
        if matches!(result, Err(Error::Backend { status: 403, .. })) {
            let mut waiting = Waiting::default();
            waiting.add(&Change::of("devices"))?;
            self.refresh_waiting(admitted, &mut waiting).await?;
        }
        if matches!(result, Err(Error::UpdateRequired)) {
            self.update_required();
        }
        result
    }

    pub(super) async fn refresh_waiting(
        &self,
        admitted: &Credentials,
        waiting: &mut Waiting,
    ) -> Result<()> {
        waiting.told_at_once(self, admitted);
        admitted.check()?;
        let emit = |event: NetworkEvent| self.emit_as(admitted, event);
        let mut again = None;
        for surface in ["sessions", "devices", "friends"] {
            if !waiting.surfaces.contains(surface) {
                continue;
            }
            let refreshed = {
                let _operation = self.inner.operations.read().await;
                admitted.check()?;
                match surface {
                    "sessions" => self.session_event().await.map(|event| vec![event]),
                    "friends" => self.friend_event().await.map(|event| vec![event.into()]),
                    _ => match self.settle_enrollment().await {
                        Ok(true) => self.device_events().await,
                        Ok(false) => self.enrollment_events().await,
                        Err(error) => Err(error),
                    },
                }
            };
            match refreshed {
                Ok(events) => {
                    events.into_iter().for_each(emit);
                    waiting.reported.remove(surface);
                }
                Err(error) if retried(&error) => {
                    again.get_or_insert(error);
                    continue;
                }
                Err(error) => Self::surface_failed(waiting, surface, error)?,
            }
            waiting.surfaces.remove(surface);
        }
        for notice in std::mem::take(&mut waiting.terminals).into_values() {
            Self::keep_status(admitted, &notice);
            emit(NetworkEvent::Terminal(notice));
        }
        if let Some(scope) = waiting.projects.take() {
            match self.refresh_projects(admitted, waiting, scope).await {
                Ok(()) => {
                    waiting.reported.remove("projects");
                }
                Err(error) if retried(&error) => return Err(error),
                Err(error) => Self::surface_failed(waiting, "projects", error)?,
            }
        }
        while let Some((&project, &wanted)) = waiting.content.first_key_value() {
            self.tell_project(admitted, project, wanted, None).await?;
            waiting.content.remove(&project);
        }
        admitted.check()?;
        if !self.credentials()?.enrolled {
            return Err(Error::EnrollmentRequired);
        }
        again.map_or(Ok(()), Err)
    }

    fn surface_failed(waiting: &mut Waiting, surface: &'static str, error: Error) -> Result<()> {
        if ends_connection(&error) {
            return Err(error);
        }
        let reason = error.to_string();
        if waiting.reported.get(surface) != Some(&reason) {
            tracing::warn!(%error, surface, "the refresh waits for the next change");
            waiting.reported.insert(surface, reason);
        }
        Ok(())
    }

    /// Refreshes a project and tells the apps. It fails only when it should be tried again.
    async fn tell_project(
        &self,
        admitted: &Credentials,
        project: Uuid,
        wanted: Option<u64>,
        again: Option<&mut Lookups>,
    ) -> Result<()> {
        let refreshed = {
            let _operation = self.inner.operations.read().await;
            admitted.check()?;
            let credentials = self.credentials()?;
            self.refresh_project(&credentials, project, wanted, again)
                .await
        };
        match refreshed {
            Err(error) if !retried(&error) => {
                tracing::debug!(%error, "the project waits for its next change");
                Ok(())
            }
            refreshed => refreshed,
        }
    }

    async fn refresh_projects(
        &self,
        admitted: &Credentials,
        waiting: &mut Waiting,
        scope: Scope,
    ) -> Result<()> {
        let listed = {
            let _operation = self.inner.operations.read().await;
            admitted.check()?;
            self.project_list().await
        };
        let catalog = match listed {
            Ok(catalog) => catalog,
            Err(error) => {
                if retried(&error) {
                    waiting.projects = Some(scope);
                }
                return Err(error);
            }
        };
        let listed = catalog.ids();
        self.emit_as(admitted, catalog.event());
        let whole = scope == Scope::All;
        let scope = match scope {
            Scope::All => None,
            Scope::Projects(projects) => Some(projects),
        };
        let mut pending = Self::projects_to_refresh(admitted, listed, scope.as_ref()).await;
        let mut lookups = Lookups::default();
        while let Some(&project) = pending.first() {
            let told = self.tell_project(admitted, project, None, Some(&mut lookups));
            if let Err(error) = told.await {
                waiting.projects = Some(Scope::Projects(pending));
                return Err(error);
            }
            pending.remove(&project);
            waiting.content.remove(&project);
        }
        if whole {
            let _operation = self.inner.operations.read().await;
            admitted.check()?;
            let credentials = self.credentials()?;
            self.drop_recovery_project_key(&credentials).await;
            waiting.content.clear();
        }
        Ok(())
    }

    fn emit_hosts(&self, admitted: &Credentials, mut hosts: Option<Vec<String>>) {
        if let Some(hosts) = &mut hosts {
            hosts.retain(|device| *device != admitted.keys.device_id);
        }
        self.emit_as(admitted, NetworkEvent::Hosts(hosts));
    }

    fn keep_status(admitted: &Credentials, notice: &TerminalNotice) {
        let sessions = &mut admitted.account.state().sessions;
        if let Some(dto) = sessions
            .get_mut(&notice.session)
            .filter(|dto| dto.incarnation_id == notice.incarnation)
        {
            dto.host_online = notice.online;
            dto.status.clone_from(&notice.status);
        }
    }
}

#[cfg(test)]
mod tests;
