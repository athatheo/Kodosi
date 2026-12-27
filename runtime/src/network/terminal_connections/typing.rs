//! What this device types into a session of another computer, until the session has it.

use std::{collections::VecDeque, time::Duration};

use bytes::{Buf as _, Bytes, BytesMut};
use tokio::sync::{oneshot, watch};
use uuid::Uuid;

use super::RECONNECT_WAIT;
use crate::{
    network::{Moment, Result, invalid},
    terminal::TERMINAL_INPUT_MAX_BYTES,
};

const MOST_UNCONFIRMED: u64 = 64 * 1024;
const MOST_AT_ONCE: usize = 64 * 1024;
/// Who does not type for this time begins a new line.
const PAUSE: Duration = Duration::from_secs(1);

/// Whether words that were typed then do not go in any more.
pub(crate) fn is_too_old(typed: Moment) -> bool {
    Moment::now().since(typed) >= RECONNECT_WAIT
}

/// One line of typing for each view. Every connection to the session carries it on from where the
/// session has it, so a lost connection loses no words and repeats none. Words that cannot go yet
/// wait here too, and nowhere else, so all that wait go in or none of them.
pub(crate) struct TypingLine {
    /// The session's computer knows the line by this.
    pub(super) id: Uuid,
    line: watch::Sender<Line>,
}

#[derive(Default)]
pub(super) struct Line {
    /// The session has everything before this.
    confirmed: u64,
    /// Everything before this may go. What follows waits for what was asked before it.
    ready: u64,
    /// Where the next words start.
    end: u64,
    /// What the session did not confirm yet, and when it was typed.
    kept: VecDeque<(Bytes, Moment)>,
    /// Who waits until the session has everything before this.
    waiting: VecDeque<(u64, oneshot::Sender<bool>)>,
    /// Whether a connection carried it already.
    carried: bool,
    /// How often it let go of words that waited.
    let_go: u64,
    /// When the last word was typed that does not go in.
    lost: Option<Moment>,
}

/// Words that wait on their line until they may go.
#[derive(Clone, Copy)]
pub(crate) struct Words {
    pub(crate) since: Moment,
    length: u64,
    let_go: u64,
}

impl Words {
    /// Takes in the words after these, unless it gets too much to go at once.
    pub(crate) fn join(&mut self, next: Self) -> bool {
        let length = self.length + next.length;
        let joins = self.let_go == next.let_go && length <= MOST_AT_ONCE as u64;
        if joins {
            self.length = length;
        }
        joins
    }
}

/// What became of the words that nobody had confirmed when the connection before was lost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Carried {
    /// The session has them, or gets them now.
    On,
    /// It was too long ago, so what the session does not have does not go in any more.
    Late,
    /// The session does not know the line any more, so nobody can say what it has.
    Unknown,
}

impl Default for TypingLine {
    fn default() -> Self {
        Self {
            id: Uuid::now_v7(),
            line: watch::Sender::default(),
        }
    }
}

impl TypingLine {
    pub(crate) fn has_room(&self) -> bool {
        self.line.borrow().has_room()
    }

    /// Waits until there is room for more words.
    pub(crate) async fn room(&self) {
        drop(self.line.subscribe().wait_for(Line::has_room).await);
    }

    pub(crate) fn is_unconfirmed(&self) -> bool {
        let line = self.line.borrow();
        line.confirmed != line.end
    }

    /// Whether no more waits to be released than one input may have.
    pub(crate) fn waits_for_little(&self) -> bool {
        let line = self.line.borrow();
        line.end - line.ready <= TERMINAL_INPUT_MAX_BYTES as u64
    }

    /// Takes what is typed. It goes as soon as it is released, in this order.
    pub(crate) fn write(&self, bytes: Vec<u8>) -> Words {
        self.write_at(bytes, Moment::now())
    }

    fn write_at(&self, bytes: Vec<u8>, typed: Moment) -> Words {
        let length = bytes.len() as u64;
        let mut bytes = Bytes::from(bytes);
        let mut let_go = 0;
        self.line.send_if_modified(|line| {
            line.end += length;
            while !bytes.is_empty() {
                let part = bytes.split_to(bytes.len().min(TERMINAL_INPUT_MAX_BYTES));
                line.kept.push_back((part, typed));
            }
            let_go = line.let_go;
            false
        });
        Words {
            since: typed,
            length,
            let_go,
        }
    }

    /// Releases these words, unless the line let go of them meanwhile.
    pub(crate) fn release(&self, words: Words) -> bool {
        self.line.send_if_modified(|line| {
            let waits = words.let_go == line.let_go;
            if waits {
                line.ready += words.length;
            }
            waits
        })
    }

