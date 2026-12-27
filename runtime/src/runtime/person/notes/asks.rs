//! What the person asks agents from a note. A question stays here with its words until its answer is on the note,
//! or the person puts it away. So the answer also comes when the connection broke, the notes were closed or the app
//! ended meanwhile.

mod steps;

use std::{path::PathBuf, time::Duration};

use notes::{Asked, MOST_FRAME_BYTES, Outcome, Question, ToView};
use serde::{Deserialize, Serialize};
use tokio::time::Instant;
use tokio_util::sync::DropGuard;
use uuid::Uuid;

use super::targets::chat_of;
use crate::runtime::{Client, Lease, Origin, Runtime, pipes::retry_wait};
use crate::{
    Error,
    network::{STABLE_CONNECTION, WAY},
    saver::{Saver, read_json},
    text::{Text, language},
};

const MOST_ASKS: usize = 16;
/// Each question came in one frame.
const MOST_BYTES: usize = 2 * MOST_ASKS * MOST_FRAME_BYTES;

/// The questions from the notebook that is open, kept beside it for the next run.
#[derive(Default, Serialize, Deserialize)]
pub(in crate::runtime) struct Asks {
    open: Vec<Ask>,
    /// Whom the person asked last.
    pub(super) last: Option<String>,
    #[serde(skip)]
    file: Option<Saver>,
}

#[derive(Serialize, Deserialize)]
struct Ask {
    question: Question,
    name: String,
    /// What the chat of an agent knows the words by. They go out again under this name and to the same conversation,
    /// so they arrive once and nowhere else.
    words: String,
    /// That conversation, as soon as the words are on their way there.
    conversation: Option<String>,
    step: Step,
    /// What came of it.
    outcome: Outcome,
    /// What it needs while it goes on. One that rests before anything came of it waits for the person.
    #[serde(skip)]
    going: Option<Going>,
}

/// What a question waits for.
#[derive(Clone, Serialize, Deserialize)]
enum Step {
    /// The words have to get to the agent.
    Words,
    /// The agent has them. Its answer can take as long as it needs.
    Answer,
    /// Dosi answers in this turn.
    Turn(String),
    /// The answer is here, but not what the agent showed for it.
    Drawing { text: String, keys: Vec<String> },
    /// The person needs no answer any more, and the chat has to hear so. The pages hear no more of it.
    LetGo,
}

/// What a question needs until it ends.
struct Going {
    lease: Lease,
    /// What runs for it now, and ends with this.
    work: Option<DropGuard>,
    /// The next try waits until `from`. Words that did not reach the agent by `until` stay here, and pictures
    /// that did not come until then stay away.
    from: Instant,
    until: Instant,
    failures: u32,
}

impl Asks {
    /// Each goes on where it was in the last run. Words that did not reach their agent then wait for the person.
    pub(super) fn load(file: Option<PathBuf>) -> Self {
        let kept = file
            .as_deref()
            .and_then(|file| read_json(file, MOST_BYTES).ok());
        let mut asks: Self = kept.unwrap_or_default();
        for ask in &mut asks.open {
            let goes_on = ask.outcome == Outcome::Working && !matches!(ask.step, Step::Words);
            ask.going = goes_on.then(Going::begin);
        }
        asks.file = file.map(|file| Saver::file(file, "the questions from the notes"));
        asks
    }

    fn save(&self) {
        if let (Some(file), Ok(asks)) = (&self.file, serde_json::to_vec(self)) {
            file.save(asks);
        }
    }

    pub(in crate::runtime) async fn saved(&self) {
        if let Some(file) = &self.file {
            file.saved().await;
        }
    }

    fn find(&mut self, id: &str) -> Option<&mut Ask> {
        self.open.iter_mut().find(|ask| ask.question.id == id)
    }

    fn going(&mut self, id: &str) -> Option<&mut Going> {
        self.find(id)?.going.as_mut()
    }

    fn take(&mut self, id: &str) -> Option<Ask> {
        let at = self.open.iter().position(|ask| ask.question.id == id)?;
        Some(self.open.remove(at))
    }

    /// When to look at them again. A connection that comes is a change, and so is a canvas.
    pub(in crate::runtime) fn due(&self) -> Option<Instant> {
        let now = Instant::now();
        let waiting = self.open.iter().filter_map(Ask::waiting);
        let times = waiting.flat_map(|going| [going.from, going.until]);
        times.filter(|at| *at > now).min()
    }
}

impl Ask {
    fn new(question: Question) -> Self {
        Self {
            question,
            name: String::new(),
            words: Uuid::now_v7().to_string(),
            conversation: None,
            step: Step::Words,
            outcome: Outcome::Working,
            going: None,
        }
    }

    /// What the pages hear.
    fn state(&self) -> Outcome {
        match &self.outcome {
            Outcome::Working if self.going.is_none() => failed(&text!(
                "Kodosi could not reach {name}. Try again.",
                name = &self.name
            )),
            outcome => outcome.clone(),
        }
    }

    /// What it needs, unless something runs for it already or Dosi works on it.
    fn waiting(&self) -> Option<&Going> {
        let going = self.going.as_ref().filter(|going| going.work.is_none());
        going.filter(|_| !matches!(self.step, Step::Turn(_)))
    }

