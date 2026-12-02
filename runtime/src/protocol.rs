#![expect(
    clippy::empty_enums,
    reason = "serde derives an enum without variants for a variant without fields that denies unknown fields, and Clippy lints derived code"
)]

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    Error, Result,
    agents::{Agent, AgentChoiceChange, AgentStart},
    dosi::DosiContext,
    identity::friends::parse_invite,
    provider::{ConversationIdentity, Provider},
    text::Text,
};

fn is_bare_key(choice: &str) -> bool {
    let mut characters = choice.trim().chars();
    characters
        .next()
        .is_some_and(|character| character.is_ascii())
        && characters.next().is_none()
}

fn validate_participants(users: &[String]) -> Result<()> {
    if users.len() > 64 {
        return Err(Error::Invalid("too many shared participants".into()));
    }
    let mut ids = std::collections::BTreeSet::new();
    for user in users {
        if !ids.insert(parse_id(user)?) {
            return Err(Error::Invalid("shared participants must be unique".into()));
        }
    }
    Ok(())
}

pub const VERSION: u32 = 132;
include!(concat!(env!("OUT_DIR"), "/protocol_contract.rs"));
pub const MAX_COMMAND_BYTES: usize = 2 * 1024 * 1024;
/// The words that name a window for `kodosi show window`, at most.
const MOST_WINDOW_WORDS: usize = 512;
/// How long a command that lets someone new in waits for the owner's answer in the app.
pub const APPROVAL_WAIT: std::time::Duration = std::time::Duration::from_mins(5);
/// How long the app shows such a question before it takes the owner's OK, so that nobody allows it
/// by reflex.
pub const APPROVAL_READ: std::time::Duration = std::time::Duration::from_secs(5);
pub(crate) const MESSAGE_MAX_BYTES: usize = 1500;
pub(crate) const REPORT_NOTE_BYTES: usize = 1000;
const DEVICE_CODE_BYTES: usize = 256;
pub(crate) fn other_version() -> Text {
    text!("Update Kodosi on both computers.")
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CommandEnvelope {
    #[serde(deserialize_with = "account_user")]
    pub account_user_id: Option<String>,
    pub account_epoch: u64,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "computer"
    )]
    pub computer: Option<String>,
    #[serde(flatten, deserialize_with = "validated_command")]
    pub command: Command,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum Command {
    #[serde(rename = "auth.login.start")]
    Login {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        browser: Option<SignInBrowser>,
        /// The language of the app, for the sign-in pages.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        language: Option<String>,
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "auth.login.finish")]
    FinishLogin {
        url: String,
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "auth.login.cancel")]
    CancelLogin {
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "auth.logout")]
    Logout {
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "auth.deleteAccount")]
    DeleteAccount {
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "auth.deleteAccount.cancel")]
    CancelDeleteAccount {
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "auth.refresh")]
    RefreshAuth {
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "devices.refresh")]
    RefreshDevices {
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "connection.retry")]
    RetryConnection {
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "devices.revoke")]
    RevokeDevice {
        #[serde(rename = "deviceId")]
        device_id: String,
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "devices.link.check")]
    CheckDevice {
        code: String,
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "devices.link.approve")]
    ApproveDevice {
        code: String,
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "devices.link.startSelf")]
    LinkDevice {
        /// The text of the code that this device scanned on an approved device.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<String>,
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "devices.link.cancelSelf")]
    CancelDeviceLink {
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "devices.link.offer")]
    OfferDevice {
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "devices.link.offer.cancel")]
    CancelDeviceOffer {
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "devices.reset")]
    ResetDevices {
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "devices.reset.cancel")]
    CancelReset {
        #[serde(rename = "resetId")]
        reset_id: String,
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "devices.recovery.create")]
    CreateRecoveryKey {
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "devices.recovery.use")]
    UseRecoveryKey {
        key: String,
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "push.register")]
    RegisterPush {
        #[serde(rename = "requestId")]
        request_id: String,
        platform: PushPlatform,
        token: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        environment: Option<PushEnvironment>,
    },
    #[serde(rename = "push.unregister")]
    UnregisterPush {
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "friends.refresh")]
    RefreshFriends {
        #[serde(rename = "requestId")]
        request_id: String,
    },
    /// Makes a person a friend, named by user name or by the text of their invite: accepts the
    /// friend request that they sent this account, or else sends them one. An invite also verifies
    /// who they are.
    #[serde(rename = "friends.befriend")]
    Befriend {
        username: String,
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "friends.request.accept")]
    AcceptFriend {
        username: String,
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "friends.request.reject")]
    RejectFriend {
        username: String,
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "friends.request.cancel")]
    CancelFriend {
        username: String,
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "friends.remove")]
    RemoveFriend {
        username: String,
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "friends.block")]
    BlockFriend {
        username: String,
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "friends.unblock")]
    UnblockFriend {
        username: String,
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "friends.report")]
    ReportFriend {
        username: String,
        #[serde(default)]
        note: String,
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "friends.identity.trust")]
    TrustFriend {
        username: String,
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "friends.verify")]
    VerifyFriend {
        username: String,
        invite: String,
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "friends.invite")]
    FriendInvite {
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "session.list")]
    ListSessions {
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "session.restore")]
    RestoreSessions {
        #[serde(rename = "requestId")]
        request_id: String,
    },
    /// Another device of the person asks what this computer's sessions show. With the version that
    /// it has, this computer answers only when that changed, or after a while with no details.
    #[serde(rename = "session.details")]
    ListSessionDetails {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<u64>,
    },
    #[serde(rename = "session.suggestBranch")]
    SuggestBranch {
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "session.create")]
    CreateSession {
        #[serde(rename = "requestId")]
        request_id: String,
        /// An empty name asks the runtime of the device that takes the command for a new one.
        #[serde(default)]
        name: String,
        #[serde(rename = "workingDir", default)]
        working_dir: Option<String>,
        #[serde(rename = "projectId", default)]
        project_id: Option<String>,
        #[serde(default)]
        resume: Option<ConversationIdentity>,
        #[serde(default)]
        branch: Option<String>,
        #[serde(default)]
        worktrees: Option<String>,
        #[serde(default)]
        command: Option<String>,
        #[serde(default)]
        agent: Option<AgentStart>,
        #[serde(default)]
        prompt: Option<String>,
        /// A running session of the host that makes the new one, whose agent the new
        /// session starts with the same account and choices.
        #[serde(default)]
        like: Option<String>,
        #[serde(default)]
        size: Option<StartSize>,
    },
    #[serde(rename = "session.rename")]
    RenameSession {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "expectedRuntimeIncarnationId")]
        expected_runtime_incarnation_id: String,
        name: String,
    },
    #[serde(rename = "session.close")]
    CloseSession {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "expectedRuntimeIncarnationId")]
        expected_runtime_incarnation_id: String,
    },
    #[serde(rename = "session.interrupt")]
    InterruptSession {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "expectedRuntimeIncarnationId")]
        expected_runtime_incarnation_id: String,
    },
    /// Lets the session's agent go on with the task that a stop of its computer's Kodosi cut off.
    #[serde(rename = "session.continue")]
    ContinueSession {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "expectedRuntimeIncarnationId")]
        expected_runtime_incarnation_id: String,
    },
    /// Shows what the session's branch folder changed on the session's canvas.
    #[serde(rename = "session.changes")]
    ShowChanges {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "expectedRuntimeIncarnationId")]
        expected_runtime_incarnation_id: String,
    },
    #[serde(rename = "session.run")]
    RunInSession {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "expectedRuntimeIncarnationId")]
        expected_runtime_incarnation_id: String,
        #[serde(default)]
        command: Option<String>,
        #[serde(default)]
        agent: Option<AgentStart>,
    },
    #[serde(rename = "session.input")]
    Input {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "expectedRuntimeIncarnationId")]
        expected_runtime_incarnation_id: String,
        text: String,
        #[serde(default)]
        enter: bool,
    },
    /// Pastes the picture in the file at `path`, which the app wrote, into the session's
    /// terminal: the session's computer keeps it without its metadata and the path of its file goes
    /// in as a person's paste.
    #[serde(rename = "session.picture")]
    Picture {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "expectedRuntimeIncarnationId")]
        expected_runtime_incarnation_id: String,
        path: String,
    },
    /// Pastes files of this computer into the session's terminal, as a person does: their paths
    /// when the session runs on this computer, up to `MOST_PASTED_PATHS`, and else the paths of
    /// the files that its computer keeps once they arrived, each as it is, up to
    /// `MOST_PASTED_FILES`.
    #[serde(rename = "session.files")]
    Files {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "expectedRuntimeIncarnationId")]
        expected_runtime_incarnation_id: String,
        paths: Vec<String>,
    },
    #[serde(rename = "session.message")]
    Message {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "expectedRuntimeIncarnationId")]
        expected_runtime_incarnation_id: String,
        text: String,
        #[serde(rename = "fromSessionId", default)]
        from_session_id: Option<String>,
        #[serde(default)]
        agent: Option<String>,
    },
    #[serde(rename = "session.agent")]
    ChangeAgent {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "expectedRuntimeIncarnationId")]
        expected_runtime_incarnation_id: String,
        change: crate::agents::AgentSettings,
    },
    #[serde(rename = "session.read")]
    Read {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "expectedRuntimeIncarnationId")]
        expected_runtime_incarnation_id: String,
        #[serde(default)]
        history: bool,
        /// The agent's conversation as the session's chat shows it, in place of the screen.
        #[serde(default)]
        conversation: bool,
    },
    #[serde(rename = "session.show")]
    Show {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "sessionId")]
        session_id: String,
    },
    /// What an app shows: the sessions on its screen, whether the person works in it, and whether its
    /// window is on the screen, where its lists show what the sessions of other computers do.
    #[serde(rename = "session.visible")]
    Visible {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "sessionIds")]
        session_ids: Vec<String>,
        watching: bool,
        #[serde(rename = "onScreen")]
        on_screen: bool,
    },
    /// Each app sends it on each change of how its person uses the device.
    #[serde(rename = "app.presence")]
    Presence {
        #[serde(rename = "requestId")]
        request_id: String,
        state: Presence,
    },
    /// A phone app sends it when it goes to the background and when it comes back to the front.
    /// The answer to the background comes once the runtime has closed its connections.
    #[serde(rename = "app.lifecycle")]
    Lifecycle {
        #[serde(rename = "requestId")]
        request_id: String,
        state: AppLifecycle,
    },
    /// A phone app sends it when the phone moves to another network.
    #[serde(rename = "app.network")]
    NetworkChanged {
        #[serde(rename = "requestId")]
        request_id: String,
    },
    /// An app sends it when it could not keep up with the runtime's events and dropped some:
    /// the runtime sends that app its whole state again.
    #[serde(rename = "app.resync")]
    Resync {
        #[serde(rename = "requestId")]
        request_id: String,
    },
    /// The app of a computer that hosts sessions sends it at its start and on each change of
    /// the look that it gives their terminals.
    #[serde(rename = "app.look")]
    Look {
        #[serde(rename = "requestId")]
        request_id: String,
        look: crate::terminal::TerminalLook,
    },
    #[serde(rename = "session.openRemote")]
    OpenRemote {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "sessionId")]
        session_id: String,
    },
    #[serde(rename = "session.disconnect")]
    DisconnectRemote {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "session.share")]
    ShareSession {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "expectedRuntimeIncarnationId")]
        expected_runtime_incarnation_id: String,
        #[serde(rename = "userIds")]
        user_ids: Vec<String>,
        #[serde(
            rename = "expectedUserIds",
            default,
            skip_serializing_if = "Option::is_none"
        )]
        expected_user_ids: Option<Vec<String>>,
    },
    #[serde(rename = "session.leave")]
    LeaveSession {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "expectedRuntimeIncarnationId")]
        expected_runtime_incarnation_id: String,
    },
    #[serde(rename = "session.hide")]
    HideSession {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "expectedRuntimeIncarnationId")]
        expected_runtime_incarnation_id: String,
    },
    /// The person picked the face that this device shows of a session.
    #[serde(rename = "session.face")]
    PickFace {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "sessionId")]
        session_id: String,
        face: crate::terminal::TerminalFace,
    },
    /// The person put these sessions, which share a list in this device's sidebar, in this order.
    #[serde(rename = "session.arrange")]
    ArrangeSessions {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "sessionIds")]
        session_ids: Vec<String>,
    },
    /// The person marks a session unread, or read, on all of their devices.
    #[serde(rename = "session.unread")]
    MarkSession {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "sessionId")]
        session_id: String,
        unread: bool,
    },
    #[serde(rename = "session.attachProject")]
    AttachSession {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "expectedRuntimeIncarnationId")]
        expected_runtime_incarnation_id: String,
        #[serde(rename = "projectId")]
        project_id: Option<String>,
    },
    /// The owner's answer to `sharing.approval`. Only an app of this device can send it.
    #[serde(rename = "sharing.answer")]
    AnswerSharing {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "approvalId")]
        approval_id: String,
        allow: bool,
    },
    #[serde(rename = "project.act")]
    ActInProject {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "projectId")]
        project_id: String,
        action: crate::projects::Action,
    },
    #[serde(rename = "canvas.show")]
    CanvasShow {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(default)]
        paths: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        address: Option<String>,
        #[serde(default)]
        browser: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        screen: Option<crate::canvas::ScreenShown>,
        folder: String,
    },
    #[serde(rename = "canvas.browser")]
    CanvasBrowse {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "sessionId")]
        session_id: String,
        folder: String,
        arguments: Vec<String>,
    },
    #[serde(rename = "canvas.request")]
    CanvasAsk {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "sessionId")]
        session_id: String,
        request: crate::canvas::CanvasRequest,
    },
    /// Adds the file at `path` on this computer to the session's folder, as it is, and the canvas
    /// shows it, unless it is for a `page` of the browser that asked for a file. Answers like
    /// `canvas.request`, with `attached` and the path of the file on the session's computer.
    #[serde(rename = "canvas.attach")]
    CanvasAttach {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "sessionId")]
        session_id: String,
        path: String,
        #[serde(default)]
        page: bool,
    },
    #[serde(rename = "canvas.document")]
    CanvasDocument {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "sessionId")]
        session_id: String,
        folder: String,
        arguments: Vec<String>,
    },
    #[serde(rename = "browser.status")]
    BrowserStatus {
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "browser.copy")]
    BrowserCopy {
        #[serde(rename = "requestId")]
        request_id: String,
        name: String,
    },
    /// Removes what copies of sign-ins gave the kept profile.
    #[serde(rename = "browser.forget")]
    BrowserForget {
        #[serde(rename = "requestId")]
        request_id: String,
    },
    /// Removes the kept profile, with every sign-in and all site data.
    #[serde(rename = "browser.clear")]
    BrowserClear {
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "browser.get")]
    BrowserGet {
        #[serde(rename = "requestId")]
        request_id: String,
    },
    /// Chooses what the browser of this computer shares beyond the pages that people open. Its
    /// engines start again with the choice, so their open pages load again.
    #[serde(rename = "browser.set")]
    BrowserSet {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "formPredictions")]
        form_predictions: bool,
        #[serde(rename = "crossSiteCookies")]
        cross_site_cookies: bool,
    },
    /// Whether this computer shares its screen with its owner's other devices. Only the person
    /// at the computer decides, so its own app alone asks and changes it.
    #[serde(rename = "screen.status")]
    ScreenStatus {
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "screen.allow")]
    ScreenAllow {
        #[serde(rename = "requestId")]
        request_id: String,
        allowed: bool,
        /// A Mac's app vouches with it that the person clicked to turn the sharing on, from
        /// `kodosi_screen_vouch`. Kodosi Screen asks them only with it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        vouch: Option<String>,
    },
    /// The runtime keeps the pipe for the client until it closes it, and opens it again after
    /// each loss.
    #[serde(rename = "document.open")]
    DocumentOpen {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "sessionId")]
        session_id: String,
        pipe: String,
        key: String,
    },
    #[serde(rename = "document.send")]
    DocumentSend {
        #[serde(rename = "requestId")]
        request_id: String,
        pipe: String,
        more: bool,
        data: String,
    },
    #[serde(rename = "document.close")]
    DocumentClose {
        #[serde(rename = "requestId")]
        request_id: String,
        pipe: String,
    },
    /// Sends a message on the open chat `pipe`, with the pictures in the files of `pictures`, which
    /// the agent sees, and the files of `files` as they are, each named by its absolute path. The
    /// runtime reads and checks them before the message goes, and answers once the chat took the
    /// message, or with why it did not. The app keeps `message_id` while it sends the same draft
    /// again, so that a chat takes the message once.
    #[serde(rename = "chat.send")]
    ChatSend {
        #[serde(rename = "requestId")]
        request_id: String,
        pipe: String,
        #[serde(rename = "messageId")]
        message_id: String,
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pictures: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<String>,
    },
    /// The file on this device of the picture `name` of the open chat `pipe`, or of its small copy,
    /// which is at most `SMALL_PICTURE_SIDE` pixels on its longer side. The runtime fetches the
    /// picture from the session's computer once and keeps it for a while. Answers with `file`.
    #[serde(rename = "chat.picture")]
    ChatPicture {
        #[serde(rename = "requestId")]
        request_id: String,
        pipe: String,
        name: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        small: bool,
    },
    /// A message from a view of the person's notes, in the form the notebook accepts. Replies
    /// arrive as `notes.frame`.
    #[serde(rename = "notes.send")]
    NotesSend {
        #[serde(rename = "requestId")]
        request_id: String,
        frame: String,
    },
    #[serde(rename = "project.show")]
    ShowProject {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "projectId")]
        project_id: String,
    },
    #[serde(rename = "project.list")]
    ListProjects {
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "project.create")]
    CreateProject {
        #[serde(rename = "requestId")]
        request_id: String,
        name: String,
    },
    #[serde(rename = "project.rename")]
    RenameProject {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "projectId")]
        project_id: String,
        name: String,
    },
    #[serde(rename = "project.delete")]
    DeleteProject {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "projectId")]
        project_id: String,
    },
    #[serde(rename = "project.open")]
    OpenProject {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "projectId")]
        project_id: String,
    },
    /// The person read the chat up to `position`. An app sends it when a look at the chat
    /// starts, with `looking`, which also takes back the person's unread mark, and for each new
    /// message while the look goes on.
    #[serde(rename = "project.seen")]
    SeeProject {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "projectId")]
        project_id: String,
        position: u64,
        looking: bool,
    },
    /// The person marks a project's chat unread, or read, on all of their devices.
    #[serde(rename = "project.unread")]
    MarkProject {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "projectId")]
        project_id: String,
        unread: bool,
    },
    #[serde(rename = "project.invite")]
    InviteProject {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "projectId")]
        project_id: String,
        #[serde(rename = "userId")]
        user_id: String,
    },
    #[serde(rename = "project.invitation.accept")]
    AcceptProject {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "invitationId")]
        invitation_id: String,
    },
    #[serde(rename = "project.invitation.reject")]
    RejectProject {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "invitationId")]
        invitation_id: String,
    },
    #[serde(rename = "project.removeMember")]
    RemoveProjectMember {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "projectId")]
        project_id: String,
        #[serde(rename = "userId")]
        user_id: String,
    },
    #[serde(rename = "project.leave")]
    LeaveProject {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "projectId")]
        project_id: String,
    },
    #[serde(rename = "provider.discoverConversations")]
    DiscoverConversations {
        #[serde(rename = "requestId")]
        request_id: String,
        provider: Provider,
        #[serde(rename = "workingDirectory")]
        working_directory: Option<String>,
        #[serde(default)]
        cursor: Option<String>,
        #[serde(default)]
        limit: Option<usize>,
        #[serde(rename = "maxBytes", default)]
        max_bytes: Option<usize>,
    },
    #[serde(rename = "provider.readConversation")]
    ReadConversation {
        #[serde(rename = "requestId")]
        request_id: String,
        provider: Provider,
        #[serde(rename = "workingDirectory")]
        working_directory: String,
        #[serde(rename = "nativeConversationId")]
        native_conversation_id: String,
        #[serde(rename = "beforeByte", default)]
        before_byte: Option<u64>,
        #[serde(default)]
        limit: Option<usize>,
        #[serde(rename = "maxBytes", default)]
        max_bytes: Option<usize>,
    },
    #[serde(rename = "provider.inspect")]
    InspectProvider {
        #[serde(rename = "requestId")]
        request_id: String,
        provider: Provider,
        #[serde(rename = "workingDirectory", default)]
        working_directory: Option<String>,
    },
    #[serde(rename = "provider.agents")]
    InspectAgents {
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "provider.agentModels")]
    InspectAgentModels {
        #[serde(rename = "requestId")]
        request_id: String,
        agent: Agent,
    },
    #[serde(rename = "provider.usage")]
    InspectUsage {
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "provider.addAccount")]
    AddAgentAccount {
        #[serde(rename = "requestId")]
        request_id: String,
        agent: Agent,
        name: String,
    },
    #[serde(rename = "provider.choose")]
    ChooseAgent {
        #[serde(rename = "requestId")]
        request_id: String,
        change: AgentChoiceChange,
    },
    #[serde(rename = "folders.list")]
    ListFolders {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(default)]
        path: Option<String>,
    },
    /// Puts the computer that takes the command to sleep.
    #[serde(rename = "power.sleep")]
    Sleep {
        #[serde(rename = "requestId")]
        request_id: String,
    },
    /// When the computer that takes the command stays awake.
    #[serde(rename = "power.keepAwake")]
    KeepAwake {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "keepAwake")]
        keep_awake: KeepAwake,
    },
    /// Wakes a sleeping computer of the person. This device sends the wake signal when it is on
    /// the network of that computer, and asks each awake computer of the person to do the same.
    #[serde(rename = "power.wake")]
    Wake {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "deviceId")]
        device_id: String,
    },
    /// Puts a computer of the person to sleep, wakes it, and records on it whether it woke.
    #[serde(rename = "power.test")]
    TestWake {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "deviceId")]
        device_id: String,
    },
    /// Asks the computer that takes the command how it wakes.
    #[serde(rename = "power.describe")]
    DescribeWake {
        #[serde(rename = "requestId")]
        request_id: String,
    },
    /// The computer that takes the command sends the wake signal for a sleeping computer, when
    /// it is on the network of that computer.
    #[serde(rename = "power.signal")]
    SignalWake {
        #[serde(rename = "requestId")]
        request_id: String,
        sleeper: WakeDetails,
    },
    /// Tells the computer that takes the command whether a test woke it through a card.
    #[serde(rename = "power.tested")]
    RecordWakeTest {
        #[serde(rename = "requestId")]
        request_id: String,
        hardware: String,
        woke: bool,
    },
    #[serde(rename = "repositories.list")]
    ListRepositories {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "projectId", default)]
        project_id: Option<String>,
    },
    #[serde(rename = "dosi.send")]
    DosiSend {
        #[serde(rename = "requestId")]
        request_id: String,
        text: String,
        #[serde(default)]
        context: Option<DosiContext>,
        /// The device ID of the computer whose Dosi answers, when it is another computer.
        #[serde(default)]
        device: Option<String>,
    },
    #[serde(rename = "dosi.stop")]
    DosiStop {
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "dosi.unqueue")]
    DosiUnqueue {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "queuedId")]
        queued_id: String,
    },
    #[serde(rename = "dosi.answer")]
    DosiAnswer {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "itemId")]
        item_id: String,
        choices: Vec<String>,
    },
    #[serde(rename = "dosi.ask")]
    DosiAsk {
        #[serde(rename = "requestId")]
        request_id: String,
        token: String,
        question: String,
        options: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        keys: Vec<String>,
        #[serde(default)]
        multiple: bool,
        #[serde(default)]
        terminal: Option<String>,
    },
    #[serde(rename = "dosi.new")]
    DosiNew {
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "dosi.use")]
    DosiUse {
        #[serde(rename = "requestId")]
        request_id: String,
        on: bool,
    },
    #[serde(rename = "dosi.setup")]
    DosiConfigure {
        #[serde(rename = "requestId")]
        request_id: String,
        change: AgentChoiceChange,
    },
    #[serde(rename = "dosi.instructions.read")]
    DosiReadInstructions {
        #[serde(rename = "requestId")]
        request_id: String,
    },
    #[serde(rename = "dosi.instructions.write")]
    DosiWriteInstructions {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(default)]
        text: Option<String>,
    },
    #[serde(rename = "dosi.history")]
    DosiHistory {
        #[serde(rename = "requestId")]
        request_id: String,
        before: String,
    },
    #[serde(rename = "session.resize")]
    Resize {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(flatten)]
        identity: ResizeIdentity,
    },
    #[serde(rename = "session.focus")]
    Focus {
        #[serde(rename = "requestId")]
        request_id: String,
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "expectedRuntimeIncarnationId")]
        expected_runtime_incarnation_id: String,
        #[serde(rename = "clientId")]
        client_id: String,
        #[serde(rename = "subscriptionGeneration")]
        subscription_generation: u64,
        /// The view gives back the focus that it had before its connection came back, which is
        /// no act of a person, so it takes no size.
        #[serde(default)]
        returning: bool,
    },
    #[serde(rename = "session.blur")]
    Blur {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "expectedRuntimeIncarnationId")]
        expected_runtime_incarnation_id: String,
        #[serde(rename = "clientId")]
        client_id: String,
        #[serde(rename = "subscriptionGeneration")]
        subscription_generation: u64,
        #[serde(rename = "requestId")]
        request_id: String,
    },
}

