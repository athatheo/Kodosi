//! Dosi on the device of a person: which computer runs it, and what the apps hear of it.

use futures_util::future::BoxFuture;
use tokio::time::{Duration, Instant};
use uuid::Uuid;

use crate::runtime::{MAX_JOBS, Runtime, asking::Question};
use crate::{
    Command, Error, EventBody, Result,
    dosi::{
        DosiAttachment, DosiBody, DosiComputer, DosiContext, DosiLive, DosiRow, DosiRowKind,
        DosiStatus, Output,
    },
    files::{Attached, Picture, SentFile},
    network::{self, SavedSignIn},
    protocol::{DraftPlace, Reply, SessionEntry, SessionKind},
};

const FIRST_RETRY: Duration = Duration::from_secs(1);
const LAST_RETRY: Duration = Duration::from_secs(30);
static SENDING_FILES: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

/// What a person writes to Dosi, and on which other computer Dosi is to answer it.
#[derive(Clone)]
pub(in crate::runtime) struct ForDosi {
    pub(in crate::runtime) text: String,
    pub(in crate::runtime) context: Option<DosiContext>,
    pub(in crate::runtime) device: Option<String>,
    /// The words come from the box, and are unsent no more once Dosi has them.
    pub(in crate::runtime) drafted: bool,
}

/// Files that are on the computer where Dosi runs, for words that go to the same canvas.
pub(in crate::runtime) struct Brought {
    canvas: Uuid,
    files: Vec<DosiAttachment>,
}

/// Brings a file to the computer where Dosi runs.
pub(in crate::runtime) type Keep =
    Box<dyn Fn(SentFile) -> BoxFuture<'static, Result<DosiAttachment>> + Send + Sync>;

fn keep_there(remote: crate::terminal::RemoteTerminal) -> Keep {
    Box::new(move |file| {
        let remote = remote.clone();
        Box::pin(async move {
            let attachment = DosiAttachment {
                name: file.name.clone(),
                sha256: file.sha256(),
            };
            let confirmed = remote.send_file(file, network::FileUse::Dosi).await?;
            (confirmed == attachment.sha256).ok_or(Error::Stale)?;
            Ok(attachment)
        })
    })
}

/// Brings the files of a message there, and gives what the message calls them.
async fn keep_all(keep: Keep, attached: Attached) -> Result<Vec<DosiAttachment>> {
    let mut kept = Vec::new();
    let pictures = attached.pictures.into_iter().map(Picture::into_file);
    for file in pictures.chain(attached.files) {
        kept.push(keep(file).await?);
    }
    Ok(kept)
}

#[derive(Default)]
pub(in crate::runtime) struct Watch {
    turn: Option<String>,
    version: Option<u64>,
    question: Question,
}

/// What the apps last heard of Dosi.
#[derive(Default)]
pub(in crate::runtime) struct Told {
    /// Whose chat it is, and with it whether Dosi is on when the person did not choose.
    known: bool,
    status: Option<DosiStatus>,
    canvases: Option<Vec<SessionEntry>>,
    rows: Vec<DosiRow>,
}

impl Told {
    /// Once the last line is on screen, more words in it change only the item.
    /// First words, final answers, tools and withdrawals still lay the conversation out.
    fn extending_last_row(&self, out: &Output) -> bool {
        let ([item], Some(last)) = (out.items.as_slice(), self.rows.last()) else {
            return false;
        };
        !out.snapshot
            && last.kind == DosiRowKind::Item
            && last.items.first() == Some(&item.id)
            && matches!(&item.body, DosiBody::Text { live: true, text, .. }
                | DosiBody::Reasoning { live: true, text, .. } if !text.is_empty())
    }

    pub(in crate::runtime) fn status(&self) -> Option<EventBody> {
        let dosi = self.status.clone()?;
        Some(EventBody::DosiStatus { dosi })
    }