    /// What a person typed now does not go in.
    pub(crate) fn lose(&self, typed: &[u8]) {
        if belongs_to_a_line(typed) {
            self.line.send_if_modified(|line| {
                line.lost = Some(Moment::now());
                false
            });
        }
    }

    /// Whether a person types this on, without a pause, after words that do not go in. It must not
    /// go in either, because half a command could still run.
    pub(crate) fn lost_the_start_of(&self, typed: &[u8]) -> bool {
        let lost = self.line.borrow().lost;
        belongs_to_a_line(typed) && lost.is_some_and(|last| Moment::now().since(last) < PAUSE)
    }

    /// Lets go of the words that are not released.
    pub(crate) fn give_up(&self) {
        self.line.send_if_modified(|line| {
            if line.end > line.ready {
                line.lost = line.last_lost();
            }
            while line.end > line.ready
                && let Some((bytes, _)) = line.kept.pop_back()
            {
                line.end -= bytes.len() as u64;
            }
            line.let_go += 1;
            false
        });
    }

    /// Says whether the session got everything that was released until now, as soon as that is sure.
    /// It hears nothing when nobody can say so any more.
    pub(crate) fn delivered(&self) -> oneshot::Receiver<bool> {
        let (told, delivered) = oneshot::channel();
        self.line.send_modify(|line| {
            line.waiting.push_back((line.ready, told));
            line.tell();
        });
        delivered
    }

    pub(super) fn follow(&self) -> watch::Receiver<Line> {
        self.line.subscribe()
    }

    /// The words from `from` on that go in the next message.
    pub(super) fn after(&self, from: u64) -> Option<Bytes> {
        self.line.borrow().after(from)
    }

    pub(super) fn confirm(&self, offset: u64) -> Result<()> {
        let mut known = true;
        self.line.send_modify(|line| {
            known = (line.confirmed..=line.ready).contains(&offset);
            if known {
                line.confirm(offset);
            }
        });
        known.ok_or_else(|| invalid("The host confirmed input that was not sent."))
    }

    /// The session ended, and it took everything before that.
    pub(super) fn confirm_all(&self) {
        self.line.send_modify(|line| line.confirm(line.ready));
    }

    /// Where the first connection starts. A later one has to ask the session.
    pub(super) fn starts(&self) -> Option<u64> {
        let mut first = false;
        self.line
            .send_modify(|line| first = !std::mem::replace(&mut line.carried, true));
        first.then_some(0)
    }

    /// The session has everything before `has` on reconnect. Use the first pending input to
    /// decide whether to send the whole line. A command suffix cannot stand alone.
    pub(super) fn go_on(&self, has: u64) -> Carried {
        let mut carried = Carried::On;
        self.line.send_modify(|line| {
            if (line.confirmed..=line.ready).contains(&has) {
                line.confirm(has);
            } else if line.confirmed == line.ready {
                line.move_to(has);
            } else {
                carried = Carried::Unknown;
            }
            let first = line.kept.front();
            if carried == Carried::On && first.is_some_and(|(_, typed)| is_too_old(*typed)) {
                carried = Carried::Late;
                for (_, told) in line.waiting.drain(..) {
                    let _told = told.send(false);
                }
            }
            if carried != Carried::On {
                line.start_over(has);
            }
        });
        carried
    }
}

/// Text, a paste, and the keys that edit or end a line. A key such as Escape or Ctrl+C stands for
/// itself.
fn belongs_to_a_line(typed: &[u8]) -> bool {
    let first = typed.first();
    first.is_some_and(|key| !key.is_ascii_control() || b"\r\n\t\x08\x7f".contains(key))
        || typed.starts_with(b"\x1b[200~")
}

#[cfg(test)]
impl TypingLine {
    /// What goes to the session and is not confirmed yet.
    pub(crate) fn waits(&self) -> Vec<u8> {
        let line = self.line.borrow();
        line.after(line.confirmed).map_or_default(Vec::from)
    }

    /// Types words that need not wait.
    pub(crate) fn types(&self, words: &[u8]) {
        assert!(self.release(self.write(words.to_vec())));
    }

    pub(crate) fn arrives(&self) {
        self.confirm_all();
    }

    /// A new connection asks, and the session has everything before `has`.
    pub(crate) fn connects(&self, has: u64) {
        self.go_on(has);
    }
}

impl Line {
    /// The session counts from another place, and has everything that was released.
    const fn move_to(&mut self, has: u64) {
        self.end = has + (self.end - self.ready);
        self.confirmed = has;
        self.ready = has;
    }

    /// Lets go of all words that wait. The next ones start where the session is.
    fn start_over(&mut self, has: u64) {
        *self = Self {
            confirmed: has,
            ready: has,
            end: has,
            carried: true,
            let_go: self.let_go + 1,
            lost: self.last_lost(),
            ..Self::default()
        };
    }

