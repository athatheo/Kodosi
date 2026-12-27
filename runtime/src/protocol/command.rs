//! Everything that an app or a command can ask of the engine.

use super::{
    AppLifecycle, DraftPlace, KeepAwake, MeetingAction, MeetingReport, MeetingTarget, Presence,
    PushEnvironment, PushPlatform, SignInBrowser, StartSize, WakeDetails, area,
};
use crate::agents::{Agent, AgentChoiceChange, AgentStart, AgentsLook};
use crate::dosi::{DosiContext, MAX_ANSWER_BYTES, MAX_OPTION_BYTES, MAX_QUESTION_BYTES};
use crate::identity::friends::parse_invite;
use crate::provider::{ConversationIdentity, Provider};
use crate::{
    canvas::BrowserCopyScope,
    chat::ChatDraft,
    check,
    ids::parse_id,
    speech::{ListenSide, ListenWord},
};
use crate::{files::is_picture_name, terminal::TERMINAL_INPUT_MAX_BYTES};
use serde::{Deserialize, Deserializer, Serialize};

const DEVICE_CODE_BYTES: usize = 256;
/// A place in the list or in a conversation is a word of the provider.
const PLACE_BYTES: usize = 1024;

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

#[derive(
    Debug,
    Clone,
    Serialize,
    Deserialize,
    PartialEq,
    Eq,
    specta::Type,
    kodosi_protocol_derive::Command,
    kodosi_protocol_derive::Checked,
)]
#[serde(tag = "type", rename_all_fields = "camelCase", deny_unknown_fields)]
pub enum Command {
    #[serde(rename = "auth.login.start")]
    Login {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        browser: Option<SignInBrowser>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        language: Option<String>,
        request_id: String,
    },
    #[serde(rename = "auth.login.finish")]
    FinishLogin {
        #[check(text(8192))]
        url: String,
        request_id: String,
    },
    #[serde(rename = "auth.login.cancel")]
    CancelLogin { request_id: String },
    #[serde(rename = "auth.logout")]
    Logout { request_id: String },
    #[serde(rename = "auth.deleteAccount")]
    DeleteAccount { request_id: String },
    #[serde(rename = "auth.deleteAccount.cancel")]
    CancelDeleteAccount { request_id: String },
    #[serde(rename = "devices.refresh")]
    RefreshDevices { request_id: String },
    #[serde(rename = "connection.retry")]
    RetryConnection { request_id: String },
    #[serde(rename = "devices.revoke")]
    RevokeDevice {
        #[check(text(1024))]
        device_id: String,
        request_id: String,
    },
    #[serde(rename = "devices.link.check")]
    CheckDevice {
        #[check(text(DEVICE_CODE_BYTES))]
        code: String,
        request_id: String,
    },
    #[serde(rename = "devices.link.approve")]
    ApproveDevice {
        #[check(text(DEVICE_CODE_BYTES))]
        code: String,
        request_id: String,
    },
    #[serde(rename = "devices.link.startSelf")]
    LinkDevice {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[check(text(DEVICE_CODE_BYTES))]
        code: Option<String>,
        request_id: String,
    },
    #[serde(rename = "devices.link.cancelSelf")]
    CancelDeviceLink { request_id: String },
    #[serde(rename = "devices.link.offer")]
    OfferDevice { request_id: String },
    #[serde(rename = "devices.link.offer.cancel")]
    CancelDeviceOffer { request_id: String },
    #[serde(rename = "devices.reset")]
    ResetDevices { request_id: String },
    #[serde(rename = "devices.reset.cancel")]
    CancelReset {
        #[check(id)]
        reset_id: String,
        request_id: String,
    },
    #[serde(rename = "devices.recovery.create")]
    CreateRecoveryKey { request_id: String },
    #[serde(rename = "devices.recovery.use")]
    UseRecoveryKey { key: String, request_id: String },
    #[serde(rename = "push.register")]
    RegisterPush {
        request_id: String,
        platform: PushPlatform,
        token: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        environment: Option<PushEnvironment>,
    },
    #[serde(rename = "push.unregister")]
    UnregisterPush { request_id: String },
    #[serde(rename = "friends.refresh")]
    RefreshFriends { request_id: String },
    #[serde(rename = "friends.befriend")]
    Befriend {
        username: String,
        request_id: String,
    },
    #[serde(rename = "friends.request.accept")]
    AcceptFriend {
        #[check(user)]
        username: String,
        request_id: String,
    },
    #[serde(rename = "friends.request.reject")]
    RejectFriend {
        #[check(user)]
        username: String,
        request_id: String,
    },
    #[serde(rename = "friends.request.cancel")]
    CancelFriend {
        #[check(user)]
        username: String,
        request_id: String,
    },
    #[serde(rename = "friends.remove")]
    RemoveFriend {
        #[check(user)]
        username: String,
        request_id: String,
    },
    #[serde(rename = "friends.block")]
    BlockFriend {
        #[check(user)]
        username: String,
        request_id: String,
    },
    #[serde(rename = "friends.unblock")]
    UnblockFriend {
        #[check(user)]
        username: String,
        request_id: String,
    },
    #[serde(rename = "friends.report")]
    ReportFriend {
        #[check(user)]
        username: String,
        #[serde(default)]
        note: String,
        request_id: String,
    },
    #[serde(rename = "friends.identity.trust")]
    TrustFriend {
        #[check(user)]
        username: String,
        request_id: String,
    },
    #[serde(rename = "friends.verify")]
    VerifyFriend {
        #[check(user)]
        username: String,
        #[check(that(|invite| parse_invite(invite).is_some(), "invite must be the invite text of a friend"))]
        invite: String,
        request_id: String,
    },
    #[serde(rename = "friends.invite")]
    FriendInvite { request_id: String },
    #[serde(rename = "session.list")]
    ListSessions { request_id: String },
    #[serde(rename = "session.restore")]
    RestoreSessions { request_id: String },
    #[serde(rename = "session.details")]
    ListSessionDetails {
        request_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<u64>,
    },
    #[serde(rename = "session.suggestBranch")]
    SuggestBranch { request_id: String },
    #[serde(rename = "session.create")]
    CreateSession {
        request_id: String,
        #[serde(default)]
        name: String,
        #[serde(default)]
        #[check(directory)]
        working_dir: Option<String>,
        #[serde(default)]
        project_id: Option<String>,
        #[serde(default)]
        #[check]
        resume: Option<ConversationIdentity>,
        #[serde(default)]
        branch: Option<String>,
        #[serde(default)]
        #[check(directory)]
        worktrees: Option<String>,
        #[serde(default)]
        #[check(command_line)]
        command: Option<String>,
        #[serde(default)]
        #[check]
        agent: Option<AgentStart>,
        #[serde(default)]
        #[check(writing(4096))]
        prompt: Option<String>,
        #[serde(default)]
        #[check(id)]
        like: Option<String>,
        #[serde(default)]
        #[check]
        size: Option<StartSize>,
    },
    #[serde(rename = "session.rename")]
    RenameSession {
        request_id: String,
        session_id: String,
        expected_runtime_incarnation_id: String,
        #[check(name)]
        name: String,
    },
    #[serde(rename = "session.close")]
    CloseSession {
        request_id: String,
        session_id: String,
        expected_runtime_incarnation_id: String,
    },
    #[serde(rename = "session.interrupt")]
    InterruptSession {
        request_id: String,
        session_id: String,
        expected_runtime_incarnation_id: String,
    },
    #[serde(rename = "session.continue")]
    ContinueSession {
        request_id: String,
        session_id: String,
        expected_runtime_incarnation_id: String,
    },
    #[serde(rename = "session.changes")]
    ShowChanges {
        request_id: String,
        session_id: String,
        expected_runtime_incarnation_id: String,
    },
    #[serde(rename = "session.run")]
    RunInSession {
        request_id: String,
        session_id: String,
        expected_runtime_incarnation_id: String,
        #[serde(default)]
        #[check(command_line)]
        command: Option<String>,
        #[serde(default)]
        #[check]
        agent: Option<AgentStart>,
    },
    #[serde(rename = "session.input")]
    Input {
        request_id: String,
        session_id: String,
        expected_runtime_incarnation_id: String,
        #[check(that(|text| (1..=TERMINAL_INPUT_MAX_BYTES).contains(&text.len()), "Input must contain 1 byte to 1 MiB."))]
        text: String,
        #[serde(default)]
        enter: bool,
    },
    #[serde(rename = "session.paste")]
    Paste {
        request_id: String,
        session_id: String,
        expected_runtime_incarnation_id: String,
        #[serde(default)]
        text: String,
        #[serde(default)]
        #[check(files)]
        pictures: Vec<String>,
        #[serde(default)]
        #[check(files)]
        files: Vec<String>,
    },
    #[serde(rename = "session.message")]
    Message {
        request_id: String,
        session_id: String,
        expected_runtime_incarnation_id: String,
        text: String,
        #[serde(default)]
        #[check(id)]
        from_session_id: Option<String>,
        #[serde(default)]
        #[check(text(64))]
        agent: Option<String>,
    },
    #[serde(rename = "session.agent")]
    ChangeAgent {
        request_id: String,
        session_id: String,
        expected_runtime_incarnation_id: String,
        #[check(that(|change| !change.is_empty() && change.is_valid(), "Change the model, effort, context window, fast mode, permissions or output of the agent."))]
        change: crate::agents::AgentSettings,
    },
    #[serde(rename = "session.read")]
    Read {
        request_id: String,
        session_id: String,
        expected_runtime_incarnation_id: String,
        #[serde(default)]
        history: bool,
        #[serde(default)]
        conversation: bool,
    },
    #[serde(rename = "session.show")]
    Show {
        request_id: String,
        session_id: String,
    },
    /// What an app has on its screen.
    #[serde(rename = "app.shows")]
    Shows {
        request_id: String,
        #[check(at_most(256), id)]
        session_ids: Vec<String>,
        /// The conversation with Dosi.
        dosi: bool,
        /// The project whose conversation shows down to its end.
        #[serde(default)]
        project_id: Option<String>,
        watching: bool,
        on_screen: bool,
    },
    #[serde(rename = "app.presence")]
    Presence { request_id: String, state: Presence },
    #[serde(rename = "app.lifecycle")]
    Lifecycle {
        request_id: String,
        state: AppLifecycle,
    },
    #[serde(rename = "app.network")]
    NetworkChanged { request_id: String },
    #[serde(rename = "app.look")]
    Look {
        request_id: String,
        look: crate::terminal::TerminalLook,
    },
    #[serde(rename = "session.openRemote")]
    OpenRemote {
        request_id: String,
        session_id: String,
    },
    #[serde(rename = "session.disconnect")]
    DisconnectRemote {
        session_id: String,
        request_id: String,
    },
    #[serde(rename = "session.share")]
    ShareSession {
        request_id: String,
        session_id: String,
        expected_runtime_incarnation_id: String,
        #[check(people)]
        user_ids: Vec<String>,
        #[check(people)]
        expected_user_ids: Vec<String>,
    },
    #[serde(rename = "session.leave")]
    LeaveSession {
        request_id: String,
        session_id: String,
        expected_runtime_incarnation_id: String,
    },
    #[serde(rename = "session.hide")]
    HideSession {
        request_id: String,
        session_id: String,
        expected_runtime_incarnation_id: String,
    },
    #[serde(rename = "session.face")]
    PickFace {
        request_id: String,
        session_id: String,
        face: crate::agents::SessionFace,
    },
    /// Puts sessions of a folder in this order.
    #[serde(rename = "session.arrange")]
    ArrangeSessions {
        request_id: String,
        folder_id: String,
        #[check(at_most(128), id)]
        session_ids: Vec<String>,
    },
    /// Puts folders of one computer in this order.
    #[serde(rename = "session.arrangeFolders")]
    ArrangeFolders {
        request_id: String,
        #[check(at_most(128))]
        folder_ids: Vec<String>,
    },
    #[serde(rename = "session.unread")]
    MarkSession {
        request_id: String,
        session_id: String,
        unread: bool,
    },
    #[serde(rename = "session.attachProject")]
    AttachSession {
        request_id: String,
        session_id: String,
        expected_runtime_incarnation_id: String,
        project_id: Option<String>,
        #[check(id)]
        expected_project_id: Option<String>,
        #[check(people)]
        expected_user_ids: Vec<String>,
    },
    #[serde(rename = "sharing.answer")]
    AnswerSharing {
        request_id: String,
        #[check(id)]
        approval_id: String,
        allow: bool,
    },
    #[serde(rename = "project.act")]
    ActInProject {
        request_id: String,
        project_id: String,
        #[check]
        action: crate::projects::Action,
    },
    #[serde(rename = "canvas.show")]
    CanvasShow {
        request_id: String,
        session_id: String,
        #[serde(default)]
        #[check(path("file"))]
        paths: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        address: Option<String>,
        #[serde(default)]
        browser: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        screen: Option<crate::shared_screen::ScreenShown>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[check]
        code: Option<crate::canvas::CodeTarget>,
        #[check(directory)]
        folder: String,
    },
    #[serde(rename = "canvas.browser")]
    CanvasBrowse {
        request_id: String,
        session_id: String,
        #[check(directory)]
        folder: String,
        #[check(arguments("browser"))]
        arguments: Vec<String>,
    },
    #[serde(rename = "canvas.desktop")]
    CanvasDesktop {
        request_id: String,
        session_id: String,
        expected_runtime_incarnation_id: String,
        #[check]
        tool: crate::desktop::DesktopTool,
        #[serde(skip)]
        #[specta(skip)]
        caller: Option<kodosi_os::process::Identity>,
    },
    #[serde(rename = "canvas.request")]
    CanvasAsk {
        request_id: String,
        session_id: String,
        #[check]
        request: crate::canvas::CanvasRequest,
    },
    #[serde(rename = "canvas.attach")]
    CanvasAttach {
        request_id: String,
        session_id: String,
        #[check(files)]
        path: String,
        #[serde(default)]
        page: bool,
    },
    /// Gives pictures of a thing on the canvas that people drew on to who works there: the agent
    /// of this run of the session, or Dosi.
    #[serde(rename = "canvas.mark")]
    CanvasMark {
        request_id: String,
        session_id: String,
        expected_runtime_incarnation_id: String,
        #[check(text(crate::canvas::MOST_KEY))]
        key: String,
        #[check(files)]
        pictures: Vec<String>,
        /// The page in the pictures, if they show the browser. Another one can be open by now.
        #[serde(default)]
        #[check(text(crate::canvas::MOST_URL))]
        address: Option<String>,
        /// The strokes in the pictures, and the sheet that they leave once the agent has them.
        #[serde(default)]
        #[specta(type = Vec<u64>)]
        strokes: Vec<notes::StrokeId>,
        #[serde(default)]
        sheet: String,
        /// What the person asks. The drawing can say all by itself.
        #[serde(default)]
        text: String,
    },
    #[serde(rename = "canvas.document")]
    CanvasDocument {
        request_id: String,
        session_id: String,
        #[check(directory)]
        folder: String,
        #[check(arguments("document"))]
        arguments: Vec<String>,
    },
    #[serde(rename = "browser.status")]
    BrowserStatus { request_id: String },
    #[serde(rename = "browser.copy")]
    BrowserCopy {
        request_id: String,
        name: String,
        scope: BrowserCopyScope,
    },
    #[serde(rename = "browser.forget")]
    BrowserForget { request_id: String },
    #[serde(rename = "browser.clear")]
    BrowserClear { request_id: String },
    #[serde(rename = "browser.get")]
    BrowserGet { request_id: String },
    #[serde(rename = "browser.set")]
    BrowserSet {
        request_id: String,
        form_predictions: bool,
        cross_site_cookies: bool,
        adblock: bool,
        excluded_hosts: Vec<String>,
    },
    #[serde(rename = "screen.status")]
    ScreenStatus { request_id: String },
    #[serde(rename = "screen.allow")]
    ScreenAllow { request_id: String, allowed: bool },
    #[serde(rename = "pipe.open")]
    PipeOpen {
        request_id: String,
        session_id: String,
        #[check(id)]
        pipe: String,
        #[check(text(4096))]
        key: String,
    },
    #[serde(rename = "pipe.close")]
    PipeClose {
        request_id: String,
        #[check(id)]
        pipe: String,
    },
    #[serde(rename = "chat.send")]
    ChatSend {
        request_id: String,
        #[check(id)]
        pipe: String,
        #[check(id)]
        destination: String,
        /// Whose unsent words these are. They leave the draft when they arrived.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[check(conversation_key)]
        conversation: Option<String>,
        draft: ChatDraft,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[check(files)]
        pictures: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[check(files)]
        files: Vec<String>,
    },
    #[serde(rename = "chat.picture")]
    ChatPicture {
        request_id: String,
        #[check(id)]
        pipe: String,
        #[check(that(|name| is_picture_name(name), "Name a picture of the chat as the chat names it."))]
        name: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        small: bool,
    },
    #[serde(rename = "codeDraft.list")]
    ListCodeDrafts { request_id: String },
    #[serde(rename = "codeDraft.read")]
    ReadCodeDraft {
        request_id: String,
        session_id: String,
        #[check(id)]
        incarnation_id: String,
    },
    #[serde(rename = "codeDraft.recover")]
    RecoverCodeDraft {
        request_id: String,
        session_id: String,
        #[check(id)]
        incarnation_id: String,
        #[check(directory)]
        folder: String,
        #[check(id)]
        claim: Option<String>,
        discard: bool,
    },
    #[serde(rename = "codeDraft.save")]
    SaveCodeDraft {
        request_id: String,
        session_id: String,
        #[check(id)]
        incarnation_id: String,
        #[check]
        draft: Option<super::CodeDraft>,
    },
    #[serde(rename = "draft.read")]
    ReadDraft {
        request_id: String,
        #[check]
        place: DraftPlace,
    },
    #[serde(rename = "draft.save")]
    SaveDraft {
        request_id: String,
        #[check]
        place: DraftPlace,
        draft: ChatDraft,
    },
    #[serde(rename = "draft.append")]
    AppendDraft {
        request_id: String,
        #[check]
        place: DraftPlace,
        text: String,
    },
    #[serde(rename = "notes.send")]
    NotesSend {
        request_id: String,
        notebook: u64,
        #[check(that(|frame| frame.len() <= notes::MOST_FRAME_BYTES, "The message for the notes is too long."))]
        frame: String,
    },
    #[serde(rename = "project.show")]
    ShowProject {
        request_id: String,
        project_id: String,
    },
    #[serde(rename = "project.list")]
    ListProjects { request_id: String },
    #[serde(rename = "project.create")]
    CreateProject {
        request_id: String,
        #[check(name)]
        name: String,
    },
    #[serde(rename = "project.rename")]
    RenameProject {
        request_id: String,
        project_id: String,
        #[check(name)]
        name: String,
    },
    #[serde(rename = "project.delete")]
    DeleteProject {
        request_id: String,
        project_id: String,
    },
    #[serde(rename = "project.unread")]
    MarkProject {
        request_id: String,
        project_id: String,
        unread: bool,
    },
    #[serde(rename = "project.invite")]
    InviteProject {
        request_id: String,
        project_id: String,
        #[check(id)]
        user_id: String,
    },
    #[serde(rename = "project.invitation.accept")]
    AcceptProject {
        request_id: String,
        #[check(id)]
        invitation_id: String,
    },
    #[serde(rename = "project.invitation.reject")]
    RejectProject {
        request_id: String,
        #[check(id)]
        invitation_id: String,
    },
    #[serde(rename = "project.removeMember")]
    RemoveProjectMember {
        request_id: String,
        project_id: String,
        #[check(id)]
        user_id: String,
    },
    #[serde(rename = "project.leave")]
    LeaveProject {
        request_id: String,
        project_id: String,
    },
    #[serde(rename = "provider.discoverConversations")]
    DiscoverConversations {
        request_id: String,
        provider: Provider,
        #[check(directory)]
        working_directory: Option<String>,
        #[serde(default)]
        #[check(text(PLACE_BYTES))]
        cursor: Option<String>,
    },
    #[serde(rename = "provider.readConversation")]
    ReadConversation {
        request_id: String,
        provider: Provider,
        #[check(directory)]
        working_directory: String,
        #[check(id)]
        native_conversation_id: String,
        #[serde(default)]
        #[check(text(PLACE_BYTES))]
        before: Option<String>,
    },
    #[serde(rename = "provider.inspect")]
    InspectProvider {
        request_id: String,
        provider: Provider,
        #[serde(default)]
        #[check(directory)]
        working_directory: Option<String>,
    },
    #[serde(rename = "agents.read")]
    ReadAgents {
        request_id: String,
        /// The revision that the asker has. The answer waits a while for another one.
        #[serde(default)]
        after: Option<u64>,
        #[serde(default)]
        look: AgentsLook,
    },
    #[serde(rename = "agents.choose")]
    ChooseAgent {
        request_id: String,
        #[check]
        change: AgentChoiceChange,
    },
    #[serde(rename = "agents.install")]
    InstallAgent { request_id: String, agent: Agent },
    #[serde(rename = "agents.update")]
    UpdateAgent { request_id: String, agent: Agent },
    #[serde(rename = "agents.addAccount")]
    AddAgentAccount {
        request_id: String,
        agent: Agent,
        #[check(text(64))]
        name: String,
    },
    #[serde(rename = "folders.list")]
    ListFolders {
        request_id: String,
        #[serde(default)]
        #[check(directory)]
        path: Option<String>,
    },
    #[serde(rename = "power.sleep")]
    Sleep { request_id: String },
    #[serde(rename = "power.keepAwake")]
    KeepAwake {
        request_id: String,
        keep_awake: KeepAwake,
    },
    #[serde(rename = "power.wake")]
    Wake {
        request_id: String,
        #[check(text(1024))]
        device_id: String,
    },
    #[serde(rename = "power.test")]
    TestWake {
        request_id: String,
        #[check(text(1024))]
        device_id: String,
    },
    #[serde(rename = "power.describe")]
    DescribeWake { request_id: String },
    #[serde(rename = "power.signal")]
    SignalWake {
        request_id: String,
        #[check]
        sleeper: WakeDetails,
    },
    #[serde(rename = "power.tested")]
    RecordWakeTest {
        request_id: String,
        #[check(hardware)]
        hardware: String,
        woke: bool,
    },
    #[serde(rename = "repositories.list")]
    ListRepositories {
        request_id: String,
        #[serde(default)]
        project_id: Option<String>,
    },
    #[serde(rename = "dosi.send")]
    DosiSend {
        request_id: String,
        text: String,
        #[serde(default)]
        #[check]
        context: Option<DosiContext>,
        #[serde(default)]
        #[check(id)]
        device: Option<String>,
        /// These are the unsent words of Dosi's box. They leave the draft when Dosi has them.
        #[serde(default)]
        drafted: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[check(files)]
        pictures: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[check(files)]
        files: Vec<String>,
    },
    /// The person wants this computer to run Dosi for a phone.
    #[serde(rename = "dosi.pick")]
    DosiPick {
        request_id: String,
        #[check(id)]
        device: String,
    },
    #[serde(rename = "dosi.stop")]
    DosiStop { request_id: String },
    #[serde(rename = "dosi.unqueue")]
    DosiUnqueue {
        request_id: String,
        #[check(id)]
        queued_id: String,
    },
    #[serde(rename = "dosi.answer")]
    DosiAnswer {
        request_id: String,
        #[check(id)]
        item_id: String,
        #[check(text(MAX_ANSWER_BYTES))]
        choices: Vec<String>,
    },
    #[serde(rename = "dosi.ask")]
    DosiAsk {
        request_id: String,
        #[check(id)]
        token: String,
        #[check(text(MAX_QUESTION_BYTES))]
        question: String,
        #[check(text(MAX_OPTION_BYTES))]
        options: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        keys: Vec<String>,
        #[serde(default)]
        multiple: bool,
        #[serde(default)]
        #[check(id)]
        terminal: Option<String>,
    },
    #[serde(rename = "dosi.search")]
    DosiSearch {
        request_id: String,
        #[check(words(MAX_QUESTION_BYTES))]
        words: String,
    },
    #[serde(rename = "dosi.read")]
    DosiRead {
        request_id: String,
        #[check(id)]
        item_id: String,
    },
    #[serde(rename = "meeting.control")]
    MeetingControl {
        request_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[check]
        target: Option<MeetingTarget>,
        #[check]
        action: MeetingAction,
    },
    #[serde(rename = "meeting.reply")]
    MeetingReply {
        request_id: String,
        #[check(id)]
        ticket: String,
        #[check]
        report: MeetingReport,
    },
    #[serde(rename = "meeting.start")]
    MeetingStart {
        request_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[check]
        target: Option<MeetingTarget>,
        #[check(source)]
        source: String,
        #[check(that(|offset| (-720..=840).contains(offset), "Give a valid time zone offset."))]
        utc_offset_minutes: i16,
        notes: bool,
        room: bool,
    },
    #[serde(rename = "meeting.heard")]
    MeetingHeard {
        request_id: String,
        #[check(id)]
        call: String,
        side: ListenSide,
        words: Vec<ListenWord>,
        until: u32,
    },
    #[serde(rename = "meeting.stop")]
    MeetingStop {
        request_id: String,
        #[check(id)]
        call: String,
        #[serde(default)]
        incomplete: bool,
    },
    #[serde(rename = "dosi.new")]
    DosiNew { request_id: String },
    #[serde(rename = "dosi.use")]
    DosiUse { request_id: String, on: bool },
    #[serde(rename = "dosi.setup")]
    DosiConfigure {
        request_id: String,
        #[check]
        change: AgentChoiceChange,
    },
    #[serde(rename = "dosi.file.read")]
    DosiReadFile {
        request_id: String,
        file: crate::dosi::DosiFile,
    },
    #[serde(rename = "dosi.file.write")]
    DosiWriteFile {
        request_id: String,
        file: crate::dosi::DosiFile,
        expected_revision: String,
        #[serde(default)]
        text: Option<String>,
    },
    #[serde(rename = "dosi.history")]
    DosiHistory {
        request_id: String,
        #[check(id)]
        before: String,
    },
    #[serde(rename = "dosi.live")]
    DosiLive {
        request_id: String,
        #[serde(default)]
        after: Option<u64>,
    },
    #[serde(rename = "dosi.warm")]
    DosiWarm {
        request_id: String,
        conversation: String,
    },
    #[serde(rename = "speech.save")]
    SpeechSave {
        request_id: String,
        revision: u64,
        enabled: bool,
        region: crate::speech::Region,
        #[check(text(80))]
        voice: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[check]
        key: Option<crate::speech::ProjectKey>,
        #[serde(default)]
        remove: bool,
    },
    #[serde(rename = "speech.open")]
    SpeechOpen {
        request_id: String,
        revision: u64,
        #[check(id)]
        stream: String,
        #[check]
        source: crate::speech::Source,
    },
    #[serde(rename = "speech.feed")]
    SpeechFeed {
        request_id: String,
        #[check(id)]
        stream: String,
        #[check]
        feed: crate::speech::Feed,
    },
    #[serde(rename = "talk.start")]
    TalkStart {
        request_id: String,
        #[serde(default)]
        device: Option<String>,
        models: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        speech: Option<u64>,
        #[serde(default)]
        languages: Vec<String>,
    },
    #[serde(rename = "talk.stop")]
    TalkStop {
        request_id: String,
        #[serde(default)]
        cue: bool,
    },
    /// The size that a view of the terminal wants. `view` is the number that the app gave it.
    #[serde(rename = "session.resize")]
    Resize {
        request_id: String,
        session_id: String,
        expected_runtime_incarnation_id: String,
        view: u64,
        cols: u16,
        rows: u16,
        cell_width_pixels: u32,
        cell_height_pixels: u32,
    },
    #[serde(rename = "session.focus")]
    Focus {
        request_id: String,
        session_id: String,
        expected_runtime_incarnation_id: String,
        view: u64,
        #[serde(default)]
        returning: bool,
    },
    #[serde(rename = "session.blur")]
    Blur {
        request_id: String,
        session_id: String,
        expected_runtime_incarnation_id: String,
        view: u64,
    },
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
        check::text(device.as_str(), "computer", 1024).map_err(serde::de::Error::custom)?;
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

impl CommandEnvelope {
    /// Why a command that reads well was not taken: the words of the check that it did not pass.
    pub fn refusal(command: &serde_json::Value) -> Option<crate::text::Text> {
        let mut fields = command.as_object()?.clone();
        fields.retain(|name, _| {
            !matches!(name.as_str(), "accountUserId" | "accountEpoch" | "computer")
        });
        let command = Command::deserialize(serde_json::Value::Object(fields)).ok()?;
        Some(command.validate().err()?.text())
    }
}

impl Command {
    /// Why neither the `kodosi` command nor another device may send this, if so.
    pub(crate) fn only_from_the_app(&self) -> Option<&'static str> {
        Some(match self {
            Self::ListCodeDrafts { .. }
            | Self::ReadCodeDraft { .. }
            | Self::RecoverCodeDraft { .. }
            | Self::SaveCodeDraft { .. }
            | Self::ReadDraft { .. }
            | Self::SaveDraft { .. }
            | Self::AppendDraft { .. } => "Only the app can access unsent words.",
            Self::SpeechSave { .. }
            | Self::SpeechOpen { .. }
            | Self::SpeechFeed { .. }
            | Self::TalkStart {
                speech: Some(_), ..
            } => "Only the app can use speech settings.",
            Self::CanvasAsk {
                request: crate::canvas::CanvasRequest::Desktop { .. },
                ..
            } => "Use the Kodosi app to control a window.",
            Self::PipeOpen { key, .. } if key == crate::pipe::WINDOW_PIPE => {
                "Use the Kodosi app to control a window."
            }
            Self::MeetingStart { .. }
            | Self::MeetingHeard { .. }
            | Self::MeetingStop { .. }
            | Self::MeetingReply { .. } => "Only the recording app can write a meeting transcript.",
            _ => return None,
        })
    }