    pub(in crate::runtime) fn rows(&self) -> EventBody {
        EventBody::DosiRows {
            from: 0,
            rows: self.rows.clone(),
        }
    }
}

impl Runtime {
    pub(in crate::runtime) fn dosi_canvases(&self) -> Vec<SessionEntry> {
        let there = self.remotes.all().filter(|remote| remote.listed.dosi);
        let mut canvases = there
            .map(|remote| self.remote_entry(remote))
            .chain(self.own_dosi_canvas())
            .map(|mut entry| {
                crate::runtime::sessions::entry::show(&mut entry, self.online);
                entry
            })
            .collect::<Vec<_>>();
        canvases.sort_by_cached_key(|entry| {
            (
                entry.kind == SessionKind::Remote,
                entry.host_name.as_deref().map(str::to_lowercase),
                entry.id.clone(),
            )
        });
        canvases
    }

    pub(in crate::runtime) fn tell_dosi_canvases(&mut self) {
        let canvases = self.dosi_canvases();
        if self.dosi_told.canvases.as_ref() != Some(&canvases) {
            self.drafts.follow(self.scope.user.as_deref(), &canvases);
            self.dosi_told.canvases = Some(canvases.clone());
            self.emit(EventBody::DosiCanvases { canvases });
            #[cfg(feature = "phone")]
            self.tell_dosi_status(true);
            self.tell_dosi_rows();
        }
    }

    /// Tells the apps how the conversation lies, from the first line that is not as they have it.
    fn tell_dosi_rows(&mut self) {
        let status = self.dosi.status();
        let canvases = self.dosi_told.canvases.as_deref().unwrap_or_default();
        let items = self.dosi_chat().items();
        let rows = crate::dosi::rows(&items, status.turn.as_deref(), canvases);
        let told = &self.dosi_told.rows;
        let from = rows
            .iter()
            .zip(told)
            .take_while(|(now, then)| now == then)
            .count();
        if from < rows.len().max(told.len()) {
            self.emit(EventBody::DosiRows {
                from: u32::try_from(from).unwrap_or(u32::MAX),
                rows: rows[from..].to_vec(),
            });
            self.dosi_told.rows = rows;
        }
    }

    /// The computer on which Dosi answers a phone: the one that the person picked, else where Dosi answered
    /// last, else the first that can start something. Dosi hears the person there, so it is one that the list
    /// of devices trusts, and nobody takes the place of the picked one.
    pub(in crate::runtime) fn dosi_elsewhere(&self) -> Option<DosiComputer> {
        if cfg!(feature = "host") || !self.dosi.is_on() {
            return None;
        }
        let own = self.network.identity().map(|identity| identity.device_id);
        // An online computer publishes its Dosi canvas only while Dosi is on.
        // Keep the last destination when it sleeps so a message can wait for it.
        let trusted = |id: &String| {
            own.as_ref() != Some(id)
                && self
                    .lists
                    .devices()
                    .iter()
                    .any(|device| device.device_id == *id && !device.recovery_key)
                && (!self.online
                    || !self.wakes.is_online(id)
                    || self.dosi_canvas_of(Some(id)).is_some())
        };
        let device = if let Some(picked) = &self.dosi_picked {
            Some(picked.clone()).filter(trusted)
        } else {
            let last = self.dosi_chat().last().map(|last| last.device.clone());
            last.filter(trusted).or_else(|| {
                self.remotes
                    .all()
                    .map(|remote| &remote.listed)
                    .filter(|listed| listed.dosi && self.owns(listed))
                    .map(|listed| listed.host_device_id.clone())
                    .find(trusted)
            })
        };
        Some(self.dosi_computer(&device?))
    }

    pub(in crate::runtime) fn dosi_status(&self) -> DosiStatus {
        DosiStatus {
            computer: self.dosi_elsewhere(),
            ..self.dosi.status()
        }
    }

