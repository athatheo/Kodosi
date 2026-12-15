use std::collections::VecDeque;

use tokio::time::{Duration, Instant};

use super::{
    cue::Cue,
    fillers::{Fillers, IN_THE_CHAT, UNREACHED},
    judge::{Command, Ending, Verdict, after_words, command, ending, judge, own, words},
    script::{Heard, Script},
    spoken::{Line, Spoken},
    voice::LINE,
};

/// An agent's first sentence takes about a second.
const FILL_AFTER: Duration = Duration::from_millis(1_600);
const FILL_GAP: Duration = Duration::from_millis(1_500);
const STEP_SETTLES: Duration = Duration::from_millis(300);
const STILL_AGAIN: Duration = Duration::from_secs(30);
const STILL_AT_MOST: Duration = Duration::from_mins(4);
const UNREACHED_AFTER: Duration = Duration::from_secs(4);
/// The echo of a line can reach the recognizer three seconds after the line started to play.
const FILL_ECHO: Duration = Duration::from_secs(3);
const SETTLE_AFTER: Duration = Duration::from_millis(250);
/// The end of Dosi's text can reach the device a moment after the step that follows it.
const WHOLE_AFTER: Duration = Duration::from_millis(400);
const QUIET_AFTER: Duration = Duration::from_millis(600);
/// The recognizer hears a played sentence up to a second after it played.
const ECHO_AFTER: Duration = Duration::from_secs(1);
const LOW_AFTER_NOISE: Duration = Duration::from_millis(700);
/// A recognizer writes the first word of a voice about half a second after the voice starts.
const WORDS_AFTER_VOICE: Duration = Duration::from_millis(900);
/// A recognizer writes a word up to 1.5 s after the voice detector heard its voice end.
const WORDS_AFTER_A_VOICE: Duration = Duration::from_millis(1_500);
// The turn model already waits for silence. Allow a short gap for resumed speech
// when the recognizer finishes early, without delaying a settled answer again.
const SOUND_AFTER: Duration = Duration::from_millis(500);
const NEWS_AFTER: Duration = Duration::from_millis(500);
const NEWS_GAP: Duration = Duration::from_millis(2_500);
const NEWS_LIFE: Duration = Duration::from_mins(2);
const MOST_NEWS: usize = 3;
const AHEAD: usize = 2;
const CUT_MEMORY: usize = 8;
const OVERLAP: f64 = 0.05;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Phase {
    Listening,
    Thinking,
    Speaking,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Action {
    Send {
        text: String,
        heard: Option<Heard>,
        continues: bool,
        told: Vec<String>,
    },
    Cut {
        turn: String,
    },
    Say {
        sentence: u64,
        text: String,
    },
    Hush,
    Fill {
        text: String,
    },
    Low(bool),
    Show(Phase),
    Words {
        text: String,
        done: bool,
    },
    Saying(String),
    Cue(Cue),
    Pulse(u64),
    StopPulse(u64),
    Bye,
}

#[derive(Debug, Default)]
struct Utterance {
    done: String,
    pending: String,
    interrupted: bool,
    voiced: bool,
    /// Echo cancelling leaves some of Dosi's voice in what the recognizer hears.
    said: String,
    /// A recognizer rewrites its words of Dosi's voice when the person's words come.
    dosis_words: Vec<String>,
    said_before: String,
    over: Vec<u64>,
    last: Option<Instant>,
    line: Option<Instant>,
    through: f64,
}

fn still_again(time: usize) -> Duration {
    let doubled = u32::try_from(time.saturating_sub(1))
        .ok()
        .and_then(|times| 2_u32.checked_pow(times))
        .and_then(|factor| STILL_AGAIN.checked_mul(factor));
    doubled.map_or(STILL_AT_MOST, |wait| wait.min(STILL_AT_MOST))
}

impl Utterance {
    fn own(&self) -> String {
        let text = self.text();
        if self.said.is_empty() && self.said_before.is_empty() && self.dosis_words.is_empty() {
            // Without an echo to remove, start at the first word as after_words does.
            let first = text.find(char::is_alphanumeric).unwrap_or(text.len());
            return if first == 0 {
                text
            } else {
                text[first..].to_owned()
            };
        }
        let theirs = |dosis: &str| {
            if dosis.is_empty() {
                text.clone()
            } else {
                own(&text, dosis).to_owned()
            }
        };
        let own = theirs(&self.dosis());
        if own.is_empty() && self.voiced {
            return theirs(&self.said);
        }
        let stayed = words(&text)
            .iter()
            .zip(&self.dosis_words)
            .take_while(|(now, before)| now == before)
            .count();
        let later = after_words(&text, stayed);
        if later.len() < own.len() {
            later.to_owned()
        } else {
            own
        }
    }

    fn dosis(&self) -> String {
        format!("{}{}", self.said, self.said_before)
    }

    fn is_dosis_voice(&self) -> bool {
        !self.voiced && (!self.said.is_empty() || !self.said_before.is_empty())
    }

    fn text(&self) -> String {
        let mut text = self.done.trim().to_owned();
        let pending = self.pending.trim();
        if !pending.is_empty() {
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(pending);
        }
        text
    }
}

#[derive(Debug)]
struct Progress {
    id: String,
    line: String,
}

#[derive(Debug, Default)]
struct Answer {
    turn: Option<String>,
    message: Option<String>,
    spoken: Spoken,
    script: Script,
    waiting: VecDeque<(u64, String)>,
    given: usize,
    sounding: VecDeque<u64>,
    asks: bool,
    ended: bool,
    again: bool,
    step: Option<Progress>,
}

impl Answer {
    fn has_sound(&self) -> bool {
        !self.sounding.is_empty() || self.given > 0 || !self.waiting.is_empty()
    }
}

#[derive(Debug)]
struct Wait {
    since: Instant,
    next: Option<Instant>,
    check: Instant,
    step: Option<Progress>,
    announced: bool,
    unreachable: usize,
}

impl Wait {
    fn for_words(now: Instant) -> Self {
        Self {
            since: now,
            next: Some(now + FILL_AFTER),
            check: now + UNREACHED_AFTER,
            step: None,
            announced: false,
            unreachable: 0,
        }
    }
}

#[derive(Debug)]
pub(crate) struct Floor {
    phase: Phase,
    utterance: Utterance,
    heard: Option<Heard>,
    answer: Option<Answer>,
    cut: VecDeque<String>,
    next_sentence: u64,
    pulse: Option<u64>,
    wait: Option<Wait>,
    filled: Option<(String, Instant)>,
    said_last: Option<(String, Instant)>,
    settle_at: Option<Instant>,
    whole_at: Option<Instant>,
    quiet_at: Option<Instant>,
    low: bool,
    full_at: Option<Instant>,
    words_by: Option<Instant>,
    voice: bool,
    voice_ended: Option<Instant>,
    fillers: Fillers,
    awaited: VecDeque<String>,
    unheard: bool,
    ended_through: f64,
    last: Option<Script>,
    news: VecDeque<(String, Instant)>,
    news_at: Option<Instant>,
    told: Vec<String>,
    line: OwnLine,
    quiet_until: Option<Instant>,
    unsent: Option<String>,
}

/// A line that the talk says by itself, such as a wait line or news, from its start to the end of
/// its sound.
#[derive(Debug, Default)]
struct OwnLine {
    step_id: Option<String>,
    queued: bool,
    sounds: bool,
    news: Option<(String, Instant)>,
}

impl Default for Floor {
    fn default() -> Self {
        Self {
            phase: Phase::Listening,
            utterance: Utterance::default(),
            heard: None,
            answer: None,
            cut: VecDeque::new(),
            next_sentence: 1,
            pulse: None,
            wait: None,
            filled: None,
            said_last: None,
            settle_at: None,
            whole_at: None,
            quiet_at: None,
            low: false,
            full_at: None,
            words_by: None,
            voice: false,
            voice_ended: None,
            fillers: Fillers::default(),
            awaited: VecDeque::new(),
            unheard: false,
            ended_through: f64::NEG_INFINITY,
            last: None,
            news: VecDeque::new(),
            news_at: None,
            told: Vec::new(),
            line: OwnLine::default(),
            quiet_until: None,
            unsent: None,
        }
    }
}

impl Floor {
    #[cfg(test)]
    const fn phase(&self) -> Phase {
        self.phase
    }

    pub(crate) fn awaits(&self) -> Option<&str> {
        self.awaited.front().map(String::as_str)
    }

    pub(crate) fn due(&self) -> Option<Instant> {
        [
            self.settle_at,
            self.whole_at,
            self.quiet_at,
            self.full_at,
            self.words_by,
            self.news_at,
            self.quiet_until,
            self.wait
                .as_ref()
                .map(|wait| wait.next.unwrap_or(wait.check)),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    /// A recognizer that settles words late writes them again after they went to Dosi.
    pub(crate) fn takes(&mut self, from: f64, to: f64) -> bool {
        if from < self.ended_through - OVERLAP {
            return false;
        }
        self.utterance.through = self.utterance.through.max(to);
        true
    }

    pub(crate) fn words(&mut self, done: &str, pending: &str, now: Instant) -> Vec<Action> {
        if !done.trim().is_empty() {
            if !self.utterance.done.is_empty() {
                self.utterance.done.push(' ');
            }
            self.utterance.done.push_str(done.trim());
        }
        pending.clone_into(&mut self.utterance.pending);
        if self.utterance.text().is_empty() {
            self.utterance = Utterance {
                through: self.utterance.through,
                ..Utterance::default()
            };
            return vec![Action::Words {
                text: String::new(),
                done: false,
            }];
        }
        self.words_by = None;
        self.utterance.voiced |= self.voice
            || self
                .voice_ended
                .is_some_and(|at| now.duration_since(at) < WORDS_AFTER_A_VOICE);
        self.hears_dosi(now);
        let text = self.utterance.own();
        let resumed = !text.is_empty();
        let mut actions = vec![Action::Words { text, done: false }];
        if resumed {
            actions.extend(self.hold_unheard(now));
        }
        if self.speaks()
            && !self.utterance.interrupted
            && self.utterance.voiced
            && judge(&self.utterance.text(), &self.utterance.dosis()) == Verdict::Interrupt
        {
            self.utterance.interrupted = true;
            actions.extend(self.interrupt());
        }
        // A sentence of the answer that waits behind the line would go with it.
        if self.line.queued
            && self.utterance.voiced
            && self.answer.as_ref().is_none_or(|answer| answer.given == 0)
            && (!self.line.sounds
                || judge(&self.utterance.text(), &self.utterance.dosis()) == Verdict::Interrupt)
        {
            actions.extend(self.stop_line(now));
        }
        actions
    }

    fn hears_dosi(&mut self, now: Instant) {
        let utterance = &mut self.utterance;
        if let Some(answer) = self.answer.as_ref() {
            for id in &answer.sounding {
                if utterance.over.contains(id) {
                    continue;
                }
                utterance.over.push(*id);
                // The recognizer writes a name that the voice spells.
                for form in [answer.script.said(*id), answer.script.written(*id)] {
                    utterance.said.push('\n');
                    utterance.said.push_str(form.unwrap_or_default());
                }
            }
        }
        let speaks = self
            .answer
            .as_ref()
            .is_some_and(|answer| !answer.sounding.is_empty());
        let recent = |at: &Instant, echo: Duration| now.duration_since(*at) < echo;
        if let Some((sentence, at)) = self.said_last.as_ref()
            && recent(at, ECHO_AFTER)
            && utterance.last != Some(*at)
        {
            utterance.last = Some(*at);
            let said = if speaks {
                &mut utterance.said
            } else {
                &mut utterance.said_before
            };
            said.push('\n');
            said.push_str(sentence);
        }
        if let Some((line, at)) = self.filled.as_ref()
            && recent(at, FILL_ECHO)
            && utterance.line != Some(*at)
        {
            utterance.line = Some(*at);
            let said = if speaks {
                &mut utterance.said
            } else {
                &mut utterance.said_before
            };
            said.push('\n');
            said.push_str(line);
        }
    }

    pub(super) fn ending(&self) -> Ending {
        ending(&self.utterance.own())
    }

    fn hold_unheard(&mut self, now: Instant) -> Vec<Action> {
        if self.unheard
            && let Some(answer) = &mut self.answer
            && answer.given > 0
            && answer.sounding.is_empty()
        {
            answer.waiting = answer.script.reschedule(&mut self.next_sentence);
            answer.given = 0;
            return self.stop_line(now);
        }
        Vec::new()
    }

    pub(crate) fn voice(&mut self, speaks: bool, now: Instant) -> Vec<Action> {
        self.voice = speaks;
        if !speaks {
            self.voice_ended = Some(now);
            if self.unheard && self.utterance.own().is_empty() {
                self.words_by = Some(now + WORDS_AFTER_A_VOICE);
            }
        } else if self.utterance.is_dosis_voice() {
            self.utterance.dosis_words = words(&self.utterance.text());
        }
        if speaks {
            self.full_at = None;
            self.words_by = Some(now + WORDS_AFTER_VOICE);
            let held = self.hold_unheard(now);
            if !held.is_empty() {
                return held;
            }
            if self.phase == Phase::Thinking
                && self.line.queued
                && self.answer.as_ref().is_none_or(|a| a.given == 0)
            {
                return self.stop_line(now);
            }
            if (self.speaks() || self.line.sounds) && !self.low {
                self.low = true;
                return vec![Action::Low(true)];
            }
        } else if self.low {
            self.full_at = Some(now + LOW_AFTER_NOISE);
        }
        Vec::new()
    }

    pub(crate) fn utterance_end(&mut self, now: Instant) -> Vec<Action> {
        self.hears_dosi(now);
        let utterance = std::mem::take(&mut self.utterance);
        let heard = utterance.text();
        if !heard.is_empty() {
            self.ended_through = self.ended_through.max(utterance.through);
        }
        let text = utterance.own();
        if text.is_empty() || utterance.is_dosis_voice() {
            return self.no_words();
        }
        let over_voice = self.speaks() && !utterance.interrupted;
        let verdict = over_voice.then(|| judge(&heard, &utterance.dosis()));
        if let Some(actions) = self.obey(&text) {
            return actions;
        }
        let mut actions = Vec::new();
        let mut continues = false;
        if let Some(verdict) = verdict {
            match verdict {
                _ if self.asks() => actions.extend(self.interrupt()),
                Verdict::Acknowledgement | Verdict::Echo => return self.no_words(),
                Verdict::Unclear | Verdict::Interrupt => actions.extend(self.interrupt()),
            }
        } else if self.unheard {
            if judge(&text, "") == Verdict::Acknowledgement {
                return self.no_words();
            }
            actions.extend(self.take_back());
            continues = true;
        }
        if let Some(answer) = self.answer.as_mut() {
            answer.asks = false;
        }
        actions.extend(self.full());
        actions.push(Action::Send {
            text: text.clone(),
            heard: self.heard.take(),
            continues,
            told: std::mem::take(&mut self.told),
        });
        self.unsent = None;
        self.quiet_until = self
            .voice_ended
            .map(|ended| ended + SOUND_AFTER)
            .filter(|until| *until > now);
        actions.push(Action::Words { text, done: true });
        self.unheard = self.unheard || self.answer.is_none();
        if self.phase != Phase::Thinking {
            self.phase = Phase::Thinking;
            actions.push(Action::Show(Phase::Thinking));
        } else if !continues {
            return actions;
        }
        self.wait = Some(Wait::for_words(now));
        actions
    }

    fn no_words(&mut self) -> Vec<Action> {
        let mut actions = self.full();
        actions.push(Action::Words {
            text: String::new(),
            done: true,
        });
        actions.extend(self.give());
        actions
    }

    fn obey(&mut self, text: &str) -> Option<Vec<Action>> {
        let command = command(text)?;
        self.quiet_until = None;
        self.unsent = None;
        let mut actions = match command {
            Command::End => {
                let mut actions = Vec::new();
                if self.answer.take().is_some_and(|answer| answer.has_sound()) {
                    actions.push(self.hush());
                }
                actions.extend(self.listen());
                actions.push(Action::Bye);
                actions
            }
            Command::Repeat => self.repeat()?,
            Command::Stop | Command::Wait if self.asks() => return None,
            Command::Stop => {
                let mut actions = self.interrupt();
                actions.extend(self.take_back());
                actions
            }
            Command::Wait => {
                let mut actions = if self.speaks() {
                    self.interrupt()
                } else {
                    Vec::new()
                };
                actions.extend(self.no_words());
                return Some(actions);
            }
        };
        actions.push(Action::Words {
            text: String::new(),
            done: true,
        });
        Some(actions)
    }

    fn repeat(&mut self) -> Option<Vec<Action>> {
        let mut actions = self.full();
        if self
            .answer
            .as_ref()
            .is_some_and(|answer| !answer.script.is_empty())
        {
            actions.push(self.hush());
        } else {
            if self.answer.is_some() {
                return None;
            }
            self.answer = Some(Answer {
                script: self.last.clone()?,
                ended: true,
                again: true,
                ..Answer::default()
            });
        }
        let answer = self.answer.as_mut()?;
        answer.waiting = answer.script.again();
        answer.given = 0;
        answer.sounding.clear();
        actions.extend(self.give());
        Some(actions)
    }

    fn tell(&mut self, line: &str, now: Instant) -> Action {
        self.line.queued = true;
        self.filled = Some((line.to_owned(), now));
        Action::Fill {
            text: line.to_owned(),
        }
    }

    pub(crate) fn news(&mut self, line: &str, now: Instant) {
        self.news.retain(|(known, _)| known != line);
        if self.news.len() == MOST_NEWS {
            self.news.pop_front();
        }
        self.news.push_back((line.to_owned(), now));
        self.news_at.get_or_insert(now + NEWS_AFTER);
    }

    fn tell_news(&mut self, now: Instant) -> Option<Action> {
        self.news
            .retain(|(_, since)| now.duration_since(*since) < NEWS_LIFE);
        let quiet = self.phase == Phase::Listening
            && !self.line.queued
            && self.answer.is_none()
            && !self.voice
            && self.words_by.is_none()
            && self.utterance.text().is_empty();
        let news = quiet.then(|| self.news.pop_front()).flatten();
        let again = if news.is_some() { NEWS_GAP } else { NEWS_AFTER };
        self.news_at = (!self.news.is_empty()).then_some(now + again);
        let (line, since) = news?;
        if self.told.len() == MOST_NEWS {
            self.told.remove(0);
        }
        self.told.push(line.clone());
        self.line.news = Some((line.clone(), since));
        Some(self.tell(&line, now))
    }

    /// The person did not hear news that they spoke over, so it comes again and Dosi does not learn
    /// of it yet.
    fn stop_line(&mut self, now: Instant) -> Vec<Action> {
        if let Some(news) = self.line.news.take() {
            self.told.retain(|told| *told != news.0);
            self.news.push_front(news);
            self.news.truncate(MOST_NEWS);
            self.news_at = Some(now + NEWS_GAP);
        }
        let mut actions = vec![self.hush()];
        actions.extend(self.full());
        actions
    }

    fn hush(&mut self) -> Action {
        self.pulse = None;
        if self.line.queued && !self.line.sounds {
            self.filled = None;
        }
        self.line = OwnLine::default();
        Action::Hush
    }

    pub(crate) fn sent(&mut self, turn: &str) {
        if self.awaited.len() == CUT_MEMORY {
            self.awaited.pop_front();
        }
        self.awaited.push_back(turn.to_owned());
    }

    pub(super) fn accepted(&self) -> Option<Action> {
        self.quiet_until
            .is_none()
            .then_some(Action::Cue(Cue::Heard))
    }

    fn not_sent(&mut self) -> Vec<Action> {
        if !self.awaited.is_empty() || self.answer.is_some() {
            return Vec::new();
        }
        let mut actions = self.listen();
        if self.line.queued && !self.line.sounds && self.line.news.is_none() {
            actions.push(self.hush());
        }
        actions
    }

    /// The person's words did not go to Dosi. The line tells it when the person is done speaking.
    pub(crate) fn unsent(&mut self, line: &str, now: Instant) -> Vec<Action> {
        let mut actions = self.not_sent();
        if self.quiet_until.is_some() {
            self.unsent = Some(line.to_owned());
        } else {
            actions.push(self.tell(line, now));
        }
        actions
    }

    /// The first sound of the talk after the person's words: the cue that they went, or the line
    /// that they did not.
    fn sound_after_words(&mut self, now: Instant) -> Vec<Action> {
        if self.voice || self.words_by.is_some() || !self.utterance.own().is_empty() {
            self.quiet_until = Some(now + SETTLE_AFTER);
            return Vec::new();
        }
        self.quiet_until = None;
        let first = self
            .unsent
            .take()
            .map_or(Action::Cue(Cue::Heard), |line| self.tell(&line, now));
        let mut actions = vec![first];
        actions.extend(self.give());
        actions
    }

    pub(crate) fn answer_text(
        &mut self,
        turn: &str,
        message: &str,
        more: &str,
        now: Instant,
    ) -> Vec<Action> {
        if self.is_cut(turn) {
            return Vec::new();
        }
        let answer = self.answer_for(turn);
        answer.step = None;
        let mut lines = Vec::new();
        if answer.message.as_deref() != Some(message) {
            if answer.message.is_some() {
                lines.extend(answer.spoken.end());
            }
            answer.message = Some(message.to_owned());
        }
        lines.extend(answer.spoken.feed(more));
        self.settle_at = Some(now + SETTLE_AFTER);
        self.whole_at = self.whole_at.map(|_| now + WHOLE_AFTER);
        self.queue(lines);
        self.give()
    }

    pub(crate) fn answer_text_end(&mut self, turn: &str, message: &str) -> Vec<Action> {
        let whole = self.answer.as_ref().is_some_and(|answer| {
            answer.turn.as_deref() == Some(turn) && answer.message.as_deref() == Some(message)
        });
        if whole { self.last_words() } else { Vec::new() }
    }

    pub(crate) fn answer_step(
        &mut self,
        turn: &str,
        id: &str,
        line: &str,
        now: Instant,
    ) -> Vec<Action> {
        let ours = self
            .answer
            .as_ref()
            .is_some_and(|answer| answer.turn.as_deref() == Some(turn));
        if self.is_cut(turn) || (!ours && self.awaits() != Some(turn)) {
            return Vec::new();
        }
        let step = Progress {
            id: id.to_owned(),
            line: line.to_owned(),
        };
        if let Some(answer) = self.answer.as_mut().filter(|_| ours) {
            self.whole_at = Some(now + WHOLE_AFTER);
            if answer.has_sound() || self.wait.is_none() {
                answer.step = Some(step);
                return Vec::new();
            }
        }
        self.progress(step, now);
        Vec::new()
    }

    fn progress(&mut self, step: Progress, now: Instant) {
        let Some(wait) = self.wait.as_mut() else {
            return;
        };
        if wait.announced || wait.step.is_some() {
            return;
        }
        let earliest = self.filled.as_ref().map_or(now, |(_, at)| *at + FILL_GAP);
        let due = earliest.max(now + STEP_SETTLES);
        // Short, overlapping tool calls must not keep postponing the first sound.
        if wait.next.is_some_and(|next| next < due) {
            return;
        }
        wait.next = Some(due);
        wait.step = Some(step);
    }

    pub(crate) fn step_ended(&mut self, id: &str) -> Vec<Action> {
        if let Some(answer) = self.answer.as_mut() {
            answer.step.take_if(|step| step.id == id);
        }
        if let Some(wait) = self.wait.as_mut()
            && wait.step.take_if(|step| step.id == id).is_some()
        {
            wait.next = Some(wait.since + FILL_AFTER);
        }
        if self.line.step_id.as_deref() == Some(id) && !self.line.sounds {
            if let Some(wait) = self.wait.as_mut() {
                wait.announced = false;
                wait.next = Some(wait.since + FILL_AFTER);
            }
            return vec![self.hush()];
        }
        Vec::new()
    }

    pub(crate) fn answer_question(&mut self, turn: &str, text: &str) -> Vec<Action> {
        if self.is_cut(turn) {
            return Vec::new();
        }
        let answer = self.answer_for(turn);
        let mut lines = answer.spoken.end();
        answer.message = None;
        lines.extend(answer.spoken.feed(text));
        lines.extend(answer.spoken.end());
        answer.asks = true;
        self.settle_at = None;
        self.queue(lines);
        self.give()
    }

    pub(crate) fn answer_ended(&mut self, turn: &str, now: Instant) -> Vec<Action> {
        self.awaited.retain(|awaited| awaited != turn);
        if self.is_cut(turn) {
            return Vec::new();
        }
        let Some(answer) = self
            .answer
            .as_mut()
            .filter(|answer| answer.turn.as_deref() == Some(turn))
        else {
            return self.not_sent();
        };
        let mut lines = answer.spoken.end();
        if lines.is_empty() && answer.script.is_empty() && answer.message.is_some() {
            lines.push(Line {
                written: IN_THE_CHAT.to_owned(),
                said: IN_THE_CHAT.to_owned(),
            });
        }
        answer.ended = true;
        self.settle_at = None;
        self.queue(lines);
        let mut actions = self.give();
        actions.extend(self.finish_if_done(now));
        actions
    }

    pub(crate) fn answer_stopped(&mut self, turn: &str, now: Instant) -> Vec<Action> {
        self.awaited.retain(|awaited| awaited != turn);
        if self.is_cut(turn) {
            return Vec::new();
        }
        let ours = self
            .answer
            .as_ref()
            .is_some_and(|answer| answer.turn.as_deref() == Some(turn));
        if !ours {
            return self.not_sent();
        }
        self.answer = None;
        let mut actions = vec![self.hush()];
        actions.extend(self.rest(now));
        actions
    }

    pub(crate) fn sound_started(&mut self, sentence: u64) -> Vec<Action> {
        if sentence == LINE {
            self.line.sounds = self.line.queued;
            if self.line.sounds
                && let Some(wait) = &mut self.wait
                && wait.unreachable == 0
            {
                wait.next = None;
            }
            return Vec::new();
        }
        let Some(answer) = self.answer.as_mut() else {
            return Vec::new();
        };
        if !answer.script.holds(sentence) || answer.sounding.contains(&sentence) {
            return Vec::new();
        }
        answer.sounding.push_back(sentence);
        let caption = (answer.sounding.len() == 1)
            .then(|| answer.script.written(sentence).map(str::to_owned))
            .flatten();
        let mut actions = Vec::new();
        self.wait = None;
        self.unheard = false;
        if self.phase != Phase::Speaking {
            self.phase = Phase::Speaking;
            actions.push(Action::Show(Phase::Speaking));
        }
        actions.extend(caption.map(Action::Saying));
        actions
    }

    pub(crate) fn played(&mut self, sentence: u64, now: Instant) -> Vec<Action> {
        if self.pulse == Some(sentence) || sentence == LINE {
            if sentence == LINE {
                self.line = OwnLine::default();
            } else {
                self.pulse = None;
            }
            // Check that the computer is still reachable before repeating.
            if let Some(wait) = &mut self.wait {
                wait.next.get_or_insert(now);
            }
            return Vec::new();
        }
        let Some(answer) = self.answer.as_mut() else {
            return Vec::new();
        };
        if !answer.script.holds(sentence) {
            return Vec::new();
        }
        answer.script.played(sentence);
        let forms = [
            answer.script.said(sentence),
            answer.script.written(sentence),
        ];
        self.said_last = Some((
            forms.into_iter().flatten().collect::<Vec<_>>().join("\n"),
            now,
        ));
        self.out(sentence, now)
    }

    pub(crate) fn failed(&mut self, sentence: u64, now: Instant) -> Vec<Action> {
        if sentence == LINE {
            return self.played(sentence, now);
        }
        let Some(answer) = self.answer.as_mut() else {
            return Vec::new();
        };
        if !answer.script.remove(sentence) {
            return Vec::new();
        }
        self.out(sentence, now)
    }

    fn out(&mut self, sentence: u64, now: Instant) -> Vec<Action> {
        let mut actions = Vec::new();
        if let Some(answer) = self.answer.as_mut() {
            answer.given = answer.given.saturating_sub(1);
            let front = answer.sounding.front().copied();
            answer.sounding.retain(|id| *id != sentence);
            if let Some(next) = answer.sounding.front().filter(|next| Some(**next) != front)
                && let Some(text) = answer.script.written(*next)
            {
                actions.push(Action::Saying(text.to_owned()));
            }
        }
        actions.extend(self.give());
        actions.extend(self.finish_if_done(now));
        if self.phase == Phase::Speaking && !self.speaks() {
            self.quiet_at = Some(now + QUIET_AFTER);
        }
        actions
    }

    pub(crate) fn tick(&mut self, reached: bool, now: Instant) -> Vec<Action> {
        let mut actions = Vec::new();
        if self.settle_at.is_some_and(|at| now >= at) {
            self.settle_at = None;
            if let Some(answer) = self.answer.as_mut() {
                let lines = answer.spoken.settle();
                self.queue(lines);
                actions.extend(self.give());
            }
        }
        if self.whole_at.is_some_and(|at| now >= at) {
            actions.extend(self.last_words());
        }
        if self.quiet_at.is_some_and(|at| now >= at) {
            self.quiet_at = None;
            if self.phase == Phase::Speaking && !self.speaks() {
                match self.answer.as_ref().map(|answer| answer.asks) {
                    Some(true) => actions.extend(self.listen()),
                    Some(false) => {
                        self.phase = Phase::Thinking;
                        actions.push(Action::Show(Phase::Thinking));
                        self.wait = Some(Wait::for_words(now));
                        if let Some(step) =
                            self.answer.as_mut().and_then(|answer| answer.step.take())
                        {
                            self.progress(step, now);
                        }
                    }
                    None => {}
                }
            }
        }
        if self.full_at.is_some_and(|at| now >= at) {
            self.full_at = None;
            if self.utterance.text().is_empty() {
                actions.extend(self.full());
            }
        }
        if self.words_by.is_some_and(|at| now >= at) {
            self.words_by = None;
            actions.extend(self.give());
        }
        if self.news_at.is_some_and(|at| now >= at) {
            actions.extend(self.tell_news(now));
        }
        if self.quiet_until.is_some_and(|at| now >= at) {
            actions.extend(self.sound_after_words(now));
        }
        actions.extend(self.fill(reached, now));
        actions
    }

    fn busy(&self) -> bool {
        self.quiet_until.is_some()
            || self.line.sounds
            || self.voice
            || self.words_by.is_some()
            || !self.utterance.own().is_empty()
    }

    fn fill(&mut self, reached: bool, now: Instant) -> Option<Action> {
        let busy = self.wait.is_some() && self.busy();
        let wait = self.wait.as_mut()?;
        // Playback controls repetition, not the next reachability check.
        wait.check = now + UNREACHED_AFTER;
        if reached && wait.unreachable > 0 {
            wait.unreachable = 0;
            wait.next = Some(now);
        } else if !reached && wait.unreachable == 0 {
            wait.next.get_or_insert(wait.since + UNREACHED_AFTER);
        }
        if now < wait.next? {
            return None;
        }
        if self.phase != Phase::Thinking {
            self.wait = None;
            return None;
        }
        if busy {
            wait.next = Some(now + FILL_GAP);
            return None;
        }
        if self.line.queued || self.answer.as_ref().is_some_and(Answer::has_sound) {
            wait.next = None;
            return None;
        }
        if !reached {
            if now < wait.since + UNREACHED_AFTER {
                wait.next = Some(wait.since + UNREACHED_AFTER);
                return None;
            }
            let line = UNREACHED[usize::from(wait.unreachable > 0)];
            wait.unreachable += 1;
            wait.next = Some(now + still_again(wait.unreachable));
            return Some(self.tell(line, now));
        }
        wait.next = None;
        let text = if let Some(step) = wait.step.take() {
            self.line.step_id = Some(step.id);
            step.line
        } else if !wait.announced && self.answer.as_ref().is_none_or(|a| a.message.is_none()) {
            self.fillers.take().to_owned()
        } else {
            return None;
        };
        wait.announced = true;
        wait.next = Some(now + SOUND_AFTER);
        Some(self.tell(&text, now))
    }

    /// Schedule at most one pulse. Only playback of that pulse can request another.
    pub(super) fn feedback(&mut self, reached: bool, actions: &mut Vec<Action>) {
        let waiting = reached
            && self.wait.as_ref().is_some_and(|wait| wait.next.is_none())
            && self.phase == Phase::Thinking
            && !self.busy();
        if !waiting && let Some(id) = self.pulse.take() {
            actions.insert(0, Action::StopPulse(id));
        } else if waiting && self.pulse.is_none() {
            let sentence = self.next_sentence;
            self.next_sentence += 1;
            self.pulse = Some(sentence);
            actions.push(Action::Pulse(sentence));
        }
    }

    fn full(&mut self) -> Vec<Action> {
        self.full_at = None;
        if std::mem::take(&mut self.low) {
            vec![Action::Low(false)]
        } else {
            Vec::new()
        }
    }

    fn listen(&mut self) -> Vec<Action> {
        self.settle_at = None;
        self.quiet_at = None;
        self.wait = None;
        self.unheard = false;
        let mut actions = self.full();
        if self.phase != Phase::Listening {
            self.phase = Phase::Listening;
            actions.push(Action::Show(Phase::Listening));
        }
        actions
    }

    fn interrupt(&mut self) -> Vec<Action> {
        self.quiet_until = None;
        self.unsent = None;
        let mut actions = vec![self.hush()];
        if let Some(answer) = self.answer.take()
            && !answer.asks
        {
            if !answer.script.is_empty() && !answer.again {
                self.heard = Some(answer.script.heard());
            }
            if let Some(turn) = answer.turn {
                if !answer.ended {
                    actions.push(Action::Cut { turn: turn.clone() });
                }
                self.forget(turn);
            }
            if !answer.script.is_empty() {
                self.last = Some(answer.script);
            }
        }
        self.low = false;
        actions.extend(self.listen());
        actions
    }

    fn take_back(&mut self) -> Vec<Action> {
        let mut actions = Vec::new();
        if self.answer.take().is_some_and(|answer| answer.given > 0) || self.line.queued {
            actions.push(self.hush());
        }
        for turn in std::mem::take(&mut self.awaited) {
            if !self.is_cut(&turn) {
                actions.push(Action::Cut { turn: turn.clone() });
                self.forget(turn);
            }
        }
        self.settle_at = None;
        self.quiet_at = None;
        actions
    }

    fn forget(&mut self, turn: String) {
        if self.cut.len() == CUT_MEMORY {
            self.cut.pop_front();
        }
        self.cut.push_back(turn);
    }

    fn is_cut(&self, turn: &str) -> bool {
        self.cut.iter().any(|cut| cut == turn)
    }

    fn speaks(&self) -> bool {
        self.phase == Phase::Speaking && self.answer.as_ref().is_some_and(Answer::has_sound)
    }

    fn asks(&self) -> bool {
        self.answer.as_ref().is_some_and(|answer| answer.asks)
    }

    fn answer_for(&mut self, turn: &str) -> &mut Answer {
        let answer = self.answer.get_or_insert_with(Answer::default);
        if answer.turn.as_deref() != Some(turn) {
            answer.turn = Some(turn.to_owned());
            answer.message = None;
            answer.spoken = Spoken::default();
            answer.asks = false;
            answer.ended = false;
            answer.again = false;
        }
        answer
    }

    fn last_words(&mut self) -> Vec<Action> {
        self.whole_at = None;
        let Some(answer) = self.answer.as_mut() else {
            return Vec::new();
        };
        let lines = answer.spoken.end();
        self.settle_at = None;
        self.queue(lines);
        self.give()
    }

    fn queue(&mut self, lines: Vec<Line>) {
        for line in lines {
            let id = self.next_sentence;
            self.next_sentence += 1;
            if let Some(answer) = self.answer.as_mut() {
                answer.script.add(id, &line.written, &line.said);
                answer.waiting.push_back((id, line.said));
            }
        }
    }

    fn holds(&self) -> bool {
        self.quiet_until.is_some()
            || self.unheard
                && (self.voice || self.words_by.is_some() || !self.utterance.own().is_empty())
    }

    fn give(&mut self) -> Vec<Action> {
        let mut actions = Vec::new();
        if self.holds() {
            return actions;
        }
        // Never put a waiting phrase that has not started in front of a real answer.
        if self.line.queued
            && !self.line.sounds
            && self.line.news.is_none()
            && self
                .answer
                .as_ref()
                .is_some_and(|answer| answer.given == 0 && !answer.waiting.is_empty())
        {
            actions.push(self.hush());
            if let Some(wait) = &mut self.wait {
                wait.next = None;
            }
        }
        if let Some(answer) = self.answer.as_mut() {
            while answer.given < AHEAD
                && let Some((sentence, text)) = answer.waiting.pop_front()
            {
                answer.given += 1;
                actions.push(Action::Say { sentence, text });
            }
        }
        actions
    }

    fn finish_if_done(&mut self, now: Instant) -> Vec<Action> {
        let done = self
            .answer
            .as_ref()
            .is_some_and(|answer| answer.ended && answer.given == 0 && answer.waiting.is_empty());
        if !done {
            return Vec::new();
        }
        if let Some(answer) = self.answer.take()
            && !answer.script.is_empty()
        {
            if answer.again {
                self.heard = None;
            }
            self.last = Some(answer.script);
        }
        self.rest(now)
    }

    fn rest(&mut self, now: Instant) -> Vec<Action> {
        if self.awaited.is_empty() {
            return self.listen();
        }
        self.settle_at = None;
        self.quiet_at = None;
        self.unheard = true;
        self.wait = Some(Wait::for_words(now));
        let mut actions = self.full();
        if self.phase != Phase::Thinking {
            self.phase = Phase::Thinking;
            actions.push(Action::Show(Phase::Thinking));
        }
        actions
    }
}

#[cfg(test)]
mod tests;
