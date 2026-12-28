//! A phone or a tablet runs no sessions itself. The functions that the rest of the runtime asks of
//! `computer.rs` are here with what such a device answers.

#![expect(
    clippy::unnecessary_wraps,
    reason = "the same functions do something on a computer"
)]

use std::{collections::BTreeSet, path::PathBuf};

use tokio::sync::watch;
use uuid::Uuid;

use super::{
    Client, Origin, Runtime, RuntimeHandle, commands::run_on_host, person::dosi::Keep,
    sessions::target::Target,
};
use crate::{
    Command, Config, Error, EventBody, Result,
    dosi::{Account, Chat, Output},
    network::{BackendClient, RemoteSession},
    projects::Snapshot,
    protocol::{ComputerPower, KeepAwake, Reply, SessionEntry},
    speech::{ListenSide, ListenWord},
    terminal::Board,
};

mod talk;

pub use talk::{Input as TalkInput, Line as TalkLine};

pub(super) type Dosi = Chat;

/// The talk with Dosi, the one thing that only a phone has.
pub(super) struct Here {
    talk: talk::Talks,
}

impl Here {
    #[cfg(test)]
    pub(super) fn unopened(config: Config) -> (Self, Dosi) {
        let talk = talk::Talks::new(std::sync::Arc::default());
        (Self { talk }, Chat::load(&config.data_root))
    }

    pub(super) async fn hear(&mut self, _dosi: &mut Dosi) -> crate::talk::Message {
        self.talk.message().await
    }

    pub(super) fn due(&self) -> Option<tokio::time::Instant> {
        self.talk.due()
    }

    pub(super) fn talks(&self) -> bool {
        self.talk.is_open()
    }
}

pub(super) struct Door;

impl Door {
    pub(super) async fn close(&mut self) {}
}

pub(super) async fn open(
    config: Config,
    _network: &BackendClient,
    handle: &RuntimeHandle,
    _clients: watch::Sender<usize>,
) -> Result<(Here, Dosi, Door)> {
    let dosi = Chat::load(&config.data_root);
    let talk = talk::Talks::new(std::sync::Arc::clone(&handle.talk));
    Ok((Here { talk }, dosi, Door))
}

pub(super) fn own_name() -> Option<String> {
    None
}

/// What the rest of the runtime asks of a computer, and what a phone answers.
impl Here {
    pub(super) fn closing(&mut self, _id: Uuid) {}
    pub(super) fn note_sign_in(&mut self, _command: &Command, _origin: Origin) {}
    pub(super) fn meeting_incomplete(&mut self, _call: &str) {}

    pub(super) fn hosts(&self, _id: &Uuid) -> bool {
        false
    }

    pub(super) fn serves(&self, _id: &Uuid) -> bool {
        false
    }

    pub(super) fn run(&self, _id: Uuid) -> Option<Uuid> {
        None
    }

    pub(super) fn names(&self) -> impl Iterator<Item = &str> {
        std::iter::empty()
    }

    pub(super) fn taken_by(&self, _user: &str) -> usize {
        0
    }

    pub(super) fn picture_folders(&self, _id: Uuid) -> Vec<PathBuf> {
        Vec::new()
    }

    pub(super) fn started_by(&self, _request: &str) -> bool {
        false
    }

    pub(super) fn is_meeting_app(&self, _app: Uuid, _call: &str) -> bool {
        false
    }

    pub(super) fn target(&self, _id: Uuid) -> Option<Target> {
        None
    }

    pub(super) fn keeps_awake(&self) -> Option<KeepAwake> {
        None
    }
}

/// What the talk does with what happens.
impl Runtime {
    pub(super) fn projects_listed(&mut self, _present: &BTreeSet<String>) {}

    pub(super) fn catch_up_here(&mut self) {
        self.tend_talk();
    }

    pub(super) fn heard_here(&mut self, heard: crate::talk::Message) {
        self.talk_message(heard);
    }

    pub(super) fn waits_here(&mut self, session: &str, wait: crate::terminal::Waiting) {
        self.talk_news(session, wait);
    }

    pub(super) fn cloud_talk_ends(&mut self) {
        if self.here.talk.uses_soniox() {
            self.talk_end(None);
        }
    }

    pub(super) fn account_comes_here(&mut self) {
        self.talk_end(None);
    }

    pub(super) fn dosi_told_here(&mut self, out: &Output) {
        self.talk_hears(&out.items);
        self.tend_talk();
    }

    pub(super) fn events_here(&self) -> impl Iterator<Item = EventBody> {
        self.here.talk.snapshot().into_iter()
    }
}

/// Operations available only on a computer.
impl Runtime {
    pub(super) fn tend_here(&mut self) {}
    pub(super) fn freshen_dosi(&mut self) {}
    pub(super) fn dosi_goes_on(&mut self) {}
    pub(super) async fn close_here(&mut self, _for_update: bool) {}
    pub(super) fn publish_locals(&mut self) {}
    pub(super) fn postpone_restart(&mut self) {}
    pub(super) fn account_leaves_here(&mut self, _next: Option<&String>) {}
    pub(super) fn before_listing(&mut self) {}
    pub(super) fn is_back(&self) -> bool {
        true
    }
    pub(super) fn goes_on_from(&self, _id: Uuid) -> bool {
        false
    }
    pub(super) fn listed_here(&mut self, _entries: &[SessionEntry]) {}
    pub(super) fn server_listed(&mut self, _remotes: &[RemoteSession]) {}
    pub(super) fn changed_here(&mut self, _id: Uuid, _command: &Command) {}
    pub(super) fn hear_terminal(&mut self, _id: Uuid) {}
    pub(super) fn note_mentions(&mut self, _content: &Snapshot) {}
    pub(super) fn desktop_computers(&self) {}
    pub(super) fn meeting_app_left(&mut self) {}
    pub(super) fn save_dosi_files(&mut self, _user: Uuid, _generation: u64) {}
}

