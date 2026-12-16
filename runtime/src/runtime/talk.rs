use std::{
    collections::VecDeque,
    path::Path,
    sync::{Arc, Mutex, PoisonError},
};

use serde_json::{Value, json};
use tokio::{sync::mpsc, time::Instant};
use uuid::Uuid;

use super::Runtime;
use crate::{
    Command, Error, Result,
    dosi::{DosiBody, DosiComputer, DosiItem, DosiVoice, Output},
    protocol::{EventBody, SessionEntry},
    talk::{self, Do, Microphone, News, Speaker, Talk},
    terminal::Waiting,
    text::Text,
};

const MOST_SESSIONS: usize = 24;
const MOST_ACTIVITY: usize = 160;

#[derive(Default)]
pub struct Line {
    microphone: Mutex<Option<Microphone>>,
    speaker: Mutex<Option<Speaker>>,
}

impl Line {
    pub fn hear(&self, samples: &[f32]) {
        let microphone = self
            .microphone
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(microphone) = microphone.as_ref() {
            microphone.hear(samples);
        }
    }

    pub fn play_through(&self, speaker: Speaker) {
        *self.speaker.lock().unwrap_or_else(PoisonError::into_inner) = Some(speaker);
    }

    fn speaker(&self) -> Option<Speaker> {
        self.speaker
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn listen_with(&self, microphone: Option<Microphone>) {
        *self
            .microphone
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = microphone;
    }
}

#[derive(Debug)]
pub enum Input {
    Words {
        done: String,
        pending: String,
        from: f64,
        to: f64,
        settled: bool,
    },
    Sounded {
        sentence: u64,
        ended: bool,
    },
}

struct Open {
    talk: Talk,
    announced: bool,
    computer: Option<DosiComputer>,
    messages: mpsc::UnboundedReceiver<talk::Message>,
}

pub(super) struct Talks {
    line: Arc<Line>,
    open: Option<Open>,
}

impl Talks {
    pub(super) fn uses_soniox(&self) -> bool {
        self.open
            .as_ref()
            .is_some_and(|open| open.talk.uses_soniox())
    }

    pub(super) const fn new(line: Arc<Line>) -> Self {
        Self { line, open: None }
    }

    pub(super) async fn message(&mut self) -> talk::Message {
        let next = match self.open.as_mut() {
            Some(open) => open.messages.recv().await,
            None => None,
        };
        match next {
            Some(message) => message,
            None => std::future::pending().await,
        }
    }

    pub(super) fn snapshot(&self) -> Option<Value> {
        if self.open.as_ref().is_some_and(|open| !open.announced) {
            return None;
        }
        Some(self.state(None))
    }

    fn state(&self, problem: Option<Text>) -> Value {
        let talk = self.open.as_ref().map(|open| open.talk.shown().clone());
        json!(EventBody::TalkState { talk, problem })
    }

    pub(super) fn due(&self) -> Option<Instant> {
        self.open.as_ref().and_then(|open| open.talk.due())
    }

    pub(super) const fn is_open(&self) -> bool {
        self.open.is_some()
    }
}

impl Runtime {
    pub(super) fn talk_command(&mut self, command: &Command) -> Result<()> {
        match command {
            Command::TalkStart {
                device,
                models,
                speech,
                languages,
                ..
            } => {
                let speaker = self.talk.line.speaker().ok_or_else(|| {
                    Error::Invalid("this app plays no sound of a talk".to_owned())
                })?;
                let client = speech
                    .map(|revision| self.speech_client(revision))
                    .transpose()?;
                self.talk_drop();
                let (sender, messages) = mpsc::unbounded_channel();
                let talk = match client {
                    Some(client) => Talk::soniox(
                        Path::new(models),
                        speaker,
                        &sender,
                        client,
                        languages.clone(),
                    ),
                    None => Talk::start(Path::new(models), speaker, &sender),
                };
                self.talk.line.listen_with(Some(talk.microphone()));
                self.talk.open = Some(Open {
                    talk,
                    announced: false,
                    computer: device.as_deref().map(|device| self.dosi_computer(device)),
                    messages,
                });
                if let Some(device) = device {
                    self.talk_warms(device);
                }
            }
            Command::TalkStop { cue: true, .. } => {
                if let Some(open) = self.talk.open.as_mut() {
                    open.talk.end(Instant::now());
                }
            }
            Command::TalkStop { cue: false, .. } => {
                self.talk_drop();
            }
            _ => return Err(Error::Invalid("expected a command of a talk".to_owned())),
        }
        self.emit(super::answer(command, Ok(())));
        Ok(())
    }

