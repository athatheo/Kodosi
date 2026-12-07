#[cfg(feature = "host")]
use bytes::Bytes;
use serde_json::{Value, json};
use tokio::time::{Duration, Instant};
#[cfg(feature = "host")]
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{Completion, MAX_JOBS, Runtime};
#[cfg(feature = "host")]
use crate::dosi::SharedInstructions;
use crate::{
    Command, Error, EventBody, Result,
    dosi::{DosiComputer, DosiContext, DosiLive, DosiRecord, Failure, Message, Output},
    network,
};

const FIRST_RETRY: Duration = Duration::from_secs(1);
const LAST_RETRY: Duration = Duration::from_secs(30);
static SENDING_FILES: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

enum FileTarget {
    #[cfg(feature = "host")]
    Here(std::path::PathBuf),
    There(crate::terminal::RemoteTerminal),
}

impl FileTarget {
    async fn keep(&self, file: crate::terminal::SentFile) -> Result<crate::dosi::DosiAttachment> {
        match self {
            #[cfg(feature = "host")]
            Self::Here(folder) => crate::dosi::attachments::keep(folder.clone(), file).await,
            Self::There(remote) => {
                let attachment = crate::dosi::DosiAttachment {
                    name: file.name.clone(),
                    sha256: file.sha256(),
                };
                let confirmed = remote.attach(file, network::FileUse::Dosi).await?;
                if confirmed != attachment.sha256 {
                    return Err(Error::Stale);
                }
                Ok(attachment)
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Watch {
    turn: Option<String>,
    asking: bool,
    version: Option<u64>,
    next: Option<Instant>,
    failures: u32,
}

fn failure(error: &network::Error) -> Failure {
    Failure {
        retry: !error.never_taken(),
        message: error.to_string(),
    }
}

impl Runtime {
    fn dosi_file_target(&self, device: Option<&str>) -> Result<(Uuid, FileTarget)> {
        #[cfg(feature = "host")]
        if device.is_none()
            || device
                == self
                    .network
                    .identity()
                    .as_ref()
                    .map(|identity| identity.device_id.as_str())
        {
            if !self.dosi.is_on() {
                return Err(Error::Refused(text!(
                    "Dosi is off on this computer. Turn it on in Settings."
                )));
            }
            let canvas = self.dosi_canvas.as_ref().ok_or(Error::NotFound)?;
            return Ok((canvas.id, FileTarget::Here(self.dosi.input_folder())));
        }
        let unreachable = || {
            Error::Text(text!(
                "Connect to Dosi's computer to send attachments. Your draft was not sent."
            ))
        };
        let device = device.ok_or_else(unreachable)?;
        let (id, _) = self
            .remotes
            .iter()
            .find(|(_, entry)| {
                entry.dosi
                    && entry.is_owner
                    && self.scope.user.is_some()
                    && entry.owner_user_id == self.scope.user
                    && entry.host_device_id.as_deref() == Some(device)
            })
            .ok_or_else(unreachable)?;
        self.reachable(*id).map_err(|_| unreachable())?;
        let remote = self
            .connections
            .get(id)
            .filter(|remote| !remote.is_closed())
            .ok_or_else(unreachable)?;
        Ok((*id, FileTarget::There(remote.clone())))
    }

    fn prepare_dosi_files(&mut self, command: &Command) -> Result<()> {
        let Command::DosiSend {
            pictures,
            files,
            device,
            ..
        } = command
        else {
            return Err(Error::NotFound);
        };
        let (canvas, target) = self.dosi_file_target(device.as_deref())?;
        self.job_capacity()?;
        let permit = SENDING_FILES.try_acquire().map_err(|_| Error::Busy)?;
        let (pictures, files, command) = (pictures.clone(), files.clone(), command.clone());
        let conversation = self.dosi.conversation_id().map(str::to_owned);
        self.spawn(async move {
            let _permit = permit;
            let result = async {
                let attached = tokio::task::spawn_blocking(move || {
                    crate::terminal::Attached::read(&pictures, &files)
                })
                .await
                .map_err(|error| Error::Other(format!("The message was not read: {error}")))??;
                let mut refs = Vec::new();
                for file in attached
                    .pictures
                    .into_iter()
                    .map(crate::terminal::Picture::into_file)
                    .chain(attached.files)
                {
                    refs.push(target.keep(file).await?);
                }
                Ok(refs)
            }
            .await;
            Completion::DosiAttachments {
                command,
                canvas,
                conversation,
                result,
            }
        });
        Ok(())
    }

    pub(super) fn dosi_files_ready(
        &mut self,
        command: &Command,
        canvas: Uuid,
        conversation: Option<&str>,
        result: Result<Vec<crate::dosi::DosiAttachment>>,
    ) {
        let Command::DosiSend {
            text,
            context,
            device,
            ..
        } = command
        else {
            return;
        };
        let mut out = Output::default();
        let sent = result.and_then(|attachments| {
            if self.dosi.conversation_id() != conversation
                || self.dosi_file_target(device.as_deref())?.0 != canvas
            {
                return Err(Error::Stale);
            }
            let context = context
                .as_ref()
                .and_then(|context| self.dosi_context(context));
            let computer = device.as_deref().map(|device| self.dosi_computer(device));
            self.dosi
                .send(text, attachments, context, computer, false, &mut out)
        });
        match sent {
            Ok(()) => self.dosi_answer(command, out, None),
            Err(error) => self.error(command, &error),
        }
    }

    pub(super) fn dosi_command(&mut self, command: &Command) -> Result<()> {
        let mut out = Output::default();
        let extra = match command {
            Command::DosiSend {
                pictures, files, ..
            } if !pictures.is_empty() || !files.is_empty() => {
                return self.prepare_dosi_files(command);
            }
            Command::DosiSend {
                text,
                context,
                device,
                ..
            } => {
                let context = context
                    .as_ref()
                    .and_then(|context| self.dosi_context(context));
                let computer = device.as_deref().map(|device| self.dosi_computer(device));
                self.dosi
                    .send(text, Vec::new(), context, computer, false, &mut out)?;
                None
            }
            Command::DosiStop { .. } => {
                self.dosi.stop(&mut out);
                None
            }
            Command::DosiUnqueue { queued_id, .. } => {
                self.dosi.unqueue(queued_id, &mut out)?;
                None
            }
            Command::DosiAnswer {
                item_id, choices, ..
            } => {
                self.dosi.answer(item_id, choices.clone(), &mut out)?;
                None
            }
            #[cfg(feature = "host")]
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
                    &mut out,
                )?;
                None
            }
            #[cfg(feature = "host")]
            Command::DosiRemember {
                token, text, limit, ..
            } => {
                let line = self
                    .dosi
                    .remember(token.as_deref(), text, *limit, &mut out)?;
                Some(json!({"line":line}))
            }
            #[cfg(feature = "host")]
            Command::DosiForget { token, line, .. } => {
                let line = self.dosi.forget(token.as_deref(), line, &mut out)?;
                Some(json!({"line":line}))
            }
            #[cfg(feature = "host")]
            Command::DosiSearch { words, .. } => Some(json!({"found":self.dosi.search(words)})),
            #[cfg(feature = "host")]
            Command::DosiRead { item_id, .. } => Some(json!({"found":self.dosi.read(item_id)?})),
            #[cfg(feature = "host")]
            Command::DosiListenHeard {
                call,
                side,
                words,
                until,
                ..
            } => {
                self.dosi
                    .hear_call(call, *side, words.clone(), *until, &mut out)?;
                None
            }
            #[cfg(feature = "host")]
            Command::DosiListenStop { call, .. } => {
                self.dosi.end_call(call, &mut out);
                None
            }
            Command::DosiNew { .. } => {
                self.dosi.renew(&mut out);
                None
            }
            #[cfg(feature = "host")]
            Command::DosiUse { on, .. } => {
                self.dosi.turn(*on, &mut out);
                self.keep_dosi_canvas();
                None
            }
            #[cfg(feature = "host")]
            Command::DosiConfigure { change, .. } => {
                self.dosi.configure(change, &mut out)?;
                None
            }
            #[cfg(feature = "host")]
            Command::DosiReadInstructions { .. } => {
                Some(json!({"instructions":self.dosi.read_instructions(&mut out)}))
            }
            #[cfg(feature = "host")]
            Command::DosiWriteInstructions { text, .. } => {
                let instructions = self.dosi.write_instructions(text.as_deref(), &mut out)?;
                Some(json!({"instructions":instructions}))
            }
            #[cfg(feature = "host")]
            Command::DosiReadUser { .. } => Some(json!({"user":self.dosi.read_user(&mut out)})),
            #[cfg(feature = "host")]
            Command::DosiWriteUser { text, .. } => {
                let user = self.dosi.write_user(text.as_deref(), &mut out)?;
                Some(json!({"user":user}))
            }
            Command::DosiHistory { before, .. } => Some(json!({"page":self.dosi.page(before)})),
            #[cfg(feature = "host")]
            Command::DosiLive { after, .. } => {
                let (version, live) = self.dosi.live_since(*after);
                let mut fields = json!({"liveVersion":version});
                if let Some(live) = live {
                    fields["live"] = json!(live);
                }
                Some(fields)
            }
            #[cfg(feature = "host")]
            Command::DosiWarm { conversation, .. } => {
                self.dosi.warm(conversation, &mut out);
                None
            }
            #[cfg(not(feature = "host"))]
            Command::DosiAsk { .. }
            | Command::DosiRemember { .. }
            | Command::DosiForget { .. }
            | Command::DosiSearch { .. }
            | Command::DosiRead { .. }
            | Command::DosiListenStart { .. }
            | Command::DosiListenHeard { .. }
            | Command::DosiListenStop { .. }
            | Command::DosiLive { .. }
            | Command::DosiWarm { .. }
            | Command::DosiUse { .. }
            | Command::DosiConfigure { .. }
            | Command::DosiReadInstructions { .. }
            | Command::DosiWriteInstructions { .. }
            | Command::DosiReadUser { .. }
            | Command::DosiWriteUser { .. } => {
                return Err(Error::Text(super::commands::no_dosi()));
            }
            _ => return Err(Error::Invalid("expected a Dosi command".to_owned())),
        };
        self.dosi_answer(command, out, extra);
        Ok(())
    }

    fn dosi_answer(&mut self, command: &Command, out: Output, extra: Option<Value>) {
        self.dosi_output(out);
        let mut answer = super::answer(command, Ok(()));
        if let Some(Value::Object(fields)) = extra {
            for (key, value) in fields {
                answer[key] = value;
            }
        }
        self.emit(answer);
    }

    /// The call ends at the latest when the app's connection `app` closes.
    #[cfg(feature = "host")]
    pub(super) fn dosi_listen(&mut self, command: &Command, app: CancellationToken) -> Result<()> {
        let Command::DosiListenStart {
            source,
            utc_offset_minutes,
            notes,
            room,
            ..
        } = command
        else {
            return Err(Error::Invalid("expected the start of a call".to_owned()));
        };
        let mut out = Output::default();
        let (listen, transcript) =
            self.dosi
                .listen(source, *utc_offset_minutes, *notes, *room, app, &mut out)?;
        self.keep_dosi_canvas();
        self.show_on_dosis_canvas(&transcript);
        self.dosi_answer(command, out, Some(json!({"listen":listen})));
        Ok(())
    }

    #[cfg(feature = "host")]
    pub(super) fn end_call_without_its_app(&mut self) {
        let mut out = Output::default();
        self.dosi.end_call_without_its_app(&mut out);
        self.dosi_output(out);
    }

    #[cfg(feature = "host")]
    pub(super) fn learn_agents(&mut self, command: &Command, value: &Value) {
        if !matches!(command, Command::InspectAgents { .. }) {
            return;
        }
        if let Ok(catalog) = serde_json::from_value(value.clone()) {
            let mut out = Output::default();
            self.dosi.learn(&catalog, &mut out);
            self.dosi_output(out);
        }
    }

    pub(super) fn dosi_account(&mut self) {
        let account = self.approved_account();
        let mut out = Output::default();
        #[cfg(feature = "host")]
        self.dosi.share(account, network::host_label, &mut out);
        #[cfg(not(feature = "host"))]
        self.dosi.share(account, &mut out);
        self.dosi_output(out);
    }

    pub(super) fn dosi_computer(&self, device: &str) -> DosiComputer {
        let name = self
            .cached_events
            .get("devices.list")
            .and_then(|list| list.get("devices"))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .find(|entry| entry.get("deviceId").and_then(Value::as_str) == Some(device))
            .and_then(|entry| entry.get("label").and_then(Value::as_str))
            .unwrap_or_default();
        DosiComputer {
            device: device.to_owned(),
            name: name.to_owned(),
        }
    }

    pub(super) fn dosi_retry_now(&mut self) {
        let mut out = Output::default();
        self.dosi.retry_now(&mut out);
        self.dosi_output(out);
    }

    pub(super) fn dosi_nudge(&mut self, event: &Value) {
        let mut out = Output::default();
        self.dosi
            .nudge(event.get("sequence").and_then(Value::as_u64), &mut out);
        self.dosi_output(out);
    }

    pub(super) fn dosi_output(&mut self, out: Output) {
        #[cfg(feature = "talk")]
        let items = out.items;
        for event in out.events {
            self.emit(event);
        }
        if out.snapshot {
            self.emit(self.dosi.snapshot());
        }
        #[cfg(feature = "host")]
        {
            let version = self.dosi.live_version();
            self.dosi_live
                .send_if_modified(|told| std::mem::replace(told, version) != version);
            self.power.dosi_works(self.dosi.works());
        }
        #[cfg(feature = "host")]
        for typing in out.typing {
            self.type_for_dosi(&typing.session, typing.text);
        }
        if let Some(record) = out.write {
            self.dosi_write(record);
        }
        if let Some(after) = out.sync {
            self.dosi_sync(after);
        }
        #[cfg(feature = "host")]
        if let Some(instructions) = out.save {
            self.dosi_save(instructions);
        }
        #[cfg(feature = "host")]
        if let Some(user) = out.save_user {
            self.dosi_save_user(user);
        }
        #[cfg(feature = "host")]
        if out.keep {
            self.dosi_keep();
        }
        #[cfg(feature = "host")]
        if let Some(file) = out.gone {
            self.take_off_dosis_canvas(file);
        }
        #[cfg(feature = "talk")]
        self.talk_hears(&items);
    }

    pub(super) fn watch_dosi(&mut self) {
        let Some((device, turn)) = self.dosi.watched().filter(|_| self.shows_dosi()) else {
            return;
        };
        if self.dosi_watch.turn.as_deref() != Some(turn.as_str()) {
            self.dosi_watch = Watch {
                turn: Some(turn.clone()),
                asking: self.dosi_watch.asking,
                ..Watch::default()
            };
        }
        let watch = &mut self.dosi_watch;
        if watch.asking
            || watch.next.is_some_and(|next| next > Instant::now())
            || self.jobs.len() >= MAX_JOBS
        {
            return;
        }
        let Ok(request) = serde_json::to_value(Command::DosiLive {
            request_id: Uuid::now_v7().to_string(),
            after: watch.version,
        }) else {
            return;
        };
        watch.asking = true;
        let network = self.network.clone();
        self.spawn(async move {
            let result = network
                .ask_computer(&device, request)
                .await
                .map_err(Error::from);
            Completion::DosiLive { turn, result }
        });
    }

    pub(super) fn dosi_watched(&mut self, turn: &str, result: Result<Value>) {
        self.dosi_watch.asking = false;
        if self.dosi_watch.turn.as_deref() == Some(turn) {
            let mut out = Output::default();
            let told = result.and_then(live_of).and_then(|(version, live)| {
                live.is_none_or(|live| self.dosi.live(live, &mut out))
                    .then_some(version)
                    .ok_or_else(|| Error::Invalid("the words continue no shown text".to_owned()))
            });
            let watch = &mut self.dosi_watch;
            watch.version = told.as_ref().ok().copied();
            match told {
                Ok(_) => {
                    watch.failures = 0;
                    watch.next = None;
                }
                Err(error) => {
                    watch.failures = watch.failures.saturating_add(1);
                    watch.next = Some(Instant::now() + retry_after(watch.failures));
                    tracing::debug!(%error, "another computer did not tell what its Dosi writes");
                }
            }
            self.dosi_output(out);
        }
        self.watch_dosi();
    }

    fn shows_dosi(&self) -> bool {
        #[cfg(feature = "talk")]
        if self.talk.is_open() {
            return true;
        }
        self.on_screen()
    }

    pub(super) fn dosi_due(&self) -> Option<Instant> {
        self.dosi_watch
            .next
            .filter(|_| !self.dosi_watch.asking && self.dosi.watched().is_some())
    }

    fn dosi_write(&self, record: DosiRecord) {
        let (network, messages, generation) = (
            self.network.clone(),
            self.dosi.sender(),
            self.dosi.generation(),
        );
        tokio::spawn(async move {
            let result = network
                .dosi_write(&record)
                .await
                .map_err(|error| failure(&error));
            drop(messages.send(Message::Written { generation, result }).await);
        });
    }

    fn dosi_sync(&self, after: u64) {
        let (network, messages, generation) = (
            self.network.clone(),
            self.dosi.sender(),
            self.dosi.generation(),
        );
        tokio::spawn(async move {
            let result = network
                .dosi_read(after)
                .await
                .map_err(|error| failure(&error));
            drop(messages.send(Message::Synced { generation, result }).await);
        });
    }

    #[cfg(feature = "host")]
    fn dosi_keep(&self) {
        let (network, messages, generation) = (
            self.network.clone(),
            self.dosi.sender(),
            self.dosi.generation(),
        );
        let (lines, changes) = self.dosi.unshared_memory();
        tokio::spawn(async move {
            let result = network
                .dosi_keep(lines, &changes)
                .await
                .map_err(|error| failure(&error));
            let kept = Message::Kept {
                generation,
                sent: changes.len(),
                result,
            };
            drop(messages.send(kept).await);
        });
    }

    #[cfg(feature = "host")]
    fn dosi_save(&self, instructions: SharedInstructions) {
        let (network, messages, generation) = (
            self.network.clone(),
            self.dosi.sender(),
            self.dosi.generation(),
        );
        tokio::spawn(async move {
            let result = network
                .dosi_save(instructions.clone())
                .await
                .map_err(|error| failure(&error));
            let saved = Message::Saved {
                generation,
                instructions,
                result,
            };
            drop(messages.send(saved).await);
        });
    }

    #[cfg(feature = "host")]
    fn dosi_save_user(&self, user: crate::dosi::SharedUser) {
        let (network, messages, generation) = (
            self.network.clone(),
            self.dosi.sender(),
            self.dosi.generation(),
        );
        tokio::spawn(async move {
            let result = network
                .dosi_save_user(user.clone())
                .await
                .map_err(|error| failure(&error));
            let saved = Message::SavedUser {
                generation,
                user,
                result,
            };
            drop(messages.send(saved).await);
        });
    }

    #[cfg(feature = "host")]
    fn type_for_dosi(&mut self, reference: &str, text: String) {
        let input = self.job_capacity().and_then(|()| {
            let id = self.find_terminal(reference).ok_or(Error::NotFound)?;
            Ok(self.target(id)?.send_input(Bytes::from(text.into_bytes())))
        });
        match input {
            Ok(input) => self.spawn(async move {
                Completion::Input {
                    result: input.await,
                }
            }),
            Err(error) => tracing::warn!(%error, "an answer of Dosi did not reach its terminal"),
        }
    }

    #[cfg(feature = "host")]
    fn find_terminal(&self, reference: &str) -> Option<Uuid> {
        let entries = self.entries();
        let named = entries
            .iter()
            .map(|entry| (entry.id.as_str(), entry.name.as_str()));
        match crate::protocol::referred(reference, named)[..] {
            [id] => Uuid::parse_str(id).ok(),
            _ => None,
        }
    }

    fn dosi_context(&self, context: &DosiContext) -> Option<String> {
        let terminal = context.terminal.as_ref().and_then(|id| {
            self.entries()
                .into_iter()
                .find(|entry| &entry.id == id)
                .map(|entry| {
                    format!(
                        "the session \"{}\" ({})",
                        entry.name,
                        crate::protocol::short_id(&entry.id)
                    )
                })
        });
        let project = context
            .project
            .as_ref()
            .and_then(|id| self.project_name(id))
            .map(|name| format!("the project \"{name}\""));
        match (terminal, project) {
            (Some(terminal), Some(project)) => Some(format!(
                "(In Kodosi the person has {terminal} open, in {project}.)"
            )),
            (Some(open), None) | (None, Some(open)) => {
                Some(format!("(In Kodosi the person has {open} open.)"))
            }
            (None, None) => None,
        }
    }
}

fn retry_after(failures: u32) -> Duration {
    FIRST_RETRY
        .saturating_mul(1_u32 << failures.saturating_sub(1).min(5))
        .min(LAST_RETRY)
}

fn live_of(answer: Value) -> Result<(u64, Option<DosiLive>)> {
    match EventBody::new(answer) {
        Ok(EventBody::DosiResult {
            live_version: Some(version),
            live,
            ..
        }) => Ok((version, live)),
        Ok(EventBody::DosiError { message, .. }) => Err(Error::Text(message)),
        _ => Err(Error::Text(crate::protocol::other_version())),
    }
}