/// What a computer has, and a phone does not.
impl Runtime {
    pub(super) fn local_entry(&self, _id: Uuid) -> Option<SessionEntry> {
        None
    }

    pub(super) fn local_entries(&self) -> impl Iterator<Item = SessionEntry> {
        std::iter::empty()
    }

    pub(super) fn board_here(&self, _id: Uuid) -> Option<std::sync::Arc<dyn Board>> {
        None
    }

    pub(super) fn own_dosi_canvas(&self) -> Option<SessionEntry> {
        None
    }

    pub(super) fn own_computer(&self, _device: Option<&str>) -> Option<ComputerPower> {
        None
    }

    pub(super) fn may_start(&self, _command: &Command) -> Result<()> {
        Ok(())
    }

    pub(super) fn require_publication(&mut self, _id: Uuid) -> Result<()> {
        Ok(())
    }

    pub(super) fn hear_meeting(
        &mut self,
        _app: Uuid,
        _call: &str,
        _side: ListenSide,
        _words: Vec<ListenWord>,
        _until: u32,
    ) -> Result<()> {
        Err(Error::Stale)
    }

    pub(super) fn meeting_command(&mut self, _command: &Command, _client: &Client) -> Result<()> {
        Err(Error::Invalid("Meetings require the Mac app.".to_owned()))
    }

    pub(super) fn dosi_chat(&self) -> &Chat {
        &self.dosi
    }

    pub(super) fn dosi_chat_mut(&mut self) -> &mut Chat {
        &mut self.dosi
    }

    pub(super) fn dosi_files_here(&self) -> Result<Option<(Uuid, Keep)>> {
        Ok(None)
    }

    pub(super) fn dosi_here(&mut self, command: &Command) -> Result<Option<Reply>> {
        Err(match command {
            Command::DosiAsk { .. }
            | Command::DosiSearch { .. }
            | Command::DosiRead { .. }
            | Command::DosiLive { .. }
            | Command::DosiWarm { .. }
            | Command::DosiConfigure { .. }
            | Command::DosiReadFile { .. }
            | Command::DosiWriteFile { .. } => {
                Error::Text(text!("Dosi runs on the computer that hosts your sessions."))
            }
            _ => Error::Invalid("expected a Dosi command".to_owned()),
        })
    }

    pub(super) fn share_dosi(&mut self, account: Option<(Uuid, String)>) {
        let account = account.map(|(user, device)| Account {
            user,
            device,
            computer: String::new(),
        });
        if self.dosi.differs(account.as_ref()) {
            self.dosi.switch_account(account);
        }
    }
}

impl Runtime {
    /// What a phone answers to the commands that only a computer carries out.
    pub(super) fn on_host(&mut self, command: &Command) -> Option<Result<()>> {
        Some(Err(match command {
            Command::RestoreSessions { .. } | Command::Look { .. } => {
                self.result(command);
                return Some(Ok(()));
            }
            Command::RunInSession { .. } => match self.command_session(command) {
                Ok(_) => Error::Text(run_on_host()),
                Err(error) => error,
            },
            Command::CreateSession { .. }
            | Command::ReadAgents { .. }
            | Command::ChooseAgent { .. }
            | Command::InstallAgent { .. }
            | Command::UpdateAgent { .. }
            | Command::AddAgentAccount { .. }
            | Command::ListFolders { .. }
            | Command::ProjectFolder { .. } => {
                Error::Refused(text!("This device cannot start sessions."))
            }
            Command::Message { .. } => {
                Error::Refused(text!("This device sends no messages to agents."))
            }
            Command::BrowserStatus { .. }
            | Command::BrowserCopy { .. }
            | Command::BrowserForget { .. }
            | Command::BrowserClear { .. }
            | Command::BrowserGet { .. }
            | Command::BrowserSet { .. } => Error::Refused(text!(
                "The browsers of a computer are in the app on that computer."
            )),
            Command::ScreenStatus { .. } | Command::ScreenAllow { .. } => {
                Error::Refused(text!("Only the app on a computer shares its screen."))
            }
            Command::CanvasShow { .. }
            | Command::CanvasDesktop { .. }
            | Command::CanvasBrowse { .. }
            | Command::CanvasDocument { .. } => {
                Error::Invalid("Agents show files on the canvas of their own session.".to_owned())
            }
            Command::DiscoverConversations { .. }
            | Command::ReadConversation { .. }
            | Command::InspectProvider { .. } => Error::Refused(text!(
                "Open agent conversations on the computer that runs the agent."
            )),
            Command::ListRepositories { .. } => {
                Error::Refused(text!("Link repositories from a computer."))
            }
            Command::Sleep { .. }
            | Command::KeepAwake { .. }
            | Command::DescribeWake { .. }
            | Command::SignalWake { .. }
            | Command::RecordWakeTest { .. } => {
                Error::Invalid("A power command goes to a computer.".to_owned())
            }
            _ => return None,
        }))
    }
}