    /// Its device, unless Dosi answers on this one.
    pub(in crate::runtime) fn dosi_device(&self) -> Option<String> {
        self.dosi_elsewhere().map(|computer| computer.device)
    }

    /// The canvas on which Dosi shows things there, or on this computer.
    pub(in crate::runtime) fn dosi_canvas_of(&self, device: Option<&str>) -> Option<Uuid> {
        let own = self
            .own_dosi_canvas()
            .and_then(|entry| Uuid::parse_str(&entry.id).ok());
        let there = self.remotes.all().map(|remote| &remote.listed);
        match device {
            None => own,
            Some(device) => there
                .filter(|listed| listed.dosi && self.owns(listed))
                .find(|listed| listed.host_device_id == device)
                .map(|listed| listed.id),
        }
    }

    /// The canvas of the computer where Dosi runs, and how a file gets there.
    fn dosi_files(&self, device: Option<&str>) -> Result<(Uuid, Keep)> {
        let own = self.network.identity().map(|identity| identity.device_id);
        if (device.is_none() || device == own.as_deref())
            && let Some(here) = self.dosi_files_here()?
        {
            return Ok(here);
        }
        let unreachable = || {
            Error::Text(text!(
                "Connect to Dosi's computer to send attachments. Your draft was not sent."
            ))
        };
        let device = device.ok_or_else(unreachable)?;
        let id = self.dosi_canvas_of(Some(device)).ok_or_else(unreachable)?;
        self.reachable(id).map_err(|_| unreachable())?;
        let remote = self.views.session(id).ok_or_else(unreachable)?;
        Ok((id, keep_there(remote.clone())))
    }

    /// Brings the files to Dosi's computer first, and then the words. They are for the conversation that the person
    /// sees now.
    pub(in crate::runtime) fn send_files_to_dosi(
        &mut self,
        command: &Command,
        message: ForDosi,
        pictures: Vec<String>,
        files: Vec<String>,
    ) -> Result<()> {
        let loading = Attached::load(pictures, files);
        let bringing = self.bring_to_dosi(message.device.as_deref(), loading)?;
        let conversation = self.dosi_chat().conversation_id().map(str::to_owned);
        let command = command.clone();
        self.spawn(bringing, move |runtime, brought, current| {
            let same = runtime.dosi_chat().conversation_id() == conversation.as_deref();
            let sent = brought.and_then(|brought| {
                (current && same).ok_or(Error::Stale)?;
                runtime.send_to_dosi(&message, Some(brought))
            });
            runtime.tend_dosi();
            match sent {
                Ok(_) => runtime.result(&command),
                Err(error) => runtime.error(&command, &error.before_send()),
            }
        });
        Ok(())
    }

    pub(in crate::runtime) fn bring_to_dosi<F>(
        &self,
        device: Option<&str>,
        loading: F,
    ) -> Result<impl Future<Output = Result<Brought>> + Send + use<F>>
    where
        F: Future<Output = Result<Attached>> + Send + 'static,
    {
        let (canvas, keep) = self.dosi_files(device)?;
        self.job_capacity()?;
        let permit = SENDING_FILES.try_acquire().map_err(|_| Error::Busy)?;
        Ok(async move {
            let _permit = permit;
            Ok(Brought {
                canvas,
                files: keep_all(keep, loading.await?).await?,
            })
        })
    }

    /// Gives the turn in which Dosi answers.
    pub(in crate::runtime) fn send_to_dosi(
        &mut self,
        message: &ForDosi,
        brought: Option<Brought>,
    ) -> Result<String> {
        if !self.dosi.is_on() {
            return Err(Error::Refused(crate::dosi::off()));
        }
        let device = message.device.as_deref();
        if let Some(brought) = &brought {
            let same = self.dosi_files(device)?.0 == brought.canvas;
            same.ok_or(Error::Stale)?;
        }
        let files = brought.map(|brought| brought.files).unwrap_or_default();
        let context = message.context.as_ref();
        let context = context.and_then(|context| self.dosi_context(context));
        let computer = device.map(|device| self.dosi_computer(device));
        let turn = self
            .dosi
            .send(&message.text, files, context, computer, None)?;
        if message.drafted {
            let key = self.draft_key(&DraftPlace::Dosi)?;
            self.drafts.arrived(key, &message.text.as_str().into());
        }
        Ok(turn)
    }