    /// What a client says about itself. It counts whichever account the client knows.
    pub(crate) const fn is_about_the_client(&self) -> bool {
        matches!(
            self,
            Self::Shows { .. }
                | Self::Presence { .. }
                | Self::Lifecycle { .. }
                | Self::NetworkChanged { .. }
                | Self::Look { .. }
                | Self::NotesSend { .. }
        )
    }

    pub fn is_dosi(&self) -> bool {
        area(self.operation()) == "dosi"
    }

    pub fn is_talk(&self) -> bool {
        area(self.operation()) == "talk"
    }

    pub const fn runs_on_other_computers(&self) -> bool {
        matches!(
            self,
            Self::ReadAgents { .. }
                | Self::ChooseAgent { .. }
                | Self::InstallAgent { .. }
                | Self::UpdateAgent { .. }
                | Self::AddAgentAccount { .. }
                | Self::ListFolders { .. }
                | Self::ListSessionDetails { .. }
                | Self::DosiLive { .. }
                | Self::DosiWarm { .. }
                | Self::CreateSession { resume: None, .. }
                | Self::ShareSession { .. }
                | Self::Sleep { .. }
                | Self::KeepAwake { .. }
                | Self::DescribeWake { .. }
                | Self::SignalWake { .. }
                | Self::RecordWakeTest { .. }
        )
    }
}