/// The grid of the view that will show a new session, so its program starts at its final width.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartSize {
    pub cols: u16,
    pub rows: u16,
    pub cell_width_pixels: u32,
    pub cell_height_pixels: u32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum PushPlatform {
    Apns,
    Fcm,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum PushEnvironment {
    Development,
    Production,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BrowserSource {
    pub name: String,
    pub browser: String,
    pub protected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResizeIdentity {
    pub request_id: String,
    pub expected_runtime_incarnation_id: String,
    pub subscription_id: String,
    pub subscription_generation: u64,
    pub surface_generation: u64,
    pub cols: u16,
    pub rows: u16,
    pub width_pixels: u32,
    pub height_pixels: u32,
    pub cell_width_pixels: u32,
    pub cell_height_pixels: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "camelCase")]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is a separate fact about one session"
)]
pub struct SessionEntry {
    pub attention: bool,
    /// The person marked the session unread: an app shows it as unseen, and it never notifies.
    pub unread: bool,
    pub connected_users: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program_account: Option<u8>,
    /// The agent in front started without Kodosi's note, because a person started it by hand.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub program_outside: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program_note: Option<Text>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program_settings: Option<crate::agents::AgentSettings>,
    /// What the agent in front can change while it runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program_live: Option<crate::agents::AgentLive>,
    /// A change of the agent in front that waits for the end of its turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program_pending: Option<crate::agents::AgentSettings>,
    pub prompt: bool,
    pub repository: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// This device learns a remote session's title while it streams its terminal, and else asks the
    /// session's computer what it shows. The title belongs to the program that gave it.
    #[serde(skip)]
    pub title_program: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub program_status: Option<crate::terminal::ProgramStatus>,
    pub working: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting: Option<crate::terminal::Waiting>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<crate::terminal::TerminalContext>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canvas: Option<crate::canvas::Canvas>,
    /// The face that the session opens in while an agent reports to its chat: the chat when the
    /// person chose it for the agent or the agent works there, else the terminal. The apps show
    /// that face first, and the pipe `chat` carries the chat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub face: Option<crate::terminal::TerminalFace>,
    /// The face that this device shows: the one that its person picked, until the agent reports
    /// another face than it had at the pick, else the agent's, else the terminal.
    pub shown_face: crate::terminal::TerminalFace,
    /// The helpers of the session's agent that work now.
    #[serde(default, skip_serializing_if = "crate::terminal::no_helpers")]
    pub helpers: u8,
    pub look: crate::terminal::TerminalLook,
    pub id: String,
    pub incarnation_id: String,
    pub kind: SessionKind,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub working_dir: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner_user_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_device_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_name: Option<String>,
    pub is_owner: bool,
    pub status: SessionStatus,
    pub connection_state: ConnectionState,
    /// This device's typing or another of its requests waits, and the connection to the other
    /// computer has not answered for a while. The connection stays open, and the typing arrives
    /// in order once it answers.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stalled: bool,
    /// This device's connection to the session's computer goes straight between the two devices,
    /// not through the service.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub direct: bool,
    /// This device offers the screen of the session's computer: the session runs on another
    /// computer of this device's person, and that computer can share its screen. A server without
    /// a desktop cannot.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shows_screen: bool,
    pub hidden: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<Text>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_name: Option<String>,
    pub shared_with: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restored_from: Option<String>,
    /// The agent stopped in the middle of a task when its computer's Kodosi stopped, so the apps
    /// offer to let it go on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stopped: bool,
    /// What the session's branch folder changed since its branch started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changes: Option<crate::worktree::WorktreeChanges>,
}