    pub(in crate::runtime) fn dosi_command(&mut self, command: &Command) -> Result<()> {
        let mut reply = None;
        match command {
            Command::DosiUse { on, .. } => self.dosi.turn_on(*on)?,
            Command::DosiSend {
                text,
                context,
                device,
                drafted,
                pictures,
                files,
                ..
            } => {
                let message = ForDosi {
                    text: text.clone(),
                    context: context.clone(),
                    device: device.clone(),
                    drafted: *drafted,
                };
                if !pictures.is_empty() || !files.is_empty() {
                    let (pictures, files) = (pictures.clone(), files.clone());
                    return self.send_files_to_dosi(command, message, pictures, files);
                }
                self.send_to_dosi(&message, None)?;
            }
            Command::DosiPick { device, .. } => {
                self.dosi_picked = Some(device.clone());
                self.tell_dosi_status(true);
            }
            Command::DosiStop { .. } => self.dosi.stop(),
            Command::DosiUnqueue { queued_id, .. } => self.dosi.unqueue(queued_id)?,
            Command::DosiAnswer {
                item_id, choices, ..
            } => {
                self.dosi.answer(item_id, choices.clone())?;
            }
            Command::DosiNew { .. } => self.dosi.renew()?,
            Command::DosiHistory { before, .. } => {
                let page = self.dosi_chat().page(before);
                reply = Some(Reply::DosiHistory { page });
            }
            _ => reply = self.dosi_here(command)?,
        }
        self.tend_dosi();
        match reply {
            Some(reply) => self.reply(command, reply),
            None => self.result(command),
        }
        Ok(())
    }

    pub(in crate::runtime) fn dosi_account(&mut self, new_scope: bool) {
        let account = self.approved_account();
        // A saved sign-in can still bring its account back.
        let known = account.is_some() || self.network.saved_sign_in() == SavedSignIn::Settled;
        if new_scope || known {
            self.share_dosi(account);
        }
        if new_scope {
            self.dosi_chat_mut().show_again();
        }
        self.dosi_told.known |= known;
    }

    pub(in crate::runtime) fn dosi_computer(&self, device: &str) -> DosiComputer {
        let known = self
            .lists
            .devices()
            .iter()
            .find(|known| known.device_id == device);
        DosiComputer {
            device: device.to_owned(),
            name: known.map_or_default(|known| known.label.clone()),
        }
    }

    pub(in crate::runtime) fn dosi_snapshot(&self) -> EventBody {
        let dosi = self.dosi.snapshot();
        EventBody::DosiSnapshot { dosi }
    }

    /// Tells the apps how Dosi is. What the person has before them is no news.
    pub(in crate::runtime) fn tell_dosi_status(&mut self, changed: bool) {
        let due = match &self.dosi_told.status {
            Some(told) => changed || (told.news && self.looks_at_dosi()),
            None => self.dosi_told.known || self.dosi_chat().is_chosen(),
        };
        if !due {
            return;
        }
        let mut status = self.dosi_status();
        if status.news && self.looks_at_dosi() {
            self.dosi_chat_mut().person_looks();
            status = self.dosi_status();
        }
        if self.dosi_told.status.as_ref() != Some(&status) {
            self.dosi_told.status = Some(status.clone());
            self.emit(EventBody::DosiStatus { dosi: status });
            self.follow_dosi();
        }
    }

