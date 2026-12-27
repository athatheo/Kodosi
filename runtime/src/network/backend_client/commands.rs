//! What the apps ask, and what they hear of it.

use std::{sync::Arc, time::Duration};

use serde_json::json;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::{
    BackendClient, Marked, account::Account, enrollment, named, pass::Over, sign_in, unsupported,
};
use crate::{
    Command, EventBody,
    identity::qr_code,
    network::{AccountNews, Answered, BackendReply, Error, NetworkEvent, Result, WAY, not_sent},
    projects::Action,
    protocol::{DeviceLinkOutcome, Reply},
};

/// Between two tries of the same words.
const PAUSE: Duration = Duration::from_secs(1);

/// What a command did: news for the engine, and its answer.
pub(super) struct Done {
    pub(super) events: Vec<NetworkEvent>,
    pub(super) answer: Answered,
}

impl Done {
    pub(super) const fn with(reply: Reply) -> Self {
        Self {
            events: Vec::new(),
            answer: Answered::With(reply),
        }
    }

    pub(super) fn later(event: impl Into<NetworkEvent>) -> Self {
        Self {
            events: vec![event.into()],
            answer: Answered::Later,
        }
    }
}

impl From<Vec<NetworkEvent>> for Done {
    fn from(events: Vec<NetworkEvent>) -> Self {
        Self {
            events,
            answer: Answered::Done,
        }
    }
}

impl From<NetworkEvent> for Done {
    fn from(event: NetworkEvent) -> Self {
        vec![event].into()
    }
}

impl From<EventBody> for Done {
    fn from(event: EventBody) -> Self {
        NetworkEvent::from(event).into()
    }
}

impl From<AccountNews> for Done {
    fn from(news: AccountNews) -> Self {
        NetworkEvent::from(news).into()
    }
}

impl From<()> for Done {
    fn from((): ()) -> Self {
        Vec::new().into()
    }
}

impl BackendClient {
    /// Does what the apps ask. `person` is the account that the owner agreed to befriend.
    pub(crate) async fn execute(
        &self,
        command: &Command,
        person: Option<&str>,
    ) -> Result<BackendReply> {
        let account = self.account();
        match self.carry_out(command, person, &account).await {
            // The apps hear of it as the end of their sign-in, not as something that failed.
            Err(error) if Over::of(&error).is_some() && account.pass.over().is_some() => {
                account.lifetime.cancelled().await;
                Err(account.pass.over().map_or(error, |over| over.text().into()))
            }
            Err(Error::UpdateRequired) => {
                self.update_required();
                Err(Error::UpdateRequired)
            }
            Err(Error::Stale) if matches!(command, Command::Login { .. }) => {
                Err(Error::Text(sign_in::sign_in_cancelled()))
            }
            result => result,
        }
    }

    /// A message to a project waits for a server that is out of reach, and comes back to the person after a while. It
    /// goes out under the id of its request each time, so it arrives once.
    async fn carry_out(
        &self,
        command: &Command,
        person: Option<&str>,
        account: &Arc<Account>,
    ) -> Result<BackendReply> {
        let until = Instant::now() + WAY;
        loop {
            let done = self.dispatch(command, person, account).await;
            let away = done.as_ref().is_err_and(Error::unanswered);
            if !(away && is_message(command)) {
                return done;
            }
            if Instant::now() >= until {
                return Err(not_sent().into());
            }
            tokio::select! {
                () = account.lifetime.cancelled() => return done,
                () = tokio::time::sleep(PAUSE) => {}
            }
        }
    }

    async fn dispatch(
        &self,
        command: &Command,
        person: Option<&str>,
        account: &Arc<Account>,
    ) -> Result<BackendReply> {
        let login = match command {
            Command::Login { .. } => Some(self.sign_in_anew()),
            // These do not wait for the work of the sign-in that they end.
            Command::Logout { .. } | Command::CancelLogin { .. } => {
                account.lifetime.cancel();
                self.stop_signing_in();
                None
            }
            _ => None,
        };
        let perform = async || {
            self.still(account)?;
            let done = self.perform(command, person, login).await?;
            if !matches!(
                command,
                Command::Login { .. }
                    | Command::Logout { .. }
                    | Command::CancelLogin { .. }
                    | Command::DeleteAccount { .. }
            ) {
                self.still(account)?;
            }
            let (generation, identity) = (self.generation(), self.identity());
            let user_id = identity.map(|identity| identity.user_id);
            for event in done.events {
                self.emit(generation, user_id.clone(), event);
            }
            Ok(BackendReply {
                generation,
                user_id,
                answer: done.answer,
            })
        };
        // It holds what each of all these commands does.
        let perform = Box::pin(perform());
        if runs_beside_others(command) {
            let _operation = self.inner.operations.read().await;
            perform.await
        } else {
            let _operation = self.inner.operations.write().await;
            perform.await
        }
    }