/// In the order from the least to the most present.
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    Serialize,
    Deserialize,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    specta::Type,
)]
#[serde(rename_all = "lowercase")]
pub enum Presence {
    #[default]
    Away,
    /// No input for the away time, but the screen of this computer is on and not locked, so
    /// the person can still be in front of it. The server knows it as away.
    Idle,
    Here,
    Kodosi,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum AppLifecycle {
    Foreground,
    Background,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum SessionKind {
    Local,
    Remote,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum SessionStatus {
    Running,
    Reconnecting,
    Offline,
    Closing,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum ConnectionState {
    Local,
    Connecting,
    Connected,
    Offline,
    Blocked,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub account_user_id: Option<String>,
    pub account_epoch: u64,
    #[serde(flatten)]
    pub event: EventBody,
    #[serde(skip)]
    pub recipient: Option<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(tag = "type", rename_all_fields = "camelCase", deny_unknown_fields)]
pub enum EventBody {
    #[serde(rename = "system.ready")]
    SystemReady {
        protocol_version: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        host: Option<crate::HostKind>,
        /// The person is away when they did not use the device for this time.
        away_seconds: u64,
    },
    #[serde(rename = "system.updateRequired")]
    SystemUpdateRequired {},
    /// Whether restarting this computer's Kodosi now loses nothing while nobody uses its sessions,
    /// and how many sessions would lose a program that does not come back.
    #[serde(rename = "system.restart")]
    SystemRestart { quiet: bool, stops: u32 },
    /// Whether the account reaches the server. A short drop, such as when the computer wakes,
    /// keeps it online.
    #[serde(rename = "connection.state")]
    Connection { online: bool },
    #[serde(rename = "connection.result")]
    ConnectionResult {
        request_id: String,
        operation: String,
    },
    #[serde(rename = "connection.error")]
    ConnectionError {
        request_id: String,
        operation: String,
        message: Text,
    },
    #[serde(rename = "app.result")]
    AppResult {
        request_id: String,
        operation: String,
    },
    #[serde(rename = "app.error")]
    AppError {
        request_id: String,
        operation: String,
        message: Text,
    },
    #[serde(rename = "auth.ready")]
    AuthReady {
        user_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        display_name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        enrolled: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        credential_store: Option<CredentialStore>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        credential_folder: Option<String>,
    },
    #[serde(rename = "auth.required")]
    AuthRequired { reason: AuthRequiredReason },
    #[serde(rename = "auth.restoring")]
    AuthRestoring {
        reason: AuthRestoringReason,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        credential_store: Option<CredentialStore>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        credential_folder: Option<String>,
    },
    #[serde(rename = "auth.device_code")]
    AuthDeviceCode {
        request_id: String,
        user_code: String,
        verification_uri: String,
    },
    #[serde(rename = "auth.browser")]
    AuthBrowser { request_id: String, url: String },
    #[serde(rename = "auth.finalizing")]
    AuthFinalizing {},
    #[serde(rename = "auth.deletion_pending")]
    AuthDeletionPending {
        request_id: String,
        confirmation_uri: String,
    },
    #[serde(rename = "auth.result")]
    AuthResult {
        request_id: String,
        operation: String,
    },
    #[serde(rename = "auth.error")]
    AuthError {
        request_id: String,
        operation: String,
        message: Text,
        /// The owner refused the request in the app, or did not answer in time, so an app ends it
        /// without showing an error.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        refused: bool,
    },
    #[serde(rename = "friends.snapshot")]
    FriendsSnapshot {
        friends: Vec<FriendEntry>,
        incoming: Vec<FriendRequestEntry>,
        outgoing: Vec<FriendRequestEntry>,
        blocked: Vec<BlockedEntry>,
    },
    #[serde(rename = "friends.result")]
    FriendsResult {
        request_id: String,
        operation: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        /// The rows of the QR code of `text`, with `1` for a dark module, without the quiet zone.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        qr: Option<Vec<String>>,
        /// What `friends.befriend` did.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        befriended: Option<Befriended>,
    },
    #[serde(rename = "friends.error")]
    FriendsError {
        request_id: String,
        operation: String,
        message: Text,
        /// The owner refused the request in the app, or did not answer in time, so an app ends it
        /// without showing an error.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        refused: bool,
    },
    #[serde(rename = "devices.list")]
    DevicesList {
        self_device_id: String,
        local_device_enrolled: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        notice: Option<Text>,
        devices: Vec<DeviceEntry>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reset: Option<DeviceReset>,
    },
    #[serde(rename = "devices.hosts")]
    DevicesHosts { device_ids: Vec<String> },
    #[serde(rename = "devices.link.snapshot")]
    DeviceLinksSnapshot { requests: Vec<DeviceLinkRequest> },
    #[serde(rename = "devices.link.resolved")]
    DeviceLinkResolved {
        device_label: String,
        outcome: DeviceLinkOutcome,
    },
    #[serde(rename = "devices.link.selfResolved")]
    DeviceLinkSelfResolved { outcome: DeviceLinkOutcome },
    #[serde(rename = "devices.link.offerResolved")]
    DeviceLinkOfferResolved {
        outcome: DeviceLinkOutcome,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        device_label: Option<String>,
        /// Why the device that scanned the code did not get its approval.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<Text>,
    },
    #[serde(rename = "devices.result")]
    DevicesResult {
        request_id: String,
        operation: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        device_label: Option<String>,
        /// The text that `qr` carries, for a code that only a camera reads.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        /// The rows of the QR code that another device scans, with `1` for a dark module,
        /// without the quiet zone.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        qr: Option<Vec<String>>,
    },
    #[serde(rename = "devices.error")]
    DevicesError {
        request_id: String,
        operation: String,
        message: Text,
        /// The owner refused the request in the app, or did not answer in time, so an app ends it
        /// without showing an error.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        refused: bool,
    },
    #[serde(rename = "push.result")]
    PushResult {
        request_id: String,
        operation: String,
    },
    #[serde(rename = "push.error")]
    PushError {
        request_id: String,
        operation: String,
        message: Text,
    },
    #[serde(rename = "sessions.snapshot")]
    SessionsSnapshot { sessions: Vec<SessionEntry> },
    #[serde(rename = "session.result")]
    SessionResult {
        request_id: String,
        operation: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        details: Option<Vec<SessionDetail>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        details_version: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        branch: Option<String>,
    },
    #[serde(rename = "session.show")]
    SessionShow { session_id: String },
    /// A file on its way to a session of another computer: a pasted one, or one for its canvas. It
    /// is no control of the terminal's view, so its name does not start with `term.`.
    #[serde(rename = "session.file")]
    SessionFile {
        session_id: String,
        /// The file's name, or none for a pasted picture.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        state: FileState,
        sent: u64,
        total: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<Text>,
    },
    #[serde(rename = "session.error")]
    SessionError {
        request_id: String,
        operation: String,
        message: Text,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session_id: Option<String>,
        /// The owner refused the request in the app, or did not answer in time, so an app ends it
        /// without showing an error.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        refused: bool,
    },
    #[serde(rename = "project.snapshot")]
    ProjectSnapshot { content: crate::projects::Snapshot },
    #[serde(rename = "projects.snapshot")]
    ProjectsSnapshot {
        projects: Vec<ProjectEntry>,
        invitations: Vec<ProjectInvitationEntry>,
        #[serde(default)]
        projects_truncated: bool,
        #[serde(default)]
        invitations_truncated: bool,
    },
    #[serde(rename = "project.result")]
    ProjectResult {
        request_id: String,
        operation: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project: Option<ProjectEntry>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        members: Option<Vec<ProjectMemberEntry>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        action: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        item_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repository_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        issues: Option<Vec<crate::projects::Issue>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        content: Option<crate::projects::Snapshot>,
    },
    #[serde(rename = "project.error")]
    ProjectError {
        request_id: String,
        operation: String,
        message: Text,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project_id: Option<String>,
        /// The owner refused the request in the app, or did not answer in time, so an app ends it
        /// without showing an error.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        refused: bool,
    },
    /// A command waits for the owner's OK, so each app of this device asks the question as the
    /// runtime words it. Its confirm button works only once the owner ticked the consent and the
    /// question showed for `read_seconds` while the app was in front.
    #[serde(rename = "sharing.approval")]
    SharingApproval {
        approval_id: String,
        operation: String,
        title: Text,
        message: Text,
        consent: Text,
        confirm: Text,
        /// Who asked, when the question did not come from a person in the app.
        asker: Option<Text>,
        read_seconds: u64,
    },
    #[serde(rename = "sharing.approvalEnded")]
    SharingApprovalEnded {
        approval_id: String,
        outcome: ApprovalOutcome,
    },
    /// The command of a client that is not the app waits for the owner's OK in the app.
    #[serde(rename = "sharing.waiting")]
    SharingWaiting {
        request_id: String,
        operation: String,
        message: Text,
    },
    #[serde(rename = "sharing.result")]
    SharingResult {
        request_id: String,
        operation: String,
    },
    #[serde(rename = "sharing.error")]
    SharingError {
        request_id: String,
        operation: String,
        message: Text,
    },
    #[serde(rename = "canvas.result")]
    CanvasResult {
        request_id: String,
        operation: String,
        session_id: String,
        answer: crate::canvas::CanvasAnswer,
    },
    #[serde(rename = "canvas.error")]
    CanvasError {
        request_id: String,
        operation: String,
        message: Text,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session_id: Option<String>,
    },
    #[serde(rename = "browser.result")]
    BrowserResult {
        request_id: String,
        operation: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sources: Option<Vec<BrowserSource>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sites: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        engine: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        getting: Option<u8>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        form_predictions: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cross_site_cookies: Option<bool>,
    },
    #[serde(rename = "browser.error")]
    BrowserError {
        request_id: String,
        operation: String,
        message: Text,
    },
    /// `available` is false where the switch does not apply: Kodosi Screen did not come with the
    /// app, or the account has no display that it can share, also when its desktop runs on a
    /// virtual screen, which nobody sits at. `access` is known while the sharing of a display is
    /// on.
    #[serde(rename = "screen.result")]
    ScreenResult {
        request_id: String,
        operation: String,
        allowed: bool,
        available: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        access: Option<crate::canvas::ScreenAccess>,
    },
    #[serde(rename = "screen.error")]
    ScreenError {
        request_id: String,
        operation: String,
        message: Text,
    },
    #[serde(rename = "document.result")]
    DocumentResult {
        request_id: String,
        operation: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session_id: Option<String>,
    },
    #[serde(rename = "document.error")]
    DocumentError {
        request_id: String,
        operation: String,
        message: Text,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session_id: Option<String>,
    },
    /// The pipe is open, again after each loss: the view sends its first message, and the frames
    /// count from zero.
    #[serde(rename = "document.opened")]
    DocumentOpened { pipe: String },
    /// The pipe stayed lost for a while. The runtime opens it again by itself.
    #[serde(rename = "document.lost")]
    DocumentLost {
        pipe: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<Text>,
    },
    #[serde(rename = "document.frame")]
    DocumentFrame {
        pipe: String,
        sequence: u64,
        more: bool,
        data: String,
    },
    /// The session of the pipe is gone, so the pipe never opens again.
    #[serde(rename = "document.closed")]
    DocumentClosed { pipe: String },
    /// The chat took the message, or the picture of `chat.picture` is in `file` on this device.
    #[serde(rename = "chat.result")]
    ChatResult {
        request_id: String,
        operation: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file: Option<String>,
    },
    #[serde(rename = "chat.error")]
    ChatError {
        request_id: String,
        operation: String,
        message: Text,
    },
    /// A message from the person's notebook for their views. Each view picks out the messages
    /// addressed to it.
    #[serde(rename = "notes.frame")]
    NotesFrame { frame: String },
    #[serde(rename = "provider.result")]
    ProviderResult {
        request_id: String,
        #[serde(flatten)]
        reply: ProviderReply,
    },
    #[serde(rename = "provider.error")]
    ProviderError {
        request_id: String,
        operation: String,
        message: Text,
    },
    #[serde(rename = "folders.result")]
    FoldersResult {
        request_id: String,
        operation: String,
        folders: FolderList,
    },
    #[serde(rename = "folders.error")]
    FoldersError {
        request_id: String,
        operation: String,
        message: Text,
    },
    #[serde(rename = "power.state")]
    PowerState {
        /// When this computer stays awake. A device that hosts no sessions has no such setting.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        keep_awake: Option<KeepAwake>,
        /// The computers of the person whose wake this device knows.
        #[serde(default)]
        computers: Vec<ComputerPower>,
    },
    #[serde(rename = "power.result")]
    PowerResult {
        request_id: String,
        operation: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        wake: Option<WakeDetails>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        signal: Option<WakeSignal>,
    },
    #[serde(rename = "power.error")]
    PowerError {
        request_id: String,
        operation: String,
        message: Text,
    },
    #[serde(rename = "repositories.result")]
    RepositoriesResult {
        request_id: String,
        operation: String,
        repositories: RepositoryList,
    },
    #[serde(rename = "repositories.error")]
    RepositoriesError {
        request_id: String,
        operation: String,
        message: Text,
    },
    #[serde(rename = "project.show")]
    ProjectShow { project_id: String },
    #[serde(rename = "dosi.snapshot")]
    DosiSnapshot { dosi: crate::dosi::DosiSnapshot },
    #[serde(rename = "dosi.item")]
    DosiItem { item: crate::dosi::DosiItem },
    #[serde(rename = "dosi.result")]
    DosiResult {
        request_id: String,
        operation: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        instructions: Option<crate::dosi::DosiInstructions>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        page: Option<crate::dosi::DosiPage>,
    },
    #[serde(rename = "dosi.error")]
    DosiError {
        request_id: String,
        operation: String,
        message: Text,
    },
    #[serde(rename = "term.bell")]
    TerminalBell { session_id: String },
    /// Show a notification for this session on this device.
    #[serde(rename = "term.attention")]
    TerminalAttention { session_id: String, cue: Cue },
    #[serde(rename = "term.notification")]
    TerminalNotification {
        session_id: String,
        runtime_incarnation_id: String,
        title: String,
        body: String,
        cue: Cue,
    },
}

/// How much of a notification its device shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum Cue {
    /// A banner with a sound, for a person who can be at this device.
    Sound,
    Banner,
    /// Only the list of notifications, for a device where nobody is.
    List,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum FileState {
    Sending,
    Sent,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(tag = "operation", content = "result", deny_unknown_fields)]
pub enum ProviderReply {
    #[serde(rename = "provider.discoverConversations")]
    Conversations(crate::provider::ConversationListPage),
    #[serde(rename = "provider.readConversation")]
    Conversation(crate::provider::ConversationPage),
    #[serde(rename = "provider.inspect")]
    Inspect(crate::provider::ProviderInfo),
    #[serde(rename = "provider.agents")]
    Agents(crate::agents::AgentCatalog),
    #[serde(rename = "provider.agentModels")]
    AgentModels(crate::agents::AgentModelsReply),
    #[serde(rename = "provider.usage")]
    Usage(crate::agents::AgentUsageReply),
    #[serde(rename = "provider.addAccount")]
    AddAccount(crate::agents::AgentAccount),
    #[serde(rename = "provider.choose")]
    Choice(crate::agents::AgentChoice),
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum SignInBrowser {
    System,
    App,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum AuthRequiredReason {
    SignedOut,
    Expired,
    Cancelled,
    AccountDeleted,
    AccountBanned,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum AuthRestoringReason {
    Offline,
    Unavailable,
    UpdateRequired,
    Unreadable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum CredentialStore {
    Keychain,
    ProtectedFile,
    PrivateFile,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum DeviceLinkOutcome {
    Approved,
    Cancelled,
    Expired,
}

/// What kind of program on this computer sends commands to its host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum ClientKind {
    App,
    /// The `kodosi` command or another program.
    Command,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum ApprovalOutcome {
    Allowed,
    Refused,
    Expired,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FriendEntry {
    pub user_id: String,
    pub handle: String,
    pub display_name: String,
    pub verified: bool,
    pub identity_state: FriendIdentityState,
    pub invite_needed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum FriendIdentityState {
    Fixed,
    Changed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum Befriended {
    /// The person had asked, and is a friend now.
    Accepted,
    /// The person has a friend request now.
    Requested,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FriendRequestEntry {
    pub user_id: String,
    pub handle: String,
    pub display_name: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BlockedEntry {
    pub user_id: String,
    pub handle: String,
    pub display_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeviceEntry {
    pub device_id: String,
    pub label: String,
    pub cert_issued_at_ms: i64,
    pub recovery_key: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeviceReset {
    pub reset_id: String,
    pub device_label: String,
    pub this_device: bool,
    pub requested_at_ms: i64,
    pub ready_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FolderList {
    pub path: String,
    pub parent: Option<String>,
    pub home: String,
    pub folders: Vec<String>,
    pub recent: Vec<String>,
}

/// What a computer tells about one of its sessions: its folder, and what it shows under its name
/// with the program that gave that.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SessionDetail {
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub working_dir: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
}

impl SessionDetail {
    pub(crate) const MOST_CHARS: usize = 512;

    pub(crate) fn is_valid(&self) -> bool {
        parse_id(&self.session_id).is_ok()
            && self
                .working_dir
                .as_deref()
                .is_none_or(crate::terminal::is_valid_folder)
            && self
                .summary
                .as_deref()
                .is_none_or(|summary| crate::terminal::is_display_text(summary, Self::MOST_CHARS))
            && self
                .program
                .as_deref()
                .is_none_or(crate::agents::is_agent_name)
    }
}

/// When a computer holds off the sleep that its system starts by itself when nobody uses it. A
/// person can put it to sleep in each case.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum KeepAwake {
    /// While an agent or one of its helpers works on it, and for a short time after. An agent
    /// that waits for its person does not count.
    #[default]
    Agents,
    /// The whole time that Kodosi runs on it.
    Always,
    Never,
}

pub(crate) const WAKE_LINKS_MOST: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ComputerSystem {
    Mac,
    Windows,
    Linux,
}

#[cfg(feature = "host")]
impl ComputerSystem {
    pub(crate) const fn this() -> Self {
        if cfg!(target_os = "macos") {
            Self::Mac
        } else if cfg!(windows) {
            Self::Windows
        } else {
            Self::Linux
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum WakeMedium {
    Cable,
    Radio,
}

/// Whether the operating system lets a packet from the network wake the computer through a card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum WakeSetting {
    On,
    Off,
    Unknown,
}

/// A connected network card of a computer. The addresses are text: six hexadecimal bytes with
/// colons for hardware, four decimal numbers with dots for IPv4.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WakeLink {
    pub hardware: String,
    pub medium: WakeMedium,
    pub address: String,
    pub prefix: u8,
    /// The hardware address of the router, which tells one network from another network with
    /// the same addresses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub router: Option<String>,
    pub wakes: WakeSetting,
}

/// A test put the computer to sleep and sent the wake signal to this card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WakeTest {
    pub hardware: String,
    pub woke: bool,
}

/// What a computer reads about its own wake while it is awake. The person's other devices keep
/// it, because a sleeping computer answers nothing. The server never gets it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WakeDetails {
    pub system: ComputerSystem,
    pub links: Vec<WakeLink>,
    /// The public IPv4 address, for a device that cannot read the hardware address of its router.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public: Option<String>,
    /// Windows with Fast Startup does not wake after a shutdown.
    #[serde(default)]
    pub fast_startup: bool,
    /// Windows with Modern Standby does not show apps when it sleeps, so a wake test has no
    /// result there.
    #[serde(default)]
    pub standby: bool,
    #[serde(default)]
    pub keep_awake: KeepAwake,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tested: Option<WakeTest>,
}

impl WakeDetails {
    pub(crate) fn validate(&self) -> Result<()> {
        let hardware = |text: &str| {
            crate::wake::hardware(text)
                .map(drop)
                .ok_or_else(|| Error::Invalid("a hardware address is not valid".to_owned()))
        };
        if self.links.len() > WAKE_LINKS_MOST {
            return Err(Error::Invalid("too many network cards".to_owned()));
        }
        for link in &self.links {
            hardware(&link.hardware)?;
            if let Some(router) = &link.router {
                hardware(router)?;
            }
            if link.address.parse::<std::net::Ipv4Addr>().is_err()
                || !(1..=30).contains(&link.prefix)
            {
                return Err(Error::Invalid("a network address is not valid".to_owned()));
            }
        }
        if let Some(public) = &self.public
            && public.parse::<std::net::Ipv4Addr>().is_err()
        {
            return Err(Error::Invalid("the public address is not valid".to_owned()));
        }
        if let Some(test) = &self.tested {
            hardware(&test.hardware)?;
        }
        Ok(())
    }
}

/// What a computer did with a request to send the wake signal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum WakeSignal {
    Sent,
    /// The computer is not on the network of the sleeping computer.
    Elsewhere,
    /// The operating system of the computer did not let Kodosi send on the local network.
    Refused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum PowerBusy {
    Waking,
    Testing,
}

/// What this device knows about a wake of a computer from sleep.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum WakeProof {
    /// A test woke it.
    Tested,
    /// Its settings allow a wake, and no test ran.
    Untested,
    /// Kodosi cannot wake it; the note says why.
    Blocked,
}

/// Why a computer of the person is not online, as every app says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum Away {
    /// A wake can reach it now, or is on its way.
    Asleep,
    Offline,
}

/// How one computer of the person wakes, as this device knows it now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ComputerPower {
    pub device_id: String,
    pub system: ComputerSystem,
    /// None while the computer is online.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub away: Option<Away>,
    /// The sign of a wake from sleep that the apps show, the same as the note says in words. An
    /// untested wake has a sign only while this device can test it, as the sign is then the key
    /// that starts the test.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wakes: Option<WakeProof>,
    /// What the person can expect of a wake, or the one setting to change for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<Text>,
    /// Why this computer does not wake now, with the one thing to do. The apps show it where
    /// they show that the computer is offline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<Text>,
    /// Why Kodosi may not wake the computer after it goes to sleep. The apps show it before they
    /// put the computer to sleep.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sleep_warning: Option<Text>,
    /// This device can ask for a wake now: the computer is offline, and a device of the person is
    /// awake on its network.
    pub can_wake: bool,
    pub can_test: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub busy: Option<PowerBusy>,
    /// When the computer stays awake, as it said the last time that this device asked.
    pub keep_awake: KeepAwake,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum GitHubState {
    Ready,
    SignedOut,
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RepositoryChoice {
    pub name: String,
    pub url: String,
    pub provider: String,
    pub folder: Option<String>,
    pub private: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RepositoryList {
    pub github: GitHubState,
    pub repositories: Vec<RepositoryChoice>,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeviceLinkRequest {
    pub request_id: String,
    pub device_label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectEntry {
    pub id: String,
    pub name: String,
    pub owner_user_id: String,
    #[serde(default)]
    pub unread: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectInvitationEntry {
    pub id: String,
    pub project_id: String,
    pub project_name: String,
    pub inviter_user_id: String,
    pub inviter_name: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectMemberEntry {
    pub user_id: String,
    pub handle: String,
    pub display_name: String,
    pub is_owner: bool,
    /// How many sessions of this member in the project the person cannot use, because a
    /// project session reaches only the friends of its owner.
    #[serde(default)]
    pub friend_only_terminals: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FocusResult {
    pub session_id: String,
    pub request_id: String,
    pub runtime_incarnation_id: String,
    pub subscription_id: String,
    pub subscription_generation: u64,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResizeResult {
    pub session_id: String,
    pub runtime_incarnation_id: String,
    #[serde(flatten)]
    pub identity: ResizeIdentity,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

pub fn control_answer(command: &Command, result: Result<()>) -> Option<Value> {
    let reason = result.err().map(|error| error.to_string());
    let applied = reason.is_none();
    let (kind, value) = match command {
        Command::Resize {
            session_id,
            identity,
        } => (
            if applied {
                "term.resizeApplied"
            } else {
                "term.resizeRejected"
            },
            serde_json::to_value(ResizeResult {
                session_id: session_id.clone(),
                runtime_incarnation_id: identity.expected_runtime_incarnation_id.clone(),
                identity: identity.clone(),
                reason,
            }),
        ),
        Command::Focus {
            request_id,
            session_id,
            expected_runtime_incarnation_id,
            client_id,
            subscription_generation,
            ..
        } => (
            if applied {
                "term.focusApplied"
            } else {
                "term.focusRejected"
            },
            serde_json::to_value(FocusResult {
                session_id: session_id.clone(),
                request_id: request_id.clone(),
                runtime_incarnation_id: expected_runtime_incarnation_id.clone(),
                subscription_id: client_id.clone(),
                subscription_generation: *subscription_generation,
                reason,
            }),
        ),
        _ => return None,
    };
    let mut value = value.ok()?;
    value["type"] = json!(kind);
    Some(value)
}

impl EventBody {
    pub fn new(value: Value) -> Result<Self> {
        serde_json::from_value(value).map_err(Error::from)
    }

    pub fn request_id(&self) -> Option<&str> {
        match self {
            Self::AuthDeviceCode { request_id, .. }
            | Self::AuthBrowser { request_id, .. }
            | Self::AuthDeletionPending { request_id, .. }
            | Self::AuthResult { request_id, .. }
            | Self::AuthError { request_id, .. }
            | Self::ConnectionResult { request_id, .. }
            | Self::ConnectionError { request_id, .. }
            | Self::AppResult { request_id, .. }
            | Self::AppError { request_id, .. }
            | Self::FriendsResult { request_id, .. }
            | Self::FriendsError { request_id, .. }
            | Self::DevicesResult { request_id, .. }
            | Self::DevicesError { request_id, .. }
            | Self::PushResult { request_id, .. }
            | Self::PushError { request_id, .. }
            | Self::SessionResult { request_id, .. }
            | Self::SessionError { request_id, .. }
            | Self::ProjectResult { request_id, .. }
            | Self::ProjectError { request_id, .. }
            | Self::SharingWaiting { request_id, .. }
            | Self::SharingResult { request_id, .. }
            | Self::SharingError { request_id, .. }
            | Self::ProviderResult { request_id, .. }
            | Self::ProviderError { request_id, .. }
            | Self::FoldersResult { request_id, .. }
            | Self::FoldersError { request_id, .. }
            | Self::DosiResult { request_id, .. }
            | Self::DosiError { request_id, .. }
            | Self::CanvasResult { request_id, .. }
            | Self::CanvasError { request_id, .. }
            | Self::BrowserResult { request_id, .. }
            | Self::BrowserError { request_id, .. }
            | Self::ScreenResult { request_id, .. }
            | Self::ScreenError { request_id, .. }
            | Self::DocumentResult { request_id, .. }
            | Self::DocumentError { request_id, .. }
            | Self::ChatResult { request_id, .. }
            | Self::ChatError { request_id, .. }
            | Self::PowerResult { request_id, .. }
            | Self::PowerError { request_id, .. }
            | Self::RepositoriesResult { request_id, .. }
            | Self::RepositoriesError { request_id, .. } => Some(request_id),
            _ => None,
        }
    }

    pub fn is_answer(&self) -> bool {
        self.request_id().is_some() && is_final(self.kind())
    }

    pub const fn kind(&self) -> &'static str {
        match self {
            Self::SystemReady { .. } => "system.ready",
            Self::SystemUpdateRequired {} => "system.updateRequired",
            Self::SystemRestart { .. } => "system.restart",
            Self::Connection { .. } => "connection.state",
            Self::ConnectionResult { .. } => "connection.result",
            Self::ConnectionError { .. } => "connection.error",
            Self::AppResult { .. } => "app.result",
            Self::AppError { .. } => "app.error",
            Self::AuthReady { .. } => "auth.ready",
            Self::AuthRequired { .. } => "auth.required",
            Self::AuthRestoring { .. } => "auth.restoring",
            Self::AuthDeviceCode { .. } => "auth.device_code",
            Self::AuthBrowser { .. } => "auth.browser",
            Self::AuthFinalizing {} => "auth.finalizing",
            Self::AuthDeletionPending { .. } => "auth.deletion_pending",
            Self::AuthResult { .. } => "auth.result",
            Self::AuthError { .. } => "auth.error",
            Self::FriendsSnapshot { .. } => "friends.snapshot",
            Self::FriendsResult { .. } => "friends.result",
            Self::FriendsError { .. } => "friends.error",
            Self::DevicesList { .. } => "devices.list",
            Self::DevicesHosts { .. } => "devices.hosts",
            Self::DeviceLinksSnapshot { .. } => "devices.link.snapshot",
            Self::DeviceLinkResolved { .. } => "devices.link.resolved",
            Self::DeviceLinkSelfResolved { .. } => "devices.link.selfResolved",
            Self::DeviceLinkOfferResolved { .. } => "devices.link.offerResolved",
            Self::DevicesResult { .. } => "devices.result",
            Self::DevicesError { .. } => "devices.error",
            Self::PushResult { .. } => "push.result",
            Self::PushError { .. } => "push.error",
            Self::SessionsSnapshot { .. } => "sessions.snapshot",
            Self::SessionShow { .. } => "session.show",
            Self::SessionFile { .. } => "session.file",
            Self::SessionResult { .. } => "session.result",
            Self::SessionError { .. } => "session.error",
            Self::ProjectSnapshot { .. } => "project.snapshot",
            Self::ProjectsSnapshot { .. } => "projects.snapshot",
            Self::ProjectResult { .. } => "project.result",
            Self::ProjectError { .. } => "project.error",
            Self::SharingApproval { .. } => "sharing.approval",
            Self::SharingApprovalEnded { .. } => "sharing.approvalEnded",
            Self::SharingWaiting { .. } => "sharing.waiting",
            Self::SharingResult { .. } => "sharing.result",
            Self::SharingError { .. } => "sharing.error",
            Self::ProviderResult { .. } => "provider.result",
            Self::ProviderError { .. } => "provider.error",
            Self::FoldersResult { .. } => "folders.result",
            Self::FoldersError { .. } => "folders.error",
            Self::PowerState { .. } => "power.state",
            Self::PowerResult { .. } => "power.result",
            Self::PowerError { .. } => "power.error",
            Self::RepositoriesResult { .. } => "repositories.result",
            Self::RepositoriesError { .. } => "repositories.error",
            Self::ProjectShow { .. } => "project.show",
            Self::DosiSnapshot { .. } => "dosi.snapshot",
            Self::DosiItem { .. } => "dosi.item",
            Self::DosiResult { .. } => "dosi.result",
            Self::DosiError { .. } => "dosi.error",
            Self::CanvasResult { .. } => "canvas.result",
            Self::CanvasError { .. } => "canvas.error",
            Self::BrowserResult { .. } => "browser.result",
            Self::BrowserError { .. } => "browser.error",
            Self::ScreenResult { .. } => "screen.result",
            Self::ScreenError { .. } => "screen.error",
            Self::DocumentResult { .. } => "document.result",
            Self::DocumentError { .. } => "document.error",
            Self::DocumentOpened { .. } => "document.opened",
            Self::DocumentLost { .. } => "document.lost",
            Self::DocumentFrame { .. } => "document.frame",
            Self::DocumentClosed { .. } => "document.closed",
            Self::ChatResult { .. } => "chat.result",
            Self::ChatError { .. } => "chat.error",
            Self::NotesFrame { .. } => "notes.frame",
            Self::TerminalBell { .. } => "term.bell",
            Self::TerminalAttention { .. } => "term.attention",
            Self::TerminalNotification { .. } => "term.notification",
        }
    }
}

impl Event {
    pub fn new(user: Option<String>, epoch: u64, value: Value) -> Result<Self> {
        Ok(Self {
            account_user_id: user,
            account_epoch: epoch,
            event: EventBody::new(value)?,
            recipient: None,
        })
    }

    pub fn reaches(&self, consumer: Uuid) -> bool {
        self.recipient.is_none_or(|recipient| recipient == consumer)
    }
}

fn account_user<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Option<String>, D::Error> {
    let user = Option::<String>::deserialize(deserializer)?;
    if let Some(id) = &user {
        parse_id(id).map_err(serde::de::Error::custom)?;
    }
    Ok(user)
}

fn computer<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Option<String>, D::Error> {
    let device = Option::<String>::deserialize(deserializer)?;
    if let Some(device) = &device {
        text(device, "computer", 1024).map_err(serde::de::Error::custom)?;
    }
    Ok(device)
}

fn validated_command<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Command, D::Error> {
    let command = Command::deserialize(deserializer)?;
    command.validate().map_err(serde::de::Error::custom)?;
    Ok(command)
}

impl Command {
    pub fn operation(&self) -> &'static str {
        match self {
            Self::Login { .. } => "auth.login.start",
            Self::FinishLogin { .. } => "auth.login.finish",
            Self::CancelLogin { .. } => "auth.login.cancel",
            Self::Logout { .. } => "auth.logout",
            Self::DeleteAccount { .. } => "auth.deleteAccount",
            Self::CancelDeleteAccount { .. } => "auth.deleteAccount.cancel",
            Self::RefreshAuth { .. } => "auth.refresh",
            Self::RefreshDevices { .. } => "devices.refresh",
            Self::RetryConnection { .. } => "connection.retry",
            Self::RevokeDevice { .. } => "devices.revoke",
            Self::CheckDevice { .. } => "devices.link.check",
            Self::ApproveDevice { .. } => "devices.link.approve",
            Self::LinkDevice { .. } => "devices.link.startSelf",
            Self::CancelDeviceLink { .. } => "devices.link.cancelSelf",
            Self::OfferDevice { .. } => "devices.link.offer",
            Self::CancelDeviceOffer { .. } => "devices.link.offer.cancel",
            Self::ResetDevices { .. } => "devices.reset",
            Self::CancelReset { .. } => "devices.reset.cancel",
            Self::CreateRecoveryKey { .. } => "devices.recovery.create",
            Self::UseRecoveryKey { .. } => "devices.recovery.use",
            Self::RegisterPush { .. } => "push.register",
            Self::UnregisterPush { .. } => "push.unregister",
            Self::RefreshFriends { .. } => "friends.refresh",
            Self::Befriend { .. } => "friends.befriend",
            Self::AcceptFriend { .. } => "friends.request.accept",
            Self::RejectFriend { .. } => "friends.request.reject",
            Self::CancelFriend { .. } => "friends.request.cancel",
            Self::RemoveFriend { .. } => "friends.remove",
            Self::BlockFriend { .. } => "friends.block",
            Self::UnblockFriend { .. } => "friends.unblock",
            Self::ReportFriend { .. } => "friends.report",
            Self::TrustFriend { .. } => "friends.identity.trust",
            Self::VerifyFriend { .. } => "friends.verify",
            Self::FriendInvite { .. } => "friends.invite",
            Self::ListSessions { .. } => "session.list",
            Self::RestoreSessions { .. } => "session.restore",
            Self::ListSessionDetails { .. } => "session.details",
            Self::SuggestBranch { .. } => "session.suggestBranch",
            Self::CreateSession { .. } => "session.create",
            Self::RenameSession { .. } => "session.rename",
            Self::CloseSession { .. } => "session.close",
            Self::InterruptSession { .. } => "session.interrupt",
            Self::ContinueSession { .. } => "session.continue",
            Self::ShowChanges { .. } => "session.changes",
            Self::RunInSession { .. } => "session.run",
            Self::Input { .. } => "session.input",
            Self::Picture { .. } => "session.picture",
            Self::Files { .. } => "session.files",
            Self::Message { .. } => "session.message",
            Self::ChangeAgent { .. } => "session.agent",
            Self::Visible { .. } => "session.visible",
            Self::Presence { .. } => "app.presence",
            Self::Lifecycle { .. } => "app.lifecycle",
            Self::NetworkChanged { .. } => "app.network",
            Self::Resync { .. } => "app.resync",
            Self::Look { .. } => "app.look",
            Self::Read { .. } => "session.read",
            Self::Show { .. } => "session.show",
            Self::OpenRemote { .. } => "session.openRemote",
            Self::DisconnectRemote { .. } => "session.disconnect",
            Self::ShareSession { .. } => "session.share",
            Self::LeaveSession { .. } => "session.leave",
            Self::HideSession { .. } => "session.hide",
            Self::PickFace { .. } => "session.face",
            Self::ArrangeSessions { .. } => "session.arrange",
            Self::MarkSession { .. } => "session.unread",
            Self::AttachSession { .. } => "session.attachProject",
            Self::AnswerSharing { .. } => "sharing.answer",
            Self::ActInProject { .. } => "project.act",
            Self::CanvasShow { .. } => "canvas.show",
            Self::CanvasBrowse { .. } => "canvas.browser",
            Self::CanvasAsk { .. } => "canvas.request",
            Self::CanvasAttach { .. } => "canvas.attach",
            Self::CanvasDocument { .. } => "canvas.document",
            Self::BrowserStatus { .. } => "browser.status",
            Self::BrowserCopy { .. } => "browser.copy",
            Self::BrowserForget { .. } => "browser.forget",
            Self::BrowserClear { .. } => "browser.clear",
            Self::BrowserGet { .. } => "browser.get",
            Self::BrowserSet { .. } => "browser.set",
            Self::ScreenStatus { .. } => "screen.status",
            Self::ScreenAllow { .. } => "screen.allow",
            Self::DocumentOpen { .. } => "document.open",
            Self::DocumentSend { .. } => "document.send",
            Self::DocumentClose { .. } => "document.close",
            Self::ChatSend { .. } => "chat.send",
            Self::ChatPicture { .. } => "chat.picture",
            Self::NotesSend { .. } => "notes.send",
            Self::ShowProject { .. } => "project.show",
            Self::ListProjects { .. } => "project.list",
            Self::CreateProject { .. } => "project.create",
            Self::RenameProject { .. } => "project.rename",
            Self::DeleteProject { .. } => "project.delete",
            Self::SeeProject { .. } => "project.seen",
            Self::MarkProject { .. } => "project.unread",
            Self::OpenProject { .. } => "project.open",
            Self::InviteProject { .. } => "project.invite",
            Self::AcceptProject { .. } => "project.invitation.accept",
            Self::RejectProject { .. } => "project.invitation.reject",
            Self::RemoveProjectMember { .. } => "project.removeMember",
            Self::LeaveProject { .. } => "project.leave",
            Self::DiscoverConversations { .. } => "provider.discoverConversations",
            Self::ReadConversation { .. } => "provider.readConversation",
            Self::InspectProvider { .. } => "provider.inspect",
            Self::InspectAgents { .. } => "provider.agents",
            Self::InspectAgentModels { .. } => "provider.agentModels",
            Self::InspectUsage { .. } => "provider.usage",
            Self::AddAgentAccount { .. } => "provider.addAccount",
            Self::ChooseAgent { .. } => "provider.choose",
            Self::ListFolders { .. } => "folders.list",
            Self::Sleep { .. } => "power.sleep",
            Self::KeepAwake { .. } => "power.keepAwake",
            Self::Wake { .. } => "power.wake",
            Self::TestWake { .. } => "power.test",
            Self::DescribeWake { .. } => "power.describe",
            Self::SignalWake { .. } => "power.signal",
            Self::RecordWakeTest { .. } => "power.tested",
            Self::ListRepositories { .. } => "repositories.list",
            Self::DosiSend { .. } => "dosi.send",
            Self::DosiStop { .. } => "dosi.stop",
            Self::DosiUnqueue { .. } => "dosi.unqueue",
            Self::DosiAnswer { .. } => "dosi.answer",
            Self::DosiAsk { .. } => "dosi.ask",
            Self::DosiNew { .. } => "dosi.new",
            Self::DosiUse { .. } => "dosi.use",
            Self::DosiConfigure { .. } => "dosi.setup",
            Self::DosiReadInstructions { .. } => "dosi.instructions.read",
            Self::DosiWriteInstructions { .. } => "dosi.instructions.write",
            Self::DosiHistory { .. } => "dosi.history",
            Self::Resize { .. } => "session.resize",
            Self::Focus { .. } => "session.focus",
            Self::Blur { .. } => "session.blur",
        }
    }
    pub const fn is_dosi(&self) -> bool {
        matches!(
            self,
            Self::DosiSend { .. }
                | Self::DosiStop { .. }
                | Self::DosiUnqueue { .. }
                | Self::DosiAnswer { .. }
                | Self::DosiAsk { .. }
                | Self::DosiNew { .. }
                | Self::DosiUse { .. }
                | Self::DosiConfigure { .. }
                | Self::DosiReadInstructions { .. }
                | Self::DosiWriteInstructions { .. }
                | Self::DosiHistory { .. }
        )
    }

    pub const fn runs_on_other_computers(&self) -> bool {
        matches!(
            self,
            Self::InspectAgents { .. }
                | Self::InspectAgentModels { .. }
                | Self::InspectUsage { .. }
                | Self::AddAgentAccount { .. }
                | Self::ChooseAgent { .. }
                | Self::ListFolders { .. }
                | Self::ListSessionDetails { .. }
                | Self::CreateSession { resume: None, .. }
                | Self::ShareSession { .. }
                | Self::Sleep { .. }
                | Self::KeepAwake { .. }
                | Self::DescribeWake { .. }
                | Self::SignalWake { .. }
                | Self::RecordWakeTest { .. }
        )
    }

    pub fn request_id(&self) -> &str {
        match self {
            Self::Resize { identity, .. } => &identity.request_id,
            Self::Login { request_id, .. }
            | Self::FinishLogin { request_id, .. }
            | Self::CancelLogin { request_id }
            | Self::Logout { request_id }
            | Self::DeleteAccount { request_id }
            | Self::CancelDeleteAccount { request_id }
            | Self::RefreshAuth { request_id }
            | Self::RefreshDevices { request_id }
            | Self::RetryConnection { request_id }
            | Self::RevokeDevice { request_id, .. }
            | Self::CheckDevice { request_id, .. }
            | Self::ApproveDevice { request_id, .. }
            | Self::LinkDevice { request_id, .. }
            | Self::CancelDeviceLink { request_id }
            | Self::OfferDevice { request_id }
            | Self::CancelDeviceOffer { request_id }
            | Self::ResetDevices { request_id }
            | Self::CancelReset { request_id, .. }
            | Self::CreateRecoveryKey { request_id }
            | Self::UseRecoveryKey { request_id, .. }
            | Self::RegisterPush { request_id, .. }
            | Self::UnregisterPush { request_id }
            | Self::RefreshFriends { request_id }
            | Self::Befriend { request_id, .. }
            | Self::AcceptFriend { request_id, .. }
            | Self::RejectFriend { request_id, .. }
            | Self::CancelFriend { request_id, .. }
            | Self::RemoveFriend { request_id, .. }
            | Self::BlockFriend { request_id, .. }
            | Self::UnblockFriend { request_id, .. }
            | Self::ReportFriend { request_id, .. }
            | Self::TrustFriend { request_id, .. }
            | Self::VerifyFriend { request_id, .. }
            | Self::FriendInvite { request_id }
            | Self::ListSessions { request_id }
            | Self::RestoreSessions { request_id }
            | Self::ListSessionDetails { request_id, .. }
            | Self::SuggestBranch { request_id }
            | Self::CreateSession { request_id, .. }
            | Self::RenameSession { request_id, .. }
            | Self::CloseSession { request_id, .. }
            | Self::InterruptSession { request_id, .. }
            | Self::ContinueSession { request_id, .. }
            | Self::ShowChanges { request_id, .. }
            | Self::RunInSession { request_id, .. }
            | Self::Input { request_id, .. }
            | Self::Picture { request_id, .. }
            | Self::Files { request_id, .. }
            | Self::Message { request_id, .. }
            | Self::ChangeAgent { request_id, .. }
            | Self::Visible { request_id, .. }
            | Self::Presence { request_id, .. }
            | Self::Lifecycle { request_id, .. }
            | Self::NetworkChanged { request_id }
            | Self::Resync { request_id }
            | Self::Look { request_id, .. }
            | Self::Read { request_id, .. }
            | Self::Show { request_id, .. }
            | Self::OpenRemote { request_id, .. }
            | Self::DisconnectRemote { request_id, .. }
            | Self::ShareSession { request_id, .. }
            | Self::LeaveSession { request_id, .. }
            | Self::HideSession { request_id, .. }
            | Self::PickFace { request_id, .. }
            | Self::ArrangeSessions { request_id, .. }
            | Self::MarkSession { request_id, .. }
            | Self::AttachSession { request_id, .. }
            | Self::AnswerSharing { request_id, .. }
            | Self::ActInProject { request_id, .. }
            | Self::CanvasShow { request_id, .. }
            | Self::CanvasBrowse { request_id, .. }
            | Self::CanvasAsk { request_id, .. }
            | Self::CanvasAttach { request_id, .. }
            | Self::CanvasDocument { request_id, .. }
            | Self::BrowserStatus { request_id }
            | Self::BrowserCopy { request_id, .. }
            | Self::BrowserForget { request_id }
            | Self::BrowserClear { request_id }
            | Self::BrowserGet { request_id }
            | Self::BrowserSet { request_id, .. }
            | Self::ScreenStatus { request_id }
            | Self::ScreenAllow { request_id, .. }
            | Self::DocumentOpen { request_id, .. }
            | Self::DocumentSend { request_id, .. }
            | Self::DocumentClose { request_id, .. }
            | Self::ChatSend { request_id, .. }
            | Self::ChatPicture { request_id, .. }
            | Self::NotesSend { request_id, .. }
            | Self::ListProjects { request_id }
            | Self::ShowProject { request_id, .. }
            | Self::CreateProject { request_id, .. }
            | Self::RenameProject { request_id, .. }
            | Self::DeleteProject { request_id, .. }
            | Self::SeeProject { request_id, .. }
            | Self::MarkProject { request_id, .. }
            | Self::OpenProject { request_id, .. }
            | Self::InviteProject { request_id, .. }
            | Self::AcceptProject { request_id, .. }
            | Self::RejectProject { request_id, .. }
            | Self::RemoveProjectMember { request_id, .. }
            | Self::LeaveProject { request_id, .. }
            | Self::DiscoverConversations { request_id, .. }
            | Self::ReadConversation { request_id, .. }
            | Self::InspectProvider { request_id, .. }
            | Self::InspectAgents { request_id }
            | Self::InspectAgentModels { request_id, .. }
            | Self::InspectUsage { request_id }
            | Self::AddAgentAccount { request_id, .. }
            | Self::ChooseAgent { request_id, .. }
            | Self::ListFolders { request_id, .. }
            | Self::Sleep { request_id }
            | Self::KeepAwake { request_id, .. }
            | Self::Wake { request_id, .. }
            | Self::TestWake { request_id, .. }
            | Self::DescribeWake { request_id }
            | Self::SignalWake { request_id, .. }
            | Self::RecordWakeTest { request_id, .. }
            | Self::ListRepositories { request_id, .. }
            | Self::DosiSend { request_id, .. }
            | Self::DosiStop { request_id }
            | Self::DosiUnqueue { request_id, .. }
            | Self::DosiAnswer { request_id, .. }
            | Self::DosiAsk { request_id, .. }
            | Self::DosiNew { request_id }
            | Self::DosiUse { request_id, .. }
            | Self::DosiConfigure { request_id, .. }
            | Self::DosiReadInstructions { request_id }
            | Self::DosiWriteInstructions { request_id, .. }
            | Self::DosiHistory { request_id, .. }
            | Self::Focus { request_id, .. }
            | Self::Blur { request_id, .. } => request_id,
        }
    }
    pub fn session_id(&self) -> Option<&str> {
        match self {
            Self::RenameSession { session_id, .. }
            | Self::CloseSession { session_id, .. }
            | Self::InterruptSession { session_id, .. }
            | Self::ContinueSession { session_id, .. }
            | Self::ShowChanges { session_id, .. }
            | Self::RunInSession { session_id, .. }
            | Self::Input { session_id, .. }
            | Self::Picture { session_id, .. }
            | Self::Files { session_id, .. }
            | Self::Message { session_id, .. }
            | Self::ChangeAgent { session_id, .. }
            | Self::Read { session_id, .. }
            | Self::Show { session_id, .. }
            | Self::OpenRemote { session_id, .. }
            | Self::DisconnectRemote { session_id, .. }
            | Self::ShareSession { session_id, .. }
            | Self::LeaveSession { session_id, .. }
            | Self::HideSession { session_id, .. }
            | Self::PickFace { session_id, .. }
            | Self::MarkSession { session_id, .. }
            | Self::AttachSession { session_id, .. }
            | Self::CanvasShow { session_id, .. }
            | Self::CanvasBrowse { session_id, .. }
            | Self::CanvasAsk { session_id, .. }
            | Self::CanvasAttach { session_id, .. }
            | Self::CanvasDocument { session_id, .. }
            | Self::DocumentOpen { session_id, .. }
            | Self::Resize { session_id, .. }
            | Self::Focus { session_id, .. }
            | Self::Blur { session_id, .. } => Some(session_id),
            _ => None,
        }
    }
    fn validate_resource_ids(&self) -> Result<()> {
        match self {
            Self::RenameSession {
                expected_runtime_incarnation_id,
                ..
            }
            | Self::CloseSession {
                expected_runtime_incarnation_id,
                ..
            }
            | Self::InterruptSession {
                expected_runtime_incarnation_id,
                ..
            }
            | Self::ContinueSession {
                expected_runtime_incarnation_id,
                ..
            }
            | Self::ShowChanges {
                expected_runtime_incarnation_id,
                ..
            }
            | Self::RunInSession {
                expected_runtime_incarnation_id,
                ..
            }
            | Self::Input {
                expected_runtime_incarnation_id,
                ..
            }
            | Self::Picture {
                expected_runtime_incarnation_id,
                ..
            }
            | Self::Files {
                expected_runtime_incarnation_id,
                ..
            }
            | Self::Message {
                expected_runtime_incarnation_id,
                ..
            }
            | Self::Read {
                expected_runtime_incarnation_id,
                ..
            }
            | Self::ShareSession {
                expected_runtime_incarnation_id,
                ..
            }
            | Self::LeaveSession {
                expected_runtime_incarnation_id,
                ..
            }
            | Self::HideSession {
                expected_runtime_incarnation_id,
                ..
            }
            | Self::AttachSession {
                expected_runtime_incarnation_id,
                ..
            }
            | Self::Focus {
                expected_runtime_incarnation_id,
                ..
            }
            | Self::Blur {
                expected_runtime_incarnation_id,
                ..
            } => {
                parse_id(expected_runtime_incarnation_id)?;
            }
            _ => {}
        }
        match self {
            Self::AttachSession {
                project_id: Some(project_id),
                ..
            }
            | Self::ListRepositories {
                project_id: Some(project_id),
                ..
            }
            | Self::RenameProject { project_id, .. }
            | Self::DeleteProject { project_id, .. }
            | Self::OpenProject { project_id, .. }
            | Self::ShowProject { project_id, .. }
            | Self::SeeProject { project_id, .. }
            | Self::MarkProject { project_id, .. }
            | Self::LeaveProject { project_id, .. } => {
                parse_id(project_id)?;
            }
            Self::InviteProject {
                project_id,
                user_id,
                ..
            }
            | Self::RemoveProjectMember {
                project_id,
                user_id,
                ..
            } => {
                parse_id(project_id)?;
                parse_id(user_id)?;
            }
            Self::AcceptProject { invitation_id, .. }
            | Self::RejectProject { invitation_id, .. } => {
                parse_id(invitation_id)?;
            }
            _ => {}
        }
        Ok(())
    }

    fn validate_provider(&self) -> Result<()> {
        match self {
            Self::DiscoverConversations {
                working_directory,
                cursor,
                limit,
                max_bytes,
                ..
            } => {
                if let Some(directory) = working_directory {
                    directory_input(directory)?;
                }
                if let Some(cursor) = cursor {
                    text(cursor, "cursor", 128)?;
                }
                bound(*limit, 100, "limit")?;
                bound(*max_bytes, 512 * 1024, "maxBytes")?;
            }
            Self::ReadConversation {
                working_directory,
                native_conversation_id,
                limit,
                max_bytes,
                ..
            } => {
                directory_input(working_directory)?;
                parse_id(native_conversation_id)?;
                bound(*limit, 500, "limit")?;
                bound(*max_bytes, 1024 * 1024, "maxBytes")?;
            }
            Self::InspectProvider {
                working_directory: Some(directory),
                ..
            }
            | Self::ListFolders {
                path: Some(directory),
                ..
            } => directory_input(directory)?,
            _ => {}
        }
        Ok(())
    }

    fn validate_canvas(&self) -> Result<()> {
        match self {
            Self::CanvasShow {
                paths,
                address,
                browser,
                screen,
                folder,
                ..
            } => {
                if (paths.is_empty() && address.is_none() && !browser && screen.is_none())
                    || paths.len() > crate::canvas::MOST_PATHS
                {
                    return Err(Error::Invalid(format!(
                        "Show 1 to {} files, an address, the browser or the screen.",
                        crate::canvas::MOST_PATHS
                    )));
                }
                if let Some(crate::canvas::ScreenShown::Window { words }) = screen
                    && (words.trim().is_empty() || words.len() > MOST_WINDOW_WORDS)
                {
                    return Err(Error::Invalid(format!(
                        "Name the window in 1 to {MOST_WINDOW_WORDS} bytes of its app or title."
                    )));
                }
                for path in paths {
                    absolute_input(path, "file")?;
                }
                if let Some(address) = address
                    && !crate::canvas::is_address(address)
                {
                    return Err(Error::Invalid(
                        "Show a web address (http or https) or a file address (file).".to_owned(),
                    ));
                }
                absolute_input(folder, "working directory")?;
            }
            Self::CanvasBrowse {
                folder, arguments, ..
            } => {
                absolute_input(folder, "working directory")?;
                if arguments.len() > crate::canvas::MOST_ARGUMENTS
                    || arguments.iter().any(|argument| {
                        argument.len() > MAX_COMMAND_BYTES / 2 || argument.contains('\0')
                    })
                {
                    return Err(Error::Invalid(
                        "The browser command has too many or too long words.".to_owned(),
                    ));
                }
            }
            Self::CanvasDocument {
                folder, arguments, ..
            } => {
                absolute_input(folder, "working directory")?;
                if arguments.len() > crate::canvas::MOST_ARGUMENTS
                    || arguments.iter().any(|argument| {
                        argument.len() > MAX_COMMAND_BYTES / 2 || argument.contains('\0')
                    })
                {
                    return Err(Error::Invalid(
                        "The document command has too many or too long words.".to_owned(),
                    ));
                }
            }
            Self::DocumentOpen { pipe, key, .. } => {
                parse_id(pipe)?;
                text(key, "file", 4096)?;
            }
            Self::DocumentSend { pipe, data, .. } => {
                parse_id(pipe)?;
                if data.len() > crate::canvas::PART_BYTES.div_ceil(3) * 4 {
                    return Err(Error::Invalid("The document part is too long.".to_owned()));
                }
            }
            Self::DocumentClose { pipe, .. } => {
                parse_id(pipe)?;
            }
            Self::ChatSend {
                pipe,
                message_id,
                pictures,
                files,
                ..
            } => {
                parse_id(pipe)?;
                if !crate::chat::is_message_id(message_id) {
                    return Err(Error::Invalid(format!(
                        "A message id has 1 to {} bytes.",
                        crate::chat::MOST_MESSAGE_ID
                    )));
                }
                if pictures.len() + files.len() > crate::terminal::MOST_MESSAGE_FILES {
                    return Err(Error::Text(crate::terminal::too_many_files()));
                }
                if pictures
                    .iter()
                    .chain(files)
                    .any(|file| !std::path::Path::new(file).is_absolute())
                {
                    return Err(Error::Invalid(
                        "Name the file by its absolute path.".to_owned(),
                    ));
                }
            }
            Self::ChatPicture { pipe, name, .. } => {
                parse_id(pipe)?;
                if !crate::terminal::is_picture_name(name) {
                    return Err(Error::Invalid(
                        "Name a picture of the chat as the chat names it.".to_owned(),
                    ));
                }
            }
            Self::CanvasAsk { request, .. } if !request.is_valid() => {
                return Err(Error::Invalid(
                    "The canvas request is not valid.".to_owned(),
                ));
            }
            _ => {}
        }
        Ok(())
    }

    fn validate_dosi(&self) -> Result<()> {
        use crate::dosi::{
            MAX_ANSWER_BYTES, MAX_INSTRUCTIONS_BYTES, MAX_MESSAGE_BYTES, MAX_OPTION_BYTES,
            MAX_OPTIONS, MAX_QUESTION_BYTES,
        };
        match self {
            Self::DosiSend {
                text,
                context,
                device,
                ..
            } => {
                writing(text, "message", MAX_MESSAGE_BYTES)?;
                if let Some(context) = context {
                    for id in [&context.terminal, &context.project].into_iter().flatten() {
                        parse_id(id)?;
                    }
                }
                if let Some(device) = device {
                    parse_id(device)?;
                }
            }
            Self::DosiUnqueue { queued_id: id, .. } | Self::DosiHistory { before: id, .. } => {
                parse_id(id)?;
            }
            Self::DosiAnswer {
                item_id, choices, ..
            } => {
                parse_id(item_id)?;
                if choices.is_empty() || choices.len() > MAX_OPTIONS + 1 {
                    return Err(Error::Refused(text!(
                        "Choose one to eight answers, and add at most one of your own."
                    )));
                }
                for choice in choices {
                    text(choice, "answer", MAX_ANSWER_BYTES)?;
                    if choice.trim().is_empty() {
                        return Err(Error::Refused(text!("An answer cannot be empty.")));
                    }
                }
            }
            Self::DosiAsk {
                token,
                question,
                options,
                keys,
                terminal,
                ..
            } => {
                parse_id(token)?;
                text(question, "question", MAX_QUESTION_BYTES)?;
                if options.is_empty() || options.len() > MAX_OPTIONS {
                    return Err(Error::Invalid("Give one to eight choices.".to_owned()));
                }
                let mut seen = std::collections::BTreeSet::new();
                for option in options {
                    text(option, "choice", MAX_OPTION_BYTES)?;
                    if !seen.insert(option) {
                        return Err(Error::Invalid("Each choice must be different.".to_owned()));
                    }
                }
                if !keys.is_empty() && (terminal.is_none() || keys.len() != options.len()) {
                    return Err(Error::Invalid(
                        "Give the keys of every choice, and the session they go to.".to_owned(),
                    ));
                }
                if terminal.is_some() && options.iter().any(|option| is_bare_key(option)) {
                    return Err(Error::Invalid(
                        "Give each choice the words that the person reads, = and what to type, as Allow=y."
                            .to_owned(),
                    ));
                }
                for typed in keys {
                    if typed.len() > MAX_OPTION_BYTES || typed.chars().any(char::is_control) {
                        return Err(Error::Invalid(format!(
                            "keys must contain at most {MAX_OPTION_BYTES} bytes without control characters"
                        )));
                    }
                }
                if let Some(terminal) = terminal {
                    text(terminal, "terminal", 128)?;
                }
            }
            Self::DosiWriteInstructions {
                text: Some(instructions),
                ..
            } if instructions.trim().is_empty() => {}
            Self::DosiWriteInstructions {
                text: Some(instructions),
                ..
            } => writing(instructions, "instructions", MAX_INSTRUCTIONS_BYTES)?,
            _ => {}
        }
        Ok(())
    }

    pub fn validate(&self) -> Result<()> {
        if let Self::ActInProject {
            project_id, action, ..
        } = self
        {
            parse_id(project_id)?;
            action.validate()?;
        }
        parse_id(self.request_id())?;
        if let Some(id) = self.session_id() {
            parse_id(id)?;
        }
        match self {
            Self::CreateSession { name, .. } if name.is_empty() => {}
            Self::CreateSession { name, .. }
            | Self::RenameSession { name, .. }
            | Self::CreateProject { name, .. }
            | Self::RenameProject { name, .. } => {
                text(name, "name", 128)?;
                text(name.trim(), "name", 128)?;
            }
            Self::RunInSession { command, agent, .. } => {
                if let Some(command) = command {
                    text(command, "command", 1024)?;
                    text(command.trim(), "command", 1024)?;
                }
                if let Some(agent) = agent {
                    agent_start(agent)?;
                }
            }
            Self::Visible { session_ids, .. } => {
                if session_ids.len() > 256 {
                    return Err(Error::Invalid(
                        "Name at most 256 visible sessions.".to_owned(),
                    ));
                }
                for id in session_ids {
                    parse_id(id)?;
                }
            }
            Self::ArrangeSessions { session_ids, .. } => {
                if session_ids.len() > 128 {
                    return Err(Error::Invalid("Arrange at most 128 sessions.".to_owned()));
                }
                for id in session_ids {
                    parse_id(id)?;
                }
            }
            Self::Input { text, .. }
                if text.is_empty() || text.len() > crate::terminal::TERMINAL_INPUT_MAX_BYTES =>
            {
                return Err(Error::Invalid(
                    "Input must contain 1 byte to 1 MiB.".to_owned(),
                ));
            }
            Self::Picture { path, .. } | Self::CanvasAttach { path, .. }
                if !std::path::Path::new(path).is_absolute() =>
            {
                return Err(Error::Invalid(
                    "Name the file by its absolute path.".to_owned(),
                ));
            }
            Self::Files { paths, .. }
                if paths.is_empty()
                    || paths.len() > crate::terminal::MOST_PASTED_PATHS
                    || paths
                        .iter()
                        .any(|path| !std::path::Path::new(path).is_absolute()) =>
            {
                return Err(Error::Invalid(format!(
                    "A paste takes 1 to {} files, each named by its absolute path.",
                    crate::terminal::MOST_PASTED_PATHS
                )));
            }
            Self::Message { text, .. }
                if text.trim().is_empty() || text.len() > MESSAGE_MAX_BYTES =>
            {
                return Err(Error::Invalid(format!(
                    "A message has 1 to {MESSAGE_MAX_BYTES} bytes. Put longer text in a file and name the file."
                )));
            }
            Self::Message {
                from_session_id,
                agent,
                ..
            } => {
                if let Some(from) = from_session_id {
                    parse_id(from)?;
                }
                if let Some(agent) = agent {
                    text(agent, "agent", 64)?;
                }
            }
            Self::ChangeAgent {
                expected_runtime_incarnation_id,
                change,
                ..
            } => {
                parse_id(expected_runtime_incarnation_id)?;
                if change.is_empty() || !change.is_valid() {
                    return Err(Error::Invalid(
                        "Change the model, effort, context window, fast mode, permissions or output of the agent."
                            .to_owned(),
                    ));
                }
            }
            Self::AddAgentAccount { name, .. } => text(name, "name", 64)?,
            Self::ChooseAgent {
                change: AgentChoiceChange::Pick(pick),
                ..
            }
            | Self::DosiConfigure {
                change: AgentChoiceChange::Pick(pick),
                ..
            } => {
                for value in [&pick.account, &pick.model, &pick.effort, &pick.context]
                    .into_iter()
                    .flatten()
                {
                    text(value, "choice", 128)?;
                }
            }
            _ => {}
        }
        self.validate_resource_ids()?;
        self.validate_provider()?;
        self.validate_dosi()?;
        self.validate_canvas()?;
        match self {
            Self::RevokeDevice { device_id, .. }
            | Self::Wake { device_id, .. }
            | Self::TestWake { device_id, .. } => text(device_id, "deviceId", 1024)?,
            Self::SignalWake { sleeper, .. } => sleeper.validate()?,
            Self::RecordWakeTest { hardware, .. } => {
                crate::wake::hardware(hardware)
                    .map(drop)
                    .ok_or_else(|| Error::Invalid("a hardware address is not valid".to_owned()))?;
            }
            Self::RegisterPush {
                platform,
                token,
                environment,
                ..
            } => push_token(*platform, token, *environment)?,
            Self::CancelReset { reset_id: id, .. }
            | Self::AnswerSharing {
                approval_id: id, ..
            } => {
                parse_id(id).map(drop)?;
            }
            Self::FinishLogin { url, .. } => text(url, "url", 8192)?,
            Self::NotesSend { frame, .. } if frame.len() > notes::MOST_FRAME_BYTES => {
                return Err(Error::Invalid(
                    "The message for the notes is too long.".to_owned(),
                ));
            }
            Self::CheckDevice { code, .. }
            | Self::ApproveDevice { code, .. }
            | Self::LinkDevice {
                code: Some(code), ..
            } => text(code, "code", DEVICE_CODE_BYTES)?,
            Self::Befriend { username, .. } if parse_invite(username).is_some() => {}
            Self::Befriend { username, .. }
            | Self::AcceptFriend { username, .. }
            | Self::RejectFriend { username, .. }
            | Self::CancelFriend { username, .. }
            | Self::RemoveFriend { username, .. }
            | Self::BlockFriend { username, .. }
            | Self::UnblockFriend { username, .. }
            | Self::ReportFriend { username, .. }
            | Self::TrustFriend { username, .. }
            | Self::VerifyFriend { username, .. } => {
                let username = username.trim();
                if !(3..=64).contains(&username.len())
                    || !username
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
                {
                    return Err(Error::Refused(text!(
                        "A user name has 3 to 64 letters, digits, hyphens or underscores."
                    )));
                }
                if let Self::VerifyFriend { invite, .. } = self
                    && parse_invite(invite).is_none()
                {
                    return Err(Error::Invalid(
                        "invite must be the invite text of a friend".to_owned(),
                    ));
                }
                if let Self::ReportFriend { note, .. } = self
                    && !note.is_empty()
                {
                    writing(note, "note", REPORT_NOTE_BYTES)?;
                }
            }
            Self::CreateSession {
                working_dir,
                project_id,
                resume,
                branch,
                worktrees,
                command,
                agent,
                prompt,
                like,
                size,
                ..
            } => {
                for id in project_id.iter().chain(like) {
                    parse_id(id)?;
                }
                if let Some(size) = size {
                    size.geometry()?;
                }
                if let Some(command) = command {
                    text(command, "command", 1024)?;
                    text(command.trim(), "command", 1024)?;
                }
                if let Some(agent) = agent {
                    agent_start(agent)?;
                }
                if let Some(prompt) = prompt {
                    if command.is_none() && agent.is_none() {
                        return Err(Error::Invalid(
                            "A prompt needs an agent or a command.".to_owned(),
                        ));
                    }
                    writing(prompt, "prompt", 4096)?;
                }
                if let Some(directory) = working_dir {
                    directory_input(directory)?;
                }
                if let Some(directory) = worktrees {
                    directory_input(directory)?;
                }
                if let Some(branch) = branch {
                    crate::worktree::branch_name(branch)?;
                    if working_dir.is_none() {
                        return Err(Error::Invalid(
                            "A new branch needs the folder of its repository.".to_owned(),
                        ));
                    }
                }
                if let Some(resume) = resume {
                    parse_id(&resume.native_conversation_id)?;
                    if working_dir.is_none() {
                        return Err(Error::Invalid("resume requires workingDir".to_owned()));
                    }
                }
            }
            Self::ShareSession {
                user_ids,
                expected_user_ids,
                ..
            } => {
                validate_participants(user_ids)?;
                if let Some(expected) = expected_user_ids {
                    validate_participants(expected)?;
                }
            }
            Self::Resize { identity, .. } => identity.validate()?,
            Self::Focus {
                client_id,
                subscription_generation,
                ..
            }
            | Self::Blur {
                client_id,
                subscription_generation,
                ..
            } => {
                parse_id(client_id)?;
                if *subscription_generation == 0 {
                    return Err(Error::Invalid(
                        "subscriptionGeneration must be nonzero".to_owned(),
                    ));
                }
            }
            _ => {}
        }
        Ok(())
    }
}

impl ResizeIdentity {
    fn validate(&self) -> Result<()> {
        parse_id(&self.request_id)?;
        parse_id(&self.expected_runtime_incarnation_id)?;
        parse_id(&self.subscription_id)?;
        if self.subscription_generation == 0 || self.surface_generation == 0 {
            return Err(Error::Invalid(
                "terminal generations must be nonzero".to_owned(),
            ));
        }
        self.geometry().map(|_| ())
    }

    pub(crate) fn geometry(
        &self,
    ) -> Result<(
        crate::terminal::TerminalSize,
        crate::terminal::TerminalPixelGeometry,
    )> {
        let size = crate::terminal::TerminalSize::new(self.rows, self.cols)
            .map_err(|error| Error::Invalid(error.to_string()))?;
        let geometry = crate::terminal::TerminalPixelGeometry::new(
            self.width_pixels,
            self.height_pixels,
            self.cell_width_pixels,
            self.cell_height_pixels,
        )
        .and_then(|geometry| geometry.validate_for_size(size))
        .map_err(|error| Error::Invalid(error.to_string()))?;
        Ok((size, geometry))
    }
}

impl StartSize {
    pub(crate) fn geometry(
        self,
    ) -> Result<(crate::terminal::TerminalSize, crate::terminal::CellPixels)> {
        let size = crate::terminal::TerminalSize::new(self.rows, self.cols)
            .map_err(|error| Error::Invalid(error.to_string()))?;
        let cell = crate::terminal::CellPixels {
            width: self.cell_width_pixels,
            height: self.cell_height_pixels,
        };
        Ok((size, cell))
    }
}

fn bound(value: Option<usize>, maximum: usize, label: &str) -> Result<()> {
    if value.is_some_and(|value| value == 0 || value > maximum) {
        return Err(Error::Invalid(format!(
            "{label} must be between 1 and {maximum}"
        )));
    }
    Ok(())
}

fn text(value: &str, label: &str, maximum: usize) -> Result<()> {
    if value.is_empty() || value.len() > maximum || value.chars().any(char::is_control) {
        return Err(Error::Invalid(format!(
            "{label} must contain 1 to {maximum} bytes without control characters"
        )));
    }
    Ok(())
}

fn writing(value: &str, label: &str, maximum: usize) -> Result<()> {
    if value.trim().is_empty()
        || value.len() > maximum
        || value
            .chars()
            .any(|character| character.is_control() && !matches!(character, '\n' | '\r' | '\t'))
    {
        return Err(Error::Invalid(format!(
            "{label} must contain 1 to {maximum} bytes of text"
        )));
    }
    Ok(())
}

fn push_token(
    platform: PushPlatform,
    token: &str,
    environment: Option<PushEnvironment>,
) -> Result<()> {
    let refusal = match (platform, environment) {
        (PushPlatform::Apns, None) => {
            "An APNs token needs the environment development or production."
        }
        (PushPlatform::Apns, Some(_))
            if !(64..=200).contains(&token.len())
                || !token.bytes().all(|byte| byte.is_ascii_hexdigit()) =>
        {
            "An APNs token has 64 to 200 hexadecimal digits."
        }
        (PushPlatform::Fcm, Some(_)) => "An FCM token has no environment.",
        (PushPlatform::Fcm, None)
            if !(1..=4096).contains(&token.len())
                || !token.bytes().all(|byte| matches!(byte, b' '..=b'~')) =>
        {
            "An FCM token has 1 to 4096 printable ASCII characters."
        }
        _ => return Ok(()),
    };
    Err(Error::Invalid(refusal.to_owned()))
}

fn agent_start(start: &AgentStart) -> Result<()> {
    if let Some(account) = &start.account {
        text(account, "account", 128)?;
    }
    for value in [&start.model, &start.effort, &start.context]
        .into_iter()
        .flatten()
    {
        if !value.is_empty() {
            text(value, "choice", 128)?;
        }
    }
    Ok(())
}

fn directory_input(value: &str) -> Result<()> {
    absolute_input(value, "working directory")
}

fn absolute_input(value: &str, label: &str) -> Result<()> {
    text(value, label, 4096)?;
    let bytes = value.as_bytes();
    let absolute = value.starts_with('/')
        || value.starts_with(r"\\")
        || (bytes.len() > 2
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && matches!(bytes[2], b'\\' | b'/'));
    if !absolute || value.split(['/', '\\']).any(|part| part == "..") {
        return Err(Error::Invalid(format!(
            "{label} must be absolute without parent traversal"
        )));
    }
    Ok(())
}

pub fn answer_time(operation: &str) -> std::time::Duration {
    match operation {
        "auth.login.start" => crate::network::SIGN_IN_LIFE + std::time::Duration::from_mins(1),
        "auth.deleteAccount" => crate::network::DELETION_LIFE + std::time::Duration::from_mins(1),
        "project.act" => std::time::Duration::from_mins(1),
        "canvas.browser" | "canvas.document" => std::time::Duration::from_mins(3),
        // A file for the canvas of another computer's session gets its answer once it arrived.
        "canvas.attach" => {
            message_wait(crate::terminal::MOST_FILE_BYTES) + std::time::Duration::from_mins(1)
        }
        // More than the base64 of the most pictures and files of a message.
        "chat.send" => {
            message_wait(2 * crate::terminal::MOST_MESSAGE_BYTES)
                + std::time::Duration::from_mins(1)
        }
        "chat.picture" => message_wait(crate::terminal::MOST_FILE_BYTES),
        _ => std::time::Duration::from_secs(30),
    }
}

/// How long a message of `bytes` waits for its chat to say whether it took the message: as long as
/// its pictures take to reach another computer from a phone with a weak signal, and a little more.
pub fn message_wait(bytes: usize) -> std::time::Duration {
    const SLOWEST_UPLOAD: u64 = 64 * 1024;
    std::time::Duration::from_secs(20)
        + std::time::Duration::from_millis(bytes as u64 * 1000 / SLOWEST_UPLOAD)
}

/// The frames of a document get no answer: its pipe closes when it fails. The notebook replies to
/// a view in frames of its own.
pub fn answers(operation: &str) -> bool {
    !matches!(operation, "document.send" | "document.close" | "notes.send")
}

pub fn is_final(kind: &str) -> bool {
    matches!(kind.rsplit_once('.'), Some((_, "result" | "error")))
}

pub fn answer(event: &Value, request: &str) -> Option<std::result::Result<Value, String>> {
    if event.get("requestId").and_then(Value::as_str) != Some(request) {
        return None;
    }
    match event
        .get("type")
        .and_then(Value::as_str)?
        .rsplit_once('.')?
        .1
    {
        "result" => Some(Ok(event.clone())),
        "error" => Some(Err(event
            .get("message")
            .and_then(|message| serde_json::from_value::<Text>(message.clone()).ok())
            .map_or_else(
                || text!("That did not work.").to_string(),
                |text| text.to_string(),
            ))),
        _ => None,
    }
}

pub fn parse_id(value: &str) -> Result<Uuid> {
    let id = Uuid::parse_str(value).map_err(|_| Error::Invalid("expected a UUID".to_owned()))?;
    if id.is_nil() || id.hyphenated().to_string() != value {
        return Err(Error::Invalid(
            "expected a canonical lowercase nonzero UUID".to_owned(),
        ));
    }
    Ok(id)
}

pub fn short_id(id: &str) -> &str {
    id.get(id.len().saturating_sub(6)..).unwrap_or(id)
}

pub fn refers_to(reference: &str, id: &str, name: &str) -> bool {
    !reference.is_empty()
        && (id == reference
            || (reference.len() >= 4 && id.ends_with(reference))
            || name.to_lowercase() == reference.to_lowercase())
}

pub fn referred<'a>(
    reference: &str,
    entries: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Vec<&'a str> {
    let matching = entries
        .into_iter()
        .filter(|(id, name)| refers_to(reference, id, name))
        .collect::<Vec<_>>();
    let exact = matching
        .iter()
        .filter(|(id, name)| *id == reference || *name == reference)
        .map(|(id, _)| *id)
        .collect::<Vec<_>>();
    if exact.len() == 1 {
        exact
    } else {
        matching.into_iter().map(|(id, _)| id).collect()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_exact_name_wins_over_the_same_name_in_another_case() {
        let entries = [
            ("first-0001", "api"),
            ("second-0002", "API"),
            ("third-0003", "web"),
        ];
        assert_eq!(referred("api", entries), ["first-0001"]);
        assert_eq!(referred("API", entries), ["second-0002"]);
        assert_eq!(referred("Api", entries), ["first-0001", "second-0002"]);
        assert_eq!(referred("WEB", entries), ["third-0003"]);
        assert_eq!(referred("0002", entries), ["second-0002"]);
        let twins = [("first-0001", "api"), ("second-0002", "api")];
        assert_eq!(referred("api", twins), ["first-0001", "second-0002"]);
    }

    const ID: &str = "11111111-1111-4111-8111-111111111111";
    #[cfg(unix)]
    const DIRECTORY: &str = "/tmp/project";
    #[cfg(windows)]
    const DIRECTORY: &str = r"C:\project";

    pub(crate) fn envelope(mut value: Value) -> Value {
        value["accountUserId"] = Value::Null;
        value["accountEpoch"] = json!(0);
        value
    }

    pub(crate) fn commands() -> Vec<Value> {
        let mut values = [
            "auth.login.start",
            "auth.login.cancel",
            "auth.logout",
            "auth.deleteAccount",
            "auth.deleteAccount.cancel",
            "auth.refresh",
            "devices.refresh",
            "connection.retry",
            "devices.reset",
            "devices.recovery.create",
            "devices.link.startSelf",
            "devices.link.cancelSelf",
            "devices.link.offer",
            "devices.link.offer.cancel",
            "friends.refresh",
            "friends.invite",
            "session.list",
            "session.restore",
            "session.details",
            "project.list",
            "push.unregister",
        ]
        .into_iter()
        .map(|kind| json!({"type":kind,"requestId":ID}))
        .collect::<Vec<_>>();
        values.extend([
            json!({"type":"auth.login.start","requestId":ID,"browser":"system"}),
            json!({"type":"auth.login.start","requestId":ID,"browser":"app"}),
            json!({"type":"auth.login.finish","requestId":ID,"url":"com.kodosi:/auth?code=c&state=s"}),
            json!({"type":"devices.revoke","requestId":ID,"deviceId":"native-device-name"}),
            json!({"type":"devices.reset.cancel","requestId":ID,"resetId":ID}),
            json!({"type":"devices.link.check","requestId":ID,"code":"ABCD-EFGH-JKMN"}),
            json!({"type":"devices.link.approve","requestId":ID,"code":"ABCD-EFGH-JKMN"}),
            json!({"type":"devices.link.startSelf","requestId":ID,"code":format!("kodosi://device/join/{ID}#{}", "A".repeat(43))}),
            json!({"type":"devices.recovery.use","requestId":ID,"key":"ABCD-EFGH-JKMN-PQRS-TVWX-YZ01-2345-6789"}),
            json!({"type":"push.register","requestId":ID,"platform":"apns","token":"0f".repeat(32),"environment":"production"}),
            json!({"type":"push.register","requestId":ID,"platform":"fcm","token":"fcm:token-1"}),
            json!({"type":"friends.befriend","username":"example","requestId":ID}),
            json!({"type":"friends.block","username":"example","requestId":ID}),
            json!({"type":"friends.unblock","username":"example","requestId":ID}),
            json!({"type":"friends.report","username":"example","note":"Sent spam\nto all of us","requestId":ID}),
            json!({"type":"session.create","requestId":ID,"name":"Terminal"}),
            json!({"type":"session.create","requestId":ID,"name":"Resume","workingDir":DIRECTORY,"resume":{"provider":"claude","nativeConversationId":ID}}),
            json!({"type":"session.rename","requestId":ID,"sessionId":ID,"expectedRuntimeIncarnationId":ID,"name":"Renamed"}),
            json!({"type":"session.openRemote","requestId":ID,"sessionId":ID}),
            json!({"type":"session.disconnect","requestId":ID,"sessionId":ID}),
            json!({"type":"session.visible","requestId":ID,"sessionIds":[ID],"watching":true,"onScreen":true}),
            json!({"type":"app.presence","requestId":ID,"state":"here"}),
            json!({"type":"app.lifecycle","requestId":ID,"state":"background"}),
            json!({"type":"app.network","requestId":ID}),
            json!({"type":"app.resync","requestId":ID}),
            json!({"type":"app.look","requestId":ID,"look":"light"}),
            json!({"type":"screen.status","requestId":ID}),
            json!({"type":"screen.allow","requestId":ID,"allowed":true}),
            json!({"type":"session.share","requestId":ID,"sessionId":ID,"expectedRuntimeIncarnationId":ID,"userIds":[ID]}),
            json!({"type":"session.share","requestId":ID,"sessionId":ID,"expectedRuntimeIncarnationId":ID,"userIds":[ID],"expectedUserIds":[]}),
            json!({"type":"session.attachProject","requestId":ID,"sessionId":ID,"expectedRuntimeIncarnationId":ID,"projectId":null}),
            json!({"type":"sharing.answer","requestId":ID,"approvalId":ID,"allow":true}),
            json!({"type":"session.hide","requestId":ID,"sessionId":ID,"expectedRuntimeIncarnationId":ID}),
            json!({"type":"session.face","requestId":ID,"sessionId":ID,"face":"chat"}),
            json!({"type":"session.arrange","requestId":ID,"sessionIds":[ID]}),
            json!({"type":"session.unread","requestId":ID,"sessionId":ID,"unread":true}),
            json!({"type":"project.create","requestId":ID,"name":"Release"}),
            json!({"type":"project.unread","requestId":ID,"projectId":ID,"unread":false}),
            json!({"type":"project.rename","requestId":ID,"projectId":ID,"name":"Renamed"}),
            json!({"type":"provider.discoverConversations","requestId":ID,"provider":"claude","workingDirectory":DIRECTORY}),
            json!({"type":"provider.readConversation","requestId":ID,"provider":"copilot","workingDirectory":DIRECTORY,"nativeConversationId":ID,"beforeByte":123,"limit":2,"maxBytes":4096}),
            json!({"type":"provider.inspect","requestId":ID,"provider":"claude"}),
            json!({"type":"folders.list","requestId":ID,"path":DIRECTORY}),
            json!({"type":"power.sleep","requestId":ID}),
            json!({"type":"power.keepAwake","requestId":ID,"keepAwake":"always"}),
            json!({"type":"power.wake","requestId":ID,"deviceId":ID}),
            json!({"type":"power.test","requestId":ID,"deviceId":ID}),
            json!({"type":"power.describe","requestId":ID}),
            json!({"type":"power.signal","requestId":ID,"sleeper":{"system":"linux","links":[{"hardware":"02:00:5e:10:20:30","medium":"cable","address":"192.168.1.20","prefix":24,"router":"02:00:5e:00:00:01","wakes":"on"}],"public":"203.0.113.7","fastStartup":false}}),
            json!({"type":"power.tested","requestId":ID,"hardware":"02:00:5e:10:20:30","woke":true}),
            resize(),
            json!({"type":"project.show","requestId":ID,"projectId":ID}),
            json!({"type":"dosi.send","requestId":ID,"text":"What needs me?\nAnd why?","context":{"terminal":ID,"project":null}}),
            json!({"type":"dosi.stop","requestId":ID}),
            json!({"type":"dosi.unqueue","requestId":ID,"queuedId":ID}),
            json!({"type":"dosi.answer","requestId":ID,"itemId":ID,"choices":["work"]}),
            json!({"type":"dosi.ask","requestId":ID,"token":ID,"question":"Overwrite the notes?","options":["Yes","No"],"keys":["y","n"],"multiple":false,"terminal":"Release notes"}),
            json!({"type":"dosi.new","requestId":ID}),
            json!({"type":"dosi.setup","requestId":ID,"change":{"type":"pick","agent":"claude","account":"default","model":"opus","effort":"high"}}),
            json!({"type":"dosi.setup","requestId":ID,"change":{"type":"tab","agent":"codex"}}),
            json!({"type":"dosi.instructions.read","requestId":ID}),
            json!({"type":"dosi.instructions.write","requestId":ID,"text":"# Dosi\n\nBe brief."}),
            json!({"type":"dosi.history","requestId":ID,"before":ID}),
            json!({"type":"session.focus","requestId":ID,"sessionId":ID,"expectedRuntimeIncarnationId":ID,"clientId":ID,"subscriptionGeneration":1}),
            json!({"type":"session.blur","requestId":ID,"sessionId":ID,"expectedRuntimeIncarnationId":ID,"clientId":ID,"subscriptionGeneration":1}),
            json!({"type":"chat.send","requestId":ID,"pipe":ID,"messageId":ID,"text":"What is on it?","pictures":[DIRECTORY]}),
        ]);
        values.extend(
            [
                "friends.request.accept",
                "friends.request.reject",
                "friends.request.cancel",
                "friends.remove",
                "friends.identity.trust",
            ]
            .into_iter()
            .map(|kind| json!({"type":kind,"requestId":ID,"username":"example"})),
        );
        let invite = format!("kodosi:example:{}", "ab".repeat(32));
        values.extend([
            json!({"type":"friends.befriend","username":invite,"requestId":ID}),
            json!({"type":"friends.verify","requestId":ID,"username":"example","invite":invite}),
        ]);
        values.extend(["session.close","session.interrupt","session.leave"].into_iter().map(|kind| json!({"type":kind,"requestId":ID,"sessionId":ID,"expectedRuntimeIncarnationId":ID})));
        values.extend(
            ["project.delete", "project.open", "project.leave"]
                .into_iter()
                .map(|kind| json!({"type":kind,"requestId":ID,"projectId":ID})),
        );
        values.extend(
            ["project.invite", "project.removeMember"]
                .into_iter()
                .map(|kind| json!({"type":kind,"requestId":ID,"projectId":ID,"userId":ID})),
        );
        values.extend(
            ["project.invitation.accept", "project.invitation.reject"]
                .into_iter()
                .map(|kind| json!({"type":kind,"requestId":ID,"invitationId":ID})),
        );
        values
    }

    fn resize() -> Value {
        json!({"type":"session.resize","sessionId":ID,"requestId":ID,"expectedRuntimeIncarnationId":ID,"subscriptionId":ID,"subscriptionGeneration":1,"surfaceGeneration":1,"cols":80,"rows":24,"widthPixels":800,"heightPixels":480,"cellWidthPixels":10,"cellHeightPixels":20})
    }
}