    /// Lets Dosi go on, and does what follows from it: tells the apps, writes to the log, reads it.
    pub(in crate::runtime) fn tend_dosi(&mut self) {
        self.dosi_goes_on();
        let out = self.dosi_chat_mut().take();
        let changed = out.snapshot || !out.items.is_empty();
        self.tell_dosi_status(changed);
        for item in &out.items {
            let item = item.clone().shown();
            self.emit(EventBody::DosiItem { item });
        }
        if out.snapshot {
            self.emit(self.dosi_snapshot());
        }
        if changed {
            if !self.dosi_told.extending_last_row(&out) {
                self.tell_dosi_rows();
            }
            self.hear_dosi();
        }
        self.dosi_told_here(&out);
        let chat = self.dosi_chat();
        let (generation, Some(user)) = (chat.generation(), chat.book_user()) else {
            return;
        };
        if let Some(record) = out.write {
            let network = self.network.clone();
            let writing = async move { network.dosi_write(user, record).await };
            self.spawn(writing, move |runtime, result, _| {
                runtime.dosi_chat_mut().written(generation, result);
            });
        }
        if let Some(after) = out.read {
            let network = self.network.clone();
            let reading = async move { network.dosi_read(user, after).await };
            self.spawn(reading, move |runtime, result, _| {
                runtime.dosi.synced(generation, result);
            });
        }
        self.save_dosi_files(user, generation);
    }

    pub(in crate::runtime) fn watch_dosi(&mut self) {
        let Some((device, turn)) = self.dosi_chat().watched().filter(|_| self.shows_dosi()) else {
            return;
        };
        if self.dosi_watch.turn.as_deref() != Some(turn.as_str()) {
            self.dosi_watch = Watch {
                turn: Some(turn),
                ..Watch::default()
            };
        }
        let command = Command::DosiLive {
            request_id: Uuid::now_v7().to_string(),
            after: self.dosi_watch.version,
        };
        self.ask(
            |runtime, _| Some(&mut runtime.dosi_watch.question),
            &device,
            &command,
            |runtime, _, answer| runtime.dosi_watched(answer),
        );
    }

    fn dosi_watched(&mut self, answer: Result<Option<Reply>>) {
        let told = answer.and_then(live_of).and_then(|(version, live)| {
            live.is_none_or(|live| self.dosi_chat_mut().live(live))
                .then_some(version)
                .ok_or_else(|| Error::Invalid("the words continue no shown text".to_owned()))
        });
        let watch = &mut self.dosi_watch;
        watch.version = told.as_ref().ok().copied();
        match told {
            Ok(_) => watch.question.answered(Duration::ZERO),
            Err(error) => {
                watch.question.failed(FIRST_RETRY, LAST_RETRY);
                tracing::debug!(%error, "another computer did not tell what its Dosi writes");
            }
        }
        self.watch_dosi();
    }

    fn shows_dosi(&self) -> bool {
        self.here.talks() || self.on_screen()
    }

    pub(in crate::runtime) fn dosi_due(&self) -> Option<Instant> {
        self.dosi_watch.question.due().filter(|_| {
            self.jobs.len() < MAX_JOBS && self.shows_dosi() && self.dosi_chat().watched().is_some()
        })
    }

    fn dosi_context(&self, context: &DosiContext) -> Option<String> {
        let terminal = context.terminal.as_ref().and_then(|id| {
            self.session_entries()
                .find(|entry| &entry.id == id)
                .map(|entry| {
                    format!(
                        "the session \"{}\" ({})",
                        entry.name,
                        crate::ids::short_id(&entry.id)
                    )
                })
        });
        let project = context
            .project
            .as_ref()
            .and_then(|id| self.lists.project_name(id))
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

fn live_of(reply: Option<Reply>) -> Result<(u64, Option<DosiLive>)> {
    match reply {
        Some(Reply::DosiLive { live_version, live }) => Ok((live_version, live)),
        _ => Err(Error::Text(crate::error::other_version())),
    }
}
