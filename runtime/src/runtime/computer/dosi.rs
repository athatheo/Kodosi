//! What the runtime does for Dosi on the computer where Dosi runs.

use bytes::Bytes;
use uuid::Uuid;

use super::{Chat, Command, Error, Here, Result, Runtime};
use crate::{
    EventBody,
    agents::AgentChoiceChange,
    dosi, network,
    protocol::{Reply, SessionEntry},
    runtime::person::dosi::Keep,
};

impl Here {
    /// Counts up for the devices that follow what Dosi writes here.
    fn note_dosi(&self, version: u64) {
        self.dosi_live
            .send_if_modified(|told| told.replace(version) != Some(version));
    }
}

impl Runtime {
    pub(in crate::runtime) const fn dosi_chat(&self) -> &Chat {
        &self.dosi.chat
    }

    pub(in crate::runtime) const fn dosi_chat_mut(&mut self) -> &mut Chat {
        &mut self.dosi.chat
    }

    pub(in crate::runtime) fn freshen_dosi(&mut self) {
        self.dosi.check_fresh();
    }

    pub(in crate::runtime) fn dosi_goes_on(&mut self) {
        self.dosi.tick(tokio::time::Instant::now());
    }

    /// A command that only the computer where Dosi runs carries out. Gives what it brings back.
    pub(in crate::runtime) fn dosi_here(&mut self, command: &Command) -> Result<Option<Reply>> {
        Ok(Some(match command {
            Command::DosiAsk {
                token,
                question,
                options,
                keys,
                multiple,
                terminal,
                ..
            } => {
                self.dosi.ask(
                    token,
                    question.clone(),
                    options.clone(),
                    keys.clone(),
                    *multiple,
                    terminal.clone(),
                )?;
                return Ok(None);
            }
            Command::DosiSearch { words, .. } => Reply::DosiFound {
                found: self.dosi.search(words),
            },
            Command::DosiRead { item_id, .. } => Reply::DosiRead {
                found: self.dosi.read(item_id)?,
            },
            Command::DosiConfigure { change, .. } => {
                self.dosi.configure(match change.clone() {
                    // Another model can lack the effort that was chosen.
                    AgentChoiceChange::Pick(pick) => {
                        AgentChoiceChange::Pick(self.here.launcher.settled(pick))
                    }
                    change => change,
                })?;
                self.here.launcher.choices_changed();
                return Ok(None);
            }
            Command::DosiReadFile { file, .. } => Reply::DosiFile {
                file: self.dosi.read_file(*file),
            },
            Command::DosiWriteFile {
                file,
                text,
                expected_revision,
                ..
            } => {
                let text = text.as_deref();
                let file = self.dosi.write_file(*file, expected_revision, text)?;
                Reply::DosiFileSaved { file }
            }
            Command::DosiLive { after, .. } => {
                let (live_version, live) = self.dosi.live_since(*after);
                Reply::DosiLive { live_version, live }
            }
            Command::DosiWarm { conversation, .. } => {
                self.dosi.warm(conversation);
                return Ok(None);
            }
            _ => return Err(Error::Invalid("expected a Dosi command".to_owned())),
        }))
    }

    pub(in crate::runtime) fn own_dosi_canvas(&self) -> Option<SessionEntry> {
        if !self.here.dosi_canvas.is_open() {
            return None;
        }
        let device = self.network.identity().map(|identity| identity.device_id);
        let (owner, look) = (self.scope.user.clone(), self.here.look.now());
        self.here.dosi_canvas.entry(owner, device, look)
    }

    pub(in crate::runtime) fn dosi_files_here(&self) -> Result<Option<(Uuid, Keep)>> {
        if !self.dosi.is_on() {
            return Err(Error::Refused(dosi::off()));
        }
        let canvas = self.here.dosi_canvas.id().ok_or(Error::NotFound)?;
        let folder = self.dosi.input_folder();
        let keep: Keep =
            Box::new(move |file| Box::pin(crate::dosi::attachments::keep(folder.clone(), file)));
        Ok(Some((canvas, keep)))
    }

    pub(in crate::runtime) fn share_dosi(&mut self, account: Option<(Uuid, String)>) {
        self.dosi.share(account, network::host_label);
    }

    /// What follows here from something that Dosi said or did.
    pub(in crate::runtime) fn dosi_told_here(&mut self, out: &dosi::Output) {
        if out.snapshot {
            self.keep_dosi_canvas();
        }
        if out.snapshot || !out.items.is_empty() {
            if let Some(canvas) = self.here.dosi_canvas.canvas() {
                canvas
                    .desktop
                    .decide_with(&self.here.launcher, self.dosi.desktop_decisions());
            }
            self.here.note_dosi(self.dosi.live_version());
        }
        self.check_meeting_target();
        let working = self.dosi.works() || self.here.records();
        if working {
            self.postpone_restart();
        }
        self.here.power.dosi_works(working);
        for typing in std::mem::take(&mut self.dosi.typing) {
            self.type_for_dosi(&typing.session, typing.text);
        }
    }

    pub(in crate::runtime) fn save_dosi_files(&mut self, user: Uuid, generation: u64) {
        for write in self.dosi.next_saves() {
            let network = self.network.clone();
            let saving = async move { (network.dosi_save(user, &write).await, write.edit) };
            self.spawn(saving, move |runtime, (result, edit), _| {
                runtime.dosi.saved(generation, &edit, result);
            });
        }
    }

    fn type_for_dosi(&mut self, session: &str, text: String) {
        let input = self.job_capacity().and_then(|()| {
            // The CLI resolved the name before asking. A later name match can be a different session.
            let id = crate::ids::parse_id(session)?;
            Ok(self.target(id)?.send_input(Bytes::from(text.into_bytes())))
        });
        match input {
            Ok(input) => self.spawn_for_person(input, |runtime, result| {
                if let Err(error) = result {
                    runtime.dosi_input_failed(&error);
                }
            }),
            Err(error) => self.dosi_input_failed(&error),
        }
    }

    fn dosi_input_failed(&mut self, error: &Error) {
        tracing::warn!(%error, "an answer of Dosi did not reach its terminal");
        self.tell_apps(&EventBody::SessionNotice {
            message: text!("Dosi could not confirm delivery. Check before sending again."),
        });
    }
}