    fn talk_warms(&self, device: &str) {
        let Some(conversation) = self.dosi.conversation() else {
            return;
        };
        let Ok(request) = serde_json::to_value(Command::DosiWarm {
            request_id: Uuid::now_v7().to_string(),
            conversation,
        }) else {
            return;
        };
        let (network, device) = (self.network.clone(), device.to_owned());
        tokio::spawn(async move {
            if let Err(error) = network.ask_computer(&device, request).await {
                tracing::debug!(%error, "a computer did not start Dosi's agent before a talk");
            }
        });
    }

    pub(super) fn talk_input(&mut self, input: Input) {
        let Some(open) = self.talk.open.as_mut() else {
            return;
        };
        let now = Instant::now();
        let does = match input {
            Input::Words {
                done,
                pending,
                from,
                to,
                settled,
            } => {
                let words = talk::Words {
                    done: &done,
                    pending: &pending,
                    from,
                    to,
                };
                open.talk.words(words, settled, now)
            }
            Input::Sounded { sentence, ended } => open.talk.sounded(sentence, ended, now),
        };
        self.talk_do(does);
    }

    pub(super) fn talk_message(&mut self, message: talk::Message) {
        if let Some(open) = self.talk.open.as_mut() {
            let does = open.talk.message(message, Instant::now());
            self.talk_do(does);
        }
    }

    pub(super) fn talk_tick(&mut self) {
        let now = Instant::now();
        if let Some(open) = self
            .talk
            .open
            .as_mut()
            .filter(|open| open.talk.due().is_some_and(|due| due <= now))
        {
            let (online, dosi) = (self.online, &self.dosi);
            let does = open.talk.tick(
                |turn| online && (dosi.works_on(turn) || !dosi.awaits(turn)),
                now,
            );
            self.talk_do(does);
        }
    }

    pub(super) fn talk_hears(&mut self, items: &[DosiItem]) {
        let Some(open) = self.talk.open.as_mut() else {
            return;
        };
        let now = Instant::now();
        let mut does = Vec::new();
        for item in items {
            does.extend(open.talk.item(item, now));
        }
        let dosi = &self.dosi;
        does.extend(open.talk.settle(|turn| dosi.awaits(turn), now));
        self.talk_do(does);
    }

    fn talk_do(&mut self, does: Vec<Do>) {
        let mut does = VecDeque::from(does);
        let mut show = false;
        let (mut taken_back, mut stopped) = (Vec::new(), false);
        while let Some(step) = does.pop_front() {
            match step {
                Do::Send {
                    text,
                    heard,
                    continues,
                    told,
                } => {
                    let Some(open) = self.talk.open.as_ref() else {
                        return;
                    };
                    let computer = open.computer.clone();
                    let voice = if open.talk.uses_soniox() {
                        DosiVoice::Soniox
                    } else {
                        DosiVoice::Local
                    };
                    let continues = continues && (stopped || taken_back.is_empty());
                    let text = std::mem::take(&mut taken_back)
                        .into_iter()
                        .chain([text])
                        .collect::<Vec<_>>()
                        .join(" ");
                    let context = self.talk_context(heard.as_ref(), continues, &told);
                    let mut out = Output::default();
                    let sent =
                        self.dosi
                            .send(&text, Vec::new(), context, computer, Some(voice), &mut out);
                    let turn = out.items.iter().rev().find_map(|item| {
                        matches!(&item.body, DosiBody::Person { text: said, .. } if said == text.trim())
                            .then(|| item.turn.clone())
                    });
                    self.dosi_output(out);
                    if let Some(open) = self.talk.open.as_mut() {
                        let turn = turn.as_deref().filter(|_| sent.is_ok());
                        does.extend(open.talk.sent(turn, Instant::now()));
                    }
                    if let Err(error) = sent {
                        self.talk_show(Some(error.text()));
                    }
                }
                Do::Answer { item, option } => {
                    let mut out = Output::default();
                    let result = self.dosi.answer(&item, vec![option], &mut out);
                    self.dosi_output(out);
                    if let Some(open) = self.talk.open.as_mut() {
                        does.extend(open.talk.answered(result.is_ok(), Instant::now()));
                    }
                    if let Err(error) = result {
                        self.talk_show(Some(error.text()));
                    }
                }
                Do::Cut { turn } => {
                    let mut out = Output::default();
                    if self.dosi.works_on(&turn) {
                        self.dosi.stop(&mut out);
                        stopped = true;
                    } else {
                        match self.dosi.take_back_turn(&turn, &mut out) {
                            Ok(Some(text)) => taken_back.push(text),
                            Ok(None) => {}
                            Err(error) => self.talk_show(Some(error.text())),
                        }
                    }
                    self.dosi_output(out);
                }
                Do::Finish { last } => self.emit(json!(EventBody::TalkFinish { last })),
                Do::Reach => {
                    self.network.retry_now();
                    self.retry_views_now();
                    self.dosi_retry_now();
                }
                Do::Show => show = true,
                Do::Close => {
                    self.talk_end(None);
                    return;
                }
                Do::SpeechError(problem) => {
                    self.talk_end(Some(problem));
                    return;
                }
                Do::End(why) => {
                    tracing::warn!(why, "a talk with Dosi ended by itself");
                    self.talk_end(Some(text!("This device cannot talk with Dosi.")));
                    return;
                }
            }
        }
        if show {
            self.talk_show(None);
        }
    }