    async fn perform(
        &self,
        command: &Command,
        person: Option<&str>,
        login: Option<CancellationToken>,
    ) -> Result<Done> {
        Ok(match command {
            Command::Login {
                browser,
                language,
                request_id,
            } => {
                let cancel = login.ok_or(Error::Stale)?;
                self.start_login(*browser, language.as_deref(), request_id, cancel)
                    .await?
                    .map_or_else(|| ().into(), Done::later)
            }
            Command::FinishLogin { url, .. } => self.finish_app_login(url)?.into(),
            Command::Logout { .. } => {
                self.unregister_push_before_sign_out().await;
                self.logout().await?;
                AccountNews::Changed.into()
            }
            Command::CancelLogin { .. } => {
                self.logout().await?;
                AccountNews::Changed.into()
            }
            Command::DeleteAccount { request_id } => self.delete_account(request_id).await?,
            Command::CancelDeleteAccount { .. } => {
                self.account().state().deletion = None;
                ().into()
            }

            Command::RefreshDevices { .. } => self.device_events().await?.into(),
            Command::ResetDevices { .. } => self.reset_devices().await?.into(),
            Command::CancelReset { reset_id, .. } => {
                self.cancel_reset(reset_id).await?;
                self.device_events_after_change().await.into()
            }
            Command::LinkDevice { code, .. } => {
                let shown = self.start_link(code.as_deref()).await?;
                let shown = shown.map(|(code, qr)| AccountNews::LinkCode { code, qr }.into());
                shown.into_iter().collect::<Vec<_>>().into()
            }
            Command::CancelDeviceLink { .. } => self.cancel_link().await?.into(),
            Command::OfferDevice { .. } => {
                let text = self.offer_link()?;
                let qr = qr_code::rows(&text);
                Done::with(Reply::DeviceOffer { text, qr })
            }
            Command::CancelDeviceOffer { .. } => {
                self.account().state().offer = None;
                enrollment::offer_resolved(DeviceLinkOutcome::Cancelled, None, None).into()
            }
            Command::CheckDevice { code, .. } => {
                let device_label = self.link_label(code).await?;
                Done::with(Reply::DeviceLabel { device_label })
            }
            Command::ApproveDevice { code, .. } => {
                let device_label = self.approve_link(code).await?;
                Done {
                    events: self.device_events_after_change().await,
                    answer: Answered::With(Reply::DeviceApproved { device_label }),
                }
            }
            Command::RevokeDevice { device_id, .. } => {
                self.revoke_device(device_id).await?;
                self.device_events_after_change().await.into()
            }
            Command::CreateRecoveryKey { .. } => {
                let key = self.create_recovery_key().await?;
                Done {
                    events: self.device_events_after_change().await,
                    answer: Answered::With(Reply::RecoveryKey { key }),
                }
            }
            Command::UseRecoveryKey { key, .. } => self.use_recovery_key(key).await?.into(),
            Command::RegisterPush {
                platform,
                token,
                environment,
                ..
            } => {
                let mut body = json!({"platform":platform,"token":token});
                if let Some(environment) = environment {
                    body["environment"] = json!(environment);
                }
                self.register_push(body).await?.into()
            }
            Command::UnregisterPush { .. } => self.unregister_push().await?.into(),

            Command::RefreshFriends { .. } => self.friend_event().await?.into(),
            Command::FriendInvite { .. } => Done::with(self.friend_invite().await?),
            Command::SubmitReport {
                report_id,
                target,
                note,
                ..
            } => {
                let report = json!({"reportId":report_id, "target":target, "note":note});
                self.credentials()?
                    .device()
                    .tell(super::Method::POST, "api/reports", report)
                    .await?;
                ().into()
            }
            Command::Befriend { .. }
            | Command::AcceptFriend { .. }
            | Command::RejectFriend { .. }
            | Command::CancelFriend { .. }
            | Command::RemoveFriend { .. }
            | Command::BlockFriend { .. }
            | Command::UnblockFriend { .. }
            | Command::TrustFriend { .. }
            | Command::VerifyFriend { .. } => self.change_friend(command, person).await?,

            Command::ListSessions { .. } => self.session_event().await?.into(),
            Command::MarkSession {
                session_id, unread, ..
            } => {
                self.mark(Marked::Session(named(session_id)?), *unread)
                    .await?;
                self.session_event().await?.into()
            }
            #[cfg(feature = "host")]
            Command::ShareSession {
                user_ids,
                expected_user_ids,
                ..
            } => {
                self.set_shares(command, expected_user_ids, user_ids)
                    .await?;
                self.session_event().await?.into()
            }
            Command::LeaveSession { .. }
            | Command::HideSession { .. }
            | Command::CloseSession { .. }
            | Command::RenameSession { .. }
            | Command::AttachSession { .. } => self.change_session(command).await?,

            Command::ListProjects { .. } => self.project_list().await?.event().into(),
            Command::ActInProject {
                request_id,
                project_id,
                action,
            } => {
                self.act_in_project(named(project_id)?, request_id, action.clone())
                    .await?
            }
            Command::MarkProject {
                project_id, unread, ..
            } => {
                let project = named(project_id)?;
                self.mark(Marked::Project(project), *unread).await?;
                NetworkEvent::ProjectMark {
                    project,
                    unread: *unread,
                }
                .into()
            }
            Command::CreateProject { .. }
            | Command::RenameProject { .. }
            | Command::DeleteProject { .. }
            | Command::InviteProject { .. }
            | Command::AcceptProject { .. }
            | Command::RejectProject { .. }
            | Command::RemoveProjectMember { .. }
            | Command::LeaveProject { .. } => {
                self.change_project(command).await?;
                self.project_list().await?.event().into()
            }
            _ => return Err(unsupported()),
        })
    }
}

const fn is_message(command: &Command) -> bool {
    matches!(
        command,
        Command::ActInProject {
            action: Action::Post { .. },
            ..
        }
    )
}

fn runs_beside_others(command: &Command) -> bool {
    let area = command.operation().split('.').next();
    matches!(area, Some("session" | "project" | "push"))
        || matches!(command, Command::RefreshFriends { .. })
}