    /// When the last word was typed that does not go in, once those that wait do not either.
    fn last_lost(&self) -> Option<Moment> {
        let waits = self.kept.back().map(|(_, typed)| *typed);
        let lost = self.lost.into_iter().chain(waits);
        lost.max_by_key(|typed| typed.monotonic)
    }

    const fn has_room(&self) -> bool {
        self.ready - self.confirmed < MOST_UNCONFIRMED
    }

    /// What was typed at once stays together as far as one message can take it, so that nobody types into the
    /// middle of a paste.
    fn after(&self, from: u64) -> Option<Bytes> {
        let mut skip = usize::try_from(from.checked_sub(self.confirmed)?).ok()?;
        let mut goes = usize::try_from(self.ready - self.confirmed).ok()?;
        let mut words = BytesMut::new();
        for (bytes, _) in &self.kept {
            if goes == 0 {
                break;
            }
            goes -= bytes.len();
            let gone = skip.min(bytes.len());
            skip -= gone;
            let bytes = &bytes[gone..];
            if !words.is_empty() && words.len() + bytes.len() > MOST_AT_ONCE {
                break;
            }
            words.extend_from_slice(bytes);
        }
        (!words.is_empty()).then(|| words.freeze())
    }

    fn confirm(&mut self, offset: u64) {
        let mut gone = usize::try_from(offset - self.confirmed).unwrap_or(usize::MAX);
        self.confirmed = offset;
        while let Some((bytes, _)) = self.kept.front_mut() {
            let part = gone.min(bytes.len());
            bytes.advance(part);
            gone -= part;
            if !bytes.is_empty() {
                break;
            }
            self.kept.pop_front();
        }
        self.tell();
    }

    fn tell(&mut self) {
        while let Some((_, told)) = self.waiting.pop_front_if(|(end, _)| *end <= self.confirmed) {
            let _told = told.send(true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn a_new_connection_carries_on_from_where_the_session_has_the_line() {
        let line = TypingLine::default();
        line.types(b"echo ");
        line.types(b"one\r");
        assert_eq!(line.go_on(7), Carried::On, "the session has \"echo on\"");
        assert_eq!(line.after(7).unwrap(), &b"e\r"[..]);
        let mut delivered = line.delivered();
        assert!(delivered.try_recv().is_err());
        line.confirm(9).unwrap();
        assert!(delivered.await.unwrap());
        assert!(line.after(9).is_none() && !line.is_unconfirmed());

        line.types(b"two\r");
        let delivered = line.delivered();
        tokio::time::advance(RECONNECT_WAIT).await;
        assert_eq!(
            line.go_on(10),
            Carried::Late,
            "the session must reject stale input"
        );
        assert!(line.after(10).is_none() && !delivered.await.unwrap());

        line.types(b"three\r");
        let lost = line.delivered();
        assert_eq!(line.go_on(0), Carried::Unknown);
        assert!(lost.await.is_err() && line.after(0).is_none());
        line.types(b"four\r");
        assert_eq!(line.after(0).unwrap(), &b"four\r"[..]);
    }

    #[tokio::test(start_paused = true)]
    async fn the_rest_of_a_line_whose_start_does_not_go_in_does_not_go_in_either() {
        let line = TypingLine::default();
        line.types(b"rm -rf build");
        tokio::time::advance(RECONNECT_WAIT).await;
        line.types(b"/ol");
        assert_eq!(line.go_on(0), Carried::Late);
        assert!(line.lost_the_start_of(b"d\r"));
        assert!(!line.lost_the_start_of(b"\x03"), "it stands for itself");
        tokio::time::advance(PAUSE).await;
        assert!(!line.lost_the_start_of(b"ls\r"), "a new line");
    }

    #[tokio::test(start_paused = true)]
    async fn words_from_before_the_device_slept_do_not_go_in_after_it() {
        let line = TypingLine::default();
        let wall = std::time::SystemTime::now() - Duration::from_hours(1);
        // The monotonic clock stood still for that hour.
        let monotonic = tokio::time::Instant::now();
        line.write_at(b"y\r".to_vec(), Moment { monotonic, wall });
        assert_eq!(line.go_on(0), Carried::Late);
    }

    #[tokio::test(start_paused = true)]
    async fn words_that_never_went_out_go_in_also_when_the_session_does_not_know_the_line() {
        let line = TypingLine::default();
        line.types(b"echo ");
        line.arrives();
        let typed = line.write(b"one\r".to_vec());
        assert!(line.after(5).is_none(), "they wait");
        assert_eq!(line.go_on(0), Carried::On);
        assert!(line.release(typed));
        assert_eq!(line.after(0).unwrap(), &b"one\r"[..]);
    }
}
