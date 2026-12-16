mod answers;
mod clock;
mod cloud;
mod cue;
mod ear;
mod ears;
mod fillers;
mod floor;
mod judge;
mod mel;
mod pause;
mod reach;
mod script;
mod spoken;
mod voice;

use std::path::Path;

use tokio::{
    sync::mpsc,
    time::{Duration, Instant},
};

pub(crate) use ears::Microphone;
pub(crate) use floor::Phase;
pub(crate) use script::Heard;
pub use voice::{RATE, Sound, Speaker};

use crate::{
    dosi::DosiItem,
    protocol::{Talk as Shown, TalkPhase},
};
use answers::{Answers, Reply};
use clock::Clock;
use cue::Cue;
use ears::Ears;
use fillers::{FAREWELL, NOT_SENT};
use floor::{Action, Floor};
use pause::{Pause, Step};
use reach::Reach;
use voice::Voice;

const IDLE: Duration = Duration::from_mins(10);
const CLOSING: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Copy)]
pub(crate) struct Words<'a> {
    pub done: &'a str,
    pub pending: &'a str,
    pub from: f64,
    pub to: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum News {
    Waits,
    Done,
    Failed,
}

#[derive(Debug)]
pub(crate) enum Message {
    Heard(ears::Heard),
    Soniox {
        text: String,
        language: String,
        settled: bool,
        from: u32,
        to: u32,
    },
    SpeechError(crate::text::Text),
    Unsaid {
        sentence: Option<u64>,
        why: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Do {
    Send {
        text: String,
        heard: Option<Heard>,
        continues: bool,
        told: Vec<String>,
    },
    Answer {
        item: String,
        option: String,
    },
    Cut {
        turn: String,
    },
    Finish {
        last: bool,
    },
    Reach,
    Show,
    Close,
    End(String),
    SpeechError(crate::text::Text),
}

pub(crate) struct Talk {
    floor: Floor,
    pause: Pause,
    ears: Ears,
    voice: Voice,
    answers: Answers,
    shown: Shown,
    active: Instant,
    closing: Option<Instant>,
    reach: Reach,
    clock: Clock,
    cloud: Option<cloud::Listening>,
}

impl Talk {
    pub(crate) fn start(
        models: &Path,
        speaker: Speaker,
        messages: &mpsc::UnboundedSender<Message>,
    ) -> Self {
        let heard = messages.clone();
        let unsaid = messages.clone();
        let voice = Voice::start(models, speaker, move |sentence, why| {
            drop(unsaid.send(Message::Unsaid { sentence, why }));
        });
        let ears = Ears::start(models, move |sound| {
            drop(heard.send(Message::Heard(sound)));
        });
        Self::new(voice, ears, None)
    }

    pub(crate) fn soniox(
        models: &Path,
        speaker: Speaker,
        messages: &mpsc::UnboundedSender<Message>,
        client: crate::speech::Client,
        languages: Vec<String>,
    ) -> Self {
        let heard = messages.clone();
        let (mic, listening) = cloud::Listening::start(client.clone(), languages, messages);
        let voice = Voice::soniox(speaker, client, listening.input.clone(), messages.clone());
        let ears = Ears::start_with(models, Some(mic), move |sound| {
            drop(heard.send(Message::Heard(sound)));
        });
        Self::new(voice, ears, Some(listening))
    }

    pub(crate) const fn uses_soniox(&self) -> bool {
        self.cloud.is_some()
    }

    pub(crate) fn spoken_language(&self) -> Option<&str> {
        self.cloud.as_ref().map(|cloud| cloud.language.as_str())
    }

    fn new(voice: Voice, ears: Ears, cloud: Option<cloud::Listening>) -> Self {
        Self {
            floor: Floor::new(cloud.is_some()),
            pause: Pause::default(),
            cloud,
            ears,
            voice,
            answers: Answers::default(),
            shown: Shown {
                phase: TalkPhase::Listening,
                words: String::new(),
                heard: false,
                saying: String::new(),
                low: false,
            },
            active: Instant::now(),
            closing: None,
            reach: Reach::default(),
            clock: Clock::default(),
        }
    }

    pub(crate) fn microphone(&self) -> Microphone {
        self.ears.microphone()
    }

    pub(crate) const fn shown(&self) -> &Shown {
        &self.shown
    }

    pub(crate) fn due(&self) -> Option<Instant> {
        if self.closing.is_some() {
            return self.closing;
        }
        [
            self.floor.due(),
            self.pause.due(),
            self.reach.due(),
            self.idle_at(),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    fn idle_at(&self) -> Option<Instant> {
        if self.shown.phase == TalkPhase::Listening {
            Some(self.active + IDLE)
        } else {
            self.reach.lost_since().map(|since| since + IDLE)
        }
    }

    pub(crate) fn end(&mut self, now: Instant) {
        self.close(false, now);
    }

    fn close(&mut self, farewell: bool, now: Instant) {
        if self.closing.is_some() {
            return;
        }
        self.voice.hush();
        if let Some(listening) = &mut self.cloud {
            listening.stop();
        }
        if farewell {
            self.voice.say(voice::LINE, FAREWELL.to_owned());
        }
        self.voice.cue(Cue::Ended);
        self.closing = Some(now + CLOSING);
    }

    pub(crate) fn words(&mut self, words: Words<'_>, settled: bool, now: Instant) -> Vec<Do> {
        if self.closing.is_some() || self.cloud.is_some() {
            return Vec::new();
        }
        let heard = !words.done.trim().is_empty() || !words.pending.trim().is_empty();
        if settled && !heard && words.from == 0.0 && words.to == 0.0 {
            let step = self.pause.final_words();
            return self.step(step, now);
        }
        if !self.floor.takes(words.from, words.to) {
            return Vec::new();
        }
        if heard {
            self.active = now;
        }
        let actions = self.floor.words(words.done, words.pending, now);
        let mut does = self.act(actions, now);
        let mut step = if heard {
            self.pause.words(|| self.floor.ending(), now)
        } else {
            None
        };
        if settled {
            step = self.pause.final_words();
        }
        does.extend(self.step(step, now));
        does
    }

    pub(crate) fn sounded(&mut self, sentence: u64, ended: bool, now: Instant) -> Vec<Do> {
        let incomplete = ended && !self.voice.played(sentence);
        if self.closing.is_some() {
            return if sentence == voice::END_CUE && ended {
                vec![Do::Close]
            } else {
                Vec::new()
            };
        }
        if matches!(sentence, voice::CUE | voice::END_CUE) {
            return Vec::new();
        }
        let actions = if incomplete {
            self.floor.failed(sentence, now)
        } else if ended {
            self.floor.played(sentence, now)
        } else {
            self.floor.sound_started(sentence)
        };
        if actions.iter().any(|a| matches!(a, Action::Saying(_)))
            && let Some(times) = self.clock.sounded(now)
        {
            tracing::info!(
                heard_ms = times.heard.as_millis(),
                answer_ms = times.answer.as_millis(),
                voice_ms = times.voice.as_millis(),
                "the first sound of an answer in a talk with Dosi"
            );
        }
        self.act(actions, now)
    }

    pub(crate) fn message(&mut self, message: Message, now: Instant) -> Vec<Do> {
        if self.closing.is_some() {
            return Vec::new();
        }
        match message {
            Message::SpeechError(problem) => vec![Do::SpeechError(problem)],
            Message::Soniox {
                text,
                language,
                settled,
                from,
                to,
            } => {
                if self.cloud.is_none() {
                    return Vec::new();
                }
                if settled
                    && !self
                        .floor
                        .takes(f64::from(from) / 1000., f64::from(to) / 1000.)
                {
                    let clear = self.floor.words("", "", now);
                    return self.act(clear, now);
                }
                if text.chars().any(char::is_alphanumeric) {
                    self.active = now;
                }
                let actions = self.floor.words("", &text, now);
                let mut does = self.act(actions, now);
                if settled {
                    does.extend(self.step(Some(Step::End), now));
                    if let Some(cloud) = &mut self.cloud
                        && language.len() == 2
                        && language.bytes().all(|c| c.is_ascii_lowercase())
                        && does.iter().any(|action| {
                            matches!(action, Do::Send { text, .. }
                            if judge::judge(text, "") != judge::Verdict::Acknowledgement)
                        })
                    {
                        cloud.language = language;
                    }
                }
                does
            }
            Message::Heard(ears::Heard::Ready) => {
                self.voice.cue(Cue::Ready);
                vec![Do::Show]
            }
            Message::Heard(ears::Heard::Voice(speaks)) => {
                if !speaks {
                    self.clock.quiet(ears::STOPS_AFTER, now);
                }
                let step = if self.cloud.is_none() {
                    self.pause.voice(speaks, now)
                } else {
                    None
                };
                let actions = self.floor.voice(speaks, now);
                let mut does = self.act(actions, now);
                does.extend(self.step(step, now));
                does
            }
            Message::Heard(ears::Heard::Finished(finished)) => {
                let step = self.pause.judged(finished, self.floor.ending(), now);
                self.step(step, now)
            }
            Message::Unsaid {
                sentence: Some(sentence),
                ..
            } => {
                let actions = self.floor.failed(sentence, now);
                self.act(actions, now)
            }
            Message::Heard(ears::Heard::Failed(why))
            | Message::Unsaid {
                sentence: None,
                why,
            } => vec![Do::End(why)],
        }
    }

    pub(crate) fn session_news(&mut self, session: &str, news: News, now: Instant) {
        if self.closing.is_none() {
            self.floor.news(&fillers::session(session, news), now);
        }
    }

    pub(crate) fn item(&mut self, item: &DosiItem, now: Instant) -> Vec<Do> {
        let replies = self.answers.item(item);
        self.hear(replies, now)
    }

    pub(crate) fn settle(&mut self, unfinished: impl Fn(&str) -> bool, now: Instant) -> Vec<Do> {
        let replies = self.answers.settle(unfinished);
        self.hear(replies, now)
    }

    pub(crate) fn sent(&mut self, turn: Option<&str>, now: Instant) -> Vec<Do> {
        let Some(turn) = turn else {
            return self.answered(false, now);
        };
        self.floor.sent(turn);
        self.answers.expect(turn);
        self.answered(true, now)
    }

    pub(crate) fn answered(&mut self, sent: bool, now: Instant) -> Vec<Do> {
        let actions = if sent {
            self.floor.accepted().into_iter().collect()
        } else {
            self.floor.unsent(NOT_SENT, now)
        };
        self.act(actions, now)
    }

    pub(crate) fn tick(&mut self, taken: impl Fn(&str) -> bool, now: Instant) -> Vec<Do> {
        if let Some(at) = self.closing {
            return if now >= at {
                vec![Do::Close]
            } else {
                Vec::new()
            };
        }
        let reached = self.floor.awaits().is_none_or(taken);
        let tries = self.reach.follow(reached, now);
        if self.idle_at().is_some_and(|at| now >= at) {
            self.close(false, now);
            return Vec::new();
        }
        let actions = self.floor.tick(reached, now);
        let mut does = self.act(actions, now);
        if tries {
            does.push(Do::Reach);
        }
        let step = self.pause.tick(now);
        does.extend(self.step(step, now));
        does
    }

    fn hear(&mut self, replies: Vec<Reply>, now: Instant) -> Vec<Do> {
        if self.closing.is_some() {
            return Vec::new();
        }
        let mut actions = Vec::new();
        for reply in replies {
            actions.extend(match reply {
                Reply::Text {
                    turn,
                    message,
                    more,
                    emotion,
                    whole,
                } => {
                    let mut actions = self.floor.answer_text(&turn, &message, &more, emotion, now);
                    if whole {
                        actions.extend(self.floor.answer_text_end(&turn, &message));
                    }
                    actions
                }
                Reply::Step { turn, id, line } => self.floor.answer_step(&turn, &id, &line, now),
                Reply::StepEnded { id } => self.floor.step_ended(&id),
                Reply::Question { turn, text } => self.floor.answer_question(&turn, &text),
                Reply::Stopped { turn } => self.floor.answer_stopped(&turn, now),
                Reply::Ended { turn } => self.floor.answer_ended(&turn, now),
            });
        }
        self.act(actions, now)
    }

    fn step(&mut self, step: Option<Step>, now: Instant) -> Vec<Do> {
        match step {
            Some(Step::Finish { last }) => vec![Do::Finish { last }],
            Some(Step::End) => {
                self.ears.new_words();
                let actions = self.floor.utterance_end(now);
                self.act(actions, now)
            }
            None => Vec::new(),
        }
    }

    fn act(&mut self, mut actions: Vec<Action>, now: Instant) -> Vec<Do> {
        self.floor
            .feedback(self.reach.lost_since().is_none(), &mut actions);
        let mut does = Vec::new();
        let before = self.shown.clone();
        for action in actions {
            match action {
                Action::Send {
                    text,
                    heard,
                    continues,
                    told,
                } => {
                    self.clock.sent(now);
                    self.pause.sent(continues, now);
                    let option = self.answers.asked().and_then(|asked| {
                        let option = answers::chosen(&text, &asked.options)?;
                        Some((asked.item.clone(), option.to_owned()))
                    });
                    does.push(match option {
                        Some((item, option)) => Do::Answer { item, option },
                        None => Do::Send {
                            text,
                            heard,
                            continues,
                            told,
                        },
                    });
                }
                Action::Cut { turn } => does.push(Do::Cut { turn }),
                Action::Say {
                    sentence,
                    text,
                    emotion,
                } => {
                    self.clock.said(now);
                    if let Some(cloud) = &self.cloud {
                        self.voice
                            .say_in(sentence, text, cloud.language.clone(), emotion);
                    } else {
                        self.voice.say(sentence, text);
                    }
                }
                Action::Fill { text } => {
                    let said = ear::say(&[ear::Piece {
                        text: &text,
                        code: false,
                    }]);
                    self.voice.say(voice::LINE, said);
                    self.active = now;
                }
                Action::Hush => {
                    self.voice.hush();
                    self.shown.saying.clear();
                    self.shown.low = false;
                }
                Action::Low(low) => self.shown.low = low,
                Action::Cue(cue) => self.voice.cue(cue),
                Action::Pulse(sentence) => self.voice.pulse(sentence),
                Action::StopPulse(sentence) => self.voice.stop_pulse(sentence),
                Action::Bye => self.close(true, now),
                Action::Show(phase) => {
                    if self.shown.phase == TalkPhase::Speaking && phase != Phase::Speaking {
                        self.voice.end_segment();
                    }
                    self.shown.phase = match phase {
                        Phase::Listening => TalkPhase::Listening,
                        Phase::Thinking => TalkPhase::Thinking,
                        Phase::Speaking => TalkPhase::Speaking,
                    };
                    if phase != Phase::Speaking {
                        self.shown.saying.clear();
                    }
                }
                Action::Words { text, done } => {
                    self.shown.heard = done;
                    if !done || !text.is_empty() {
                        self.shown.words = text;
                    } else if !before.heard {
                        self.shown.words.clear();
                    }
                }
                Action::Saying(text) => self.shown.saying = text,
            }
        }
        if self.shown != before {
            self.active = now;
            does.push(Do::Show);
        }
        does
    }
}

pub(crate) fn told_note(told: &[String]) -> String {
    let lines: Vec<String> = told.iter().map(|line| format!("\"{line}\"")).collect();
    format!(
        "(Kodosi's voice told the person since their last message: {})",
        lines.join(" ")
    )
}

pub(crate) const CONTINUES: &str = "(The person went on speaking before you answered. Their last \
    message and this one are one message: answer them together.)";

pub(crate) fn heard_note(heard: &Heard) -> String {
    match (heard.heard.is_empty(), &heard.cut_off) {
        (true, Some(cut_off)) => format!(
            "(The person stopped your last answer while the voice said: \"{cut_off}\" They heard \
             nothing after it.)"
        ),
        (false, Some(cut_off)) => format!(
            "(The person stopped your last answer. They heard: \"{}\" The voice was at: \
             \"{cut_off}\" They heard nothing after it.)",
            heard.heard
        ),
        (false, None) => format!(
            "(The person spoke over the end of your last answer. They heard: \"{}\")",
            heard.heard
        ),
        (true, None) => "(The person stopped your last answer before they heard it.)".to_owned(),
    }
}

#[cfg(test)]
#[test]
fn a_settled_fragment_and_its_continuation_reach_dosi_as_one_request() {
    let root = tempfile::tempdir().unwrap();
    let (messages, _inbox) = mpsc::unbounded_channel();
    for gap in [1, 2] {
        let mut talk = Talk::start(root.path(), std::sync::Arc::new(|_, _| {}), &messages);
        let now = Instant::now();
        let at = |ms| now + Duration::from_millis(ms);
        let voice = |speaks| Message::Heard(ears::Heard::Voice(speaks));
        let finished = || Message::Heard(ears::Heard::Finished(true));
        let first = Words {
            done: "Please check the weather.",
            pending: "",
            from: 0.,
            to: 1.,
        };
        talk.message(voice(true), now);
        talk.message(voice(false), at(1224));
        talk.words(first, true, at(1250));
        assert!(talk.message(finished(), at(1750)).is_empty());
        let resumed = 1000 + gap * 1000 + 128;
        assert!(talk.tick(|_| true, at(resumed)).is_empty());
        talk.message(voice(true), at(resumed));
        assert!(talk.tick(|_| true, at(resumed + 1300)).is_empty());
        talk.message(voice(false), at(resumed + 1400));
        let rest = Words {
            done: "In London tomorrow.",
            pending: "",
            from: 1.2,
            to: 4.,
        };
        talk.words(rest, true, at(resumed + 1500));
        talk.message(finished(), at(resumed + 1900));
        let result = talk.tick(|_| true, at(resumed + 3700));
        assert!(result.iter().any(
            |step| matches!(step, Do::Send { text, continues: false, .. }
            if text == "Please check the weather. In London tomorrow.")
        ));
    }
}

#[cfg(test)]
#[test]
fn a_late_recognizer_result_cannot_finish_the_next_question() {
    let root = tempfile::tempdir().unwrap();
    let (messages, _inbox) = mpsc::unbounded_channel();
    let mut talk = Talk::start(root.path(), std::sync::Arc::new(|_, _| {}), &messages);
    let now = Instant::now();
    let first = Words {
        done: "What needs me?",
        pending: "",
        from: 0.0,
        to: 1.0,
    };
    talk.message(Message::Heard(ears::Heard::Voice(true)), now);
    talk.message(Message::Heard(ears::Heard::Voice(false)), now);
    talk.words(first, false, now);
    let settled = Words {
        done: "",
        pending: "",
        from: 0.0,
        to: 0.0,
    };
    assert!(talk.words(settled, true, now).is_empty());
    let sent = talk.message(Message::Heard(ears::Heard::Finished(true)), now);
    assert!(sent.iter().any(|step| matches!(step, Do::Send { .. })));

    let second = Words {
        done: "",
        pending: "Can you open the notes?",
        from: 1.1,
        to: 2.0,
    };
    talk.message(Message::Heard(ears::Heard::Voice(true)), now);
    talk.words(second, false, now);
    talk.message(Message::Heard(ears::Heard::Voice(false)), now);
    assert_eq!(
        talk.message(Message::Heard(ears::Heard::Finished(true)), now),
        [Do::Finish { last: true }]
    );
    assert!(talk.words(first, true, now).is_empty());
    assert!(
        talk.words(Words { done: "", ..first }, true, now)
            .is_empty()
    );
    let corrected = Words {
        done: "Can you open the project notes?",
        pending: "",
        ..second
    };
    let sent = talk.words(corrected, true, now);
    assert!(sent.iter().any(|step| matches!(step,
        Do::Send { text, .. } if text == corrected.done)));
}

#[cfg(test)]
#[test]
fn a_late_cue_completion_cannot_cut_off_the_hangup_sound() {
    use std::sync::Arc;

    let root = tempfile::tempdir().unwrap();
    let (messages, _inbox) = mpsc::unbounded_channel();
    let (played, mut ends) = mpsc::unbounded_channel();
    let speaker = Arc::new(move |_, sound: Sound<'_>| {
        if let Sound::End { sentence } = sound {
            played.send(sentence).unwrap();
        }
    });
    let mut talk = Talk::start(root.path(), speaker, &messages);
    let now = Instant::now();
    talk.message(Message::Heard(ears::Heard::Ready), now);
    let ready = ends.try_recv().unwrap();
    talk.end(now);
    let goodbye = ends.try_recv().unwrap();
    for (sentence, ended) in [(ready, true), (goodbye, false), (ready, true)] {
        assert!(talk.sounded(sentence, ended, now).is_empty());
    }
    assert_eq!(talk.sounded(goodbye, true, now), [Do::Close]);
}