    /// Whether it can go on or end now. The next try can wait, but the end cannot.
    fn is_due(&self, now: Instant) -> bool {
        let late = |going: &Going| going.until <= now && !matches!(self.step, Step::Answer);
        let waiting = self.waiting();
        waiting.is_some_and(|going| going.from <= now || late(going))
    }
}

impl Going {
    fn begin() -> Self {
        let now = Instant::now();
        Self {
            lease: Lease(Client::new(Origin::Command)),
            work: None,
            from: now,
            until: now + WAY,
            failures: 0,
        }
    }

    fn go_on(&mut self, within: Duration) {
        let now = Instant::now();
        (self.work, self.from, self.until) = (None, now, now + within);
        self.failures = 0;
    }

    /// The next try waits a little longer each time, until a connection held.
    fn try_again(&mut self) {
        let held = self.from.elapsed() >= STABLE_CONNECTION;
        self.failures = if held { 0 } else { self.failures + 1 };
        self.from = Instant::now() + retry_wait(self.failures);
    }
}

impl Runtime {
    pub(super) fn tell_asks(&self) {
        if let Some(notebook) = self.notes.state() {
            let asks = self.asks.open.iter();
            let asks = asks.filter(|ask| !matches!(ask.step, Step::LetGo));
            let asks = asks.map(|ask| Asked {
                id: ask.question.id.clone(),
                leaf: ask.question.leaf.clone(),
                session: chat_of(&ask.question.target).map(|(session, ..)| session.to_string()),
                name: ask.name.clone(),
                state: ask.state(),
            });
            let asks = asks.collect();
            self.notes.tell(notebook, ToView::Asks { asks });
        }
    }

    fn asks_changed(&self) {
        self.tell_asks();
        self.asks.save();
    }

    pub(super) fn ask_from_note(&mut self, question: Question) {
        let id = question.id.clone();
        if self.asks.find(&id).is_none() {
            // The oldest one that is over makes room.
            let over = self.asks.open.iter().position(|ask| ask.going.is_none());
            if let Some(over) = over.filter(|_| self.asks.open.len() >= MOST_ASKS) {
                let over = self.asks.open.remove(over);
                self.let_go(over);
            }
            self.asks.open.push(Ask::new(question));
            self.begin_asking(&id);
        }
    }

    /// Goes on with a question that nobody answered, or asks somebody else.
    pub(super) fn ask_again(&mut self, id: &str, target: &str) {
        let Some(ask) = self.asks.find(id).filter(|ask| ask.going.is_none()) else {
            return;
        };
        if ask.question.target != target {
            let mut question = ask.question.clone();
            target.clone_into(&mut question.target);
            let before = std::mem::replace(ask, Ask::new(question));
            self.let_go(before);
        }
        self.begin_asking(id);
    }

    /// The person needs it no more.
    pub(super) fn ask_done(&mut self, id: &str) {
        if let Some(done) = self.asks.take(id) {
            self.let_go(done);
            self.asks_changed();
        }
    }

    fn begin_asking(&mut self, id: &str) {
        let going = self.asks.open.iter().filter(|ask| ask.going.is_some());
        let busy = going.count() >= MOST_ASKS;
        let Some(ask) = self.asks.find(id) else {
            return;
        };
        if let Some(target) = self.note_targets.find(&ask.question.target) {
            ask.name.clone_from(&target.name);
        }
        // A missing name means the target was absent from the list.
        if ask.name.is_empty() {
            ask.outcome = failed(&Error::NotFound.text());
        } else if busy {
            ask.outcome = failed(&Error::Busy.text());
        } else {
            (ask.going, ask.outcome) = (Some(Going::begin()), Outcome::Working);
        }
        self.asks.last = Some(ask.question.target.clone());
        self.asks_changed();
    }

    /// Words that the agent does not have yet come back, and what it does for them alone stops.
    fn let_go(&mut self, mut ask: Ask) {
        match &ask.step {
            // They did not leave yet.
            Step::Words if ask.conversation.is_none() => {}
            // A chat can have them, and has to hear that. Another agent can get the question under its own name.
            Step::Words | Step::Answer => {
                ask.question.id.clone_from(&ask.words);
                (ask.step, ask.outcome) = (Step::LetGo, Outcome::Working);
                ask.going.get_or_insert_with(Going::begin).go_on(WAY);
                self.asks.open.push(ask);
            }
            Step::Turn(turn) => {
                if let Err(error) = self.dosi.let_go(turn) {
                    tracing::debug!(%error, "a question from a note was not taken back");
                }
            }
            Step::Drawing { .. } | Step::LetGo => {}
        }
    }

    /// Somebody signed in or out. What ran before brings its result to nobody now.
    pub(in crate::runtime) fn resume_asks(&mut self) {
        let going = self.asks.open.iter_mut();
        for going in going.filter_map(|ask| ask.going.as_mut()) {
            going.go_on(WAY);
        }
    }

    /// The agent answered or refused the words, so another try needs new ones.
    fn ask_over(&mut self, id: &str, outcome: Outcome) {
        if let Some(ask) = self.asks.find(id) {
            let words = Uuid::now_v7().to_string();
            (ask.step, ask.words, ask.conversation) = (Step::Words, words, None);
            (ask.going, ask.outcome) = (None, outcome);
        }
        self.asks_changed();
    }
}

/// Only this device shows it.
fn failed(why: &Text) -> Outcome {
    Outcome::Failed {
        why: why.in_language(language()),
    }
}