    fn talk_show(&mut self, problem: Option<Text>) {
        if let Some(open) = self.talk.open.as_mut() {
            open.announced = true;
        }
        self.emit(self.talk.state(problem));
    }

    fn talk_drop(&mut self) -> bool {
        self.talk.line.listen_with(None);
        self.talk.open.take().is_some()
    }

    pub(super) fn talk_end(&mut self, problem: Option<Text>) {
        if self.talk_drop() || problem.is_some() {
            self.talk_show(problem);
        }
    }

    pub(super) fn talk_news(&mut self, id: &str, wait: Waiting) {
        if self.talk.open.is_none() {
            return;
        }
        let Some(name) = self
            .session_entries()
            .find(|entry| entry.id == id && !entry.hidden)
            .map(|entry| entry.name.clone())
        else {
            return;
        };
        let news = match wait {
            Waiting::Blocked => News::Waits,
            Waiting::Done => News::Done,
            Waiting::Error => News::Failed,
        };
        if let Some(open) = self.talk.open.as_mut() {
            open.talk.session_news(&name, news, Instant::now());
        }
    }

    fn talk_context(
        &self,
        heard: Option<&talk::Heard>,
        continues: bool,
        told: &[String],
    ) -> Option<String> {
        let mut parts = Vec::new();
        if let Some(language) = self
            .talk
            .open
            .as_ref()
            .and_then(|open| open.talk.spoken_language())
        {
            parts.push(format!("(Reply in the speaker's language, ISO code {language}, unless they request another language. Use simplified characters for Chinese.)"));
        }
        let sessions: Vec<String> = self
            .entries()
            .iter()
            .filter(|entry| !entry.hidden)
            .take(MOST_SESSIONS)
            .map(session_line)
            .collect();
        if !sessions.is_empty() {
            parts.push(format!(
                "(The person's sessions in Kodosi now:\n{})",
                sessions.join("\n")
            ));
        }
        if !told.is_empty() {
            parts.push(talk::told_note(told));
        }
        parts.extend(heard.map(talk::heard_note));
        if continues {
            parts.push(talk::CONTINUES.to_owned());
        }
        (!parts.is_empty()).then(|| parts.join("\n\n"))
    }
}

fn session_line(entry: &SessionEntry) -> String {
    let place = entry
        .host_name
        .as_ref()
        .map_or_else(String::new, |computer| format!(" on {computer}"));
    let state = match (entry.working, entry.waiting) {
        (true, _) => "works",
        (false, Some(Waiting::Blocked)) => "waits for the person",
        (false, Some(Waiting::Done)) => "is done",
        (false, Some(Waiting::Error)) => "failed",
        (false, None) => "is idle",
    };
    let program = entry.program.as_ref().map_or_else(
        || "a shell".to_owned(),
        |program| format!("{program} {state}"),
    );
    let activity = entry
        .activity
        .as_deref()
        .filter(|activity| !activity.is_empty())
        .map_or_else(String::new, |activity| {
            format!(
                " ({})",
                &activity[..activity.floor_char_boundary(MOST_ACTIVITY)]
            )
        });
    format!("- \"{}\"{place}: {program}{activity}", entry.name)
}
