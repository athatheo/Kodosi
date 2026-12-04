use std::{
    collections::VecDeque,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use time::{OffsetDateTime, UtcOffset};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{DosiListen, ListenSide, ListenWord};
use crate::text::language;

const FOLDER: &str = "calls";
/// Dosi's canvas shows the transcript only while it is no larger.
const MOST_BYTES: u64 = crate::canvas::MOST_PAGE_SOURCE;
const PAUSE: u32 = 1_500;
const LONG_LINE: usize = 600;
const LONGEST_LINE: usize = 1_200;
const STALLED: u32 = 20_000;
const ECHO_NEAR: u32 = 700;
const ECHO_PIECE: usize = 3;
const ECHO_RECENT: u32 = 60_000;
const SPEECH_GAP: u32 = 150;
const SAID: usize = 2_000;

enum Echo {
    None,
    Whole,
    Part(Vec<ListenWord>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Voice {
    You,
    /// Counted from 1 in the order of their first words.
    Other(Option<u8>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Line {
    pub(crate) start: u32,
    pub(crate) voice: Voice,
    pub(crate) text: String,
}

struct Spoken {
    voice: Voice,
    words: Vec<ListenWord>,
    length: usize,
}

impl Spoken {
    fn start(&self) -> u32 {
        self.words.first().map_or(0, |word| word.start)
    }

    fn end(&self) -> u32 {
        self.words.last().map_or(0, |word| word.end)
    }

    fn line(&self) -> Line {
        Line {
            start: self.start(),
            voice: self.voice,
            text: self
                .words
                .iter()
                .map(|word| word.text.as_str())
                .collect::<String>()
                .trim()
                .to_owned(),
        }
    }
}

#[derive(Default)]
struct Side {
    open: Option<Spoken>,
    done: VecDeque<Spoken>,
    last: Option<Voice>,
    until: u32,
}

impl Side {
    fn close(&mut self) {
        if let Some(open) = self.open.take() {
            self.done.push_back(open);
        }
    }

    /// The part of the open line that began before `start` becomes a line of its own.
    fn cut(&mut self, start: u32) {
        let Some(open) = &mut self.open else {
            return;
        };
        let earlier = open.words.partition_point(|word| word.start < start);
        if earlier == 0 {
            return;
        }
        let rest = open.words.split_off(earlier);
        let length = rest.iter().map(|word| word.text.len()).sum();
        let later = Spoken {
            voice: open.voice,
            words: rest,
            length,
        };
        let cut = std::mem::replace(open, later);
        if open.words.is_empty() {
            self.open = None;
        }
        self.done.push_back(cut);
    }
}

/// Makes the lines of a call from the words that an engine heard on each side. The engine names
/// only words, times and voices, so each engine gets the same transcript.
#[derive(Default)]
pub(crate) struct Transcript {
    you: Side,
    others: Side,
    speakers: Vec<u8>,
    /// The other people's last words with their times, for the echo rule.
    said: VecDeque<(u32, u32, String)>,
    /// When the microphone last heard the call, which it does only with loudspeakers.
    echoed: Option<u32>,
}

impl Transcript {
    /// In a room the microphone carries every voice to the others' side, and no side of the
    /// person's own holds their lines back.
    fn of_a_room() -> Self {
        let mut transcript = Self::default();
        transcript.you.until = u32::MAX;
        transcript
    }

    /// `until` is the time of the call up to which this side has no more words to give.
    pub(crate) fn hear(
        &mut self,
        side: ListenSide,
        words: Vec<ListenWord>,
        until: u32,
    ) -> Vec<Line> {
        for word in words {
            if word.text.trim().is_empty() {
                continue;
            }
            let voice = match side {
                ListenSide::You => Voice::You,
                ListenSide::Others => match word.speaker {
                    Some(speaker) => Voice::Other(Some(self.number(speaker))),
                    None => self.others.last.unwrap_or(Voice::Other(None)),
                },
            };
            if side == ListenSide::Others {
                for said in plain_words(&word.text) {
                    self.said.push_back((word.start, word.end, said));
                }
                while self.said.len() > SAID {
                    self.said.pop_front();
                }
            }
            let heard = self.side(side);
            if heard.open.as_ref().is_some_and(|open| {
                open.voice != voice || word.start.saturating_sub(open.end()) >= PAUSE
            }) {
                heard.close();
            }
            heard.last = Some(voice);
            let ends_sentence = word
                .text
                .trim_end()
                .ends_with(['.', '?', '!', '。', '？', '！']);
            let open = heard.open.get_or_insert_with(|| Spoken {
                voice,
                words: Vec::new(),
                length: 0,
            });
            open.length += word.text.len();
            open.words.push(word);
            if open.length >= LONGEST_LINE || (open.length >= LONG_LINE && ends_sentence) {
                heard.close();
            }
        }
        let heard = self.side(side);
        heard.until = heard.until.max(until);
        if let Some(open) = &heard.open {
            heard.until = heard.until.max(open.end());
            if heard.until.saturating_sub(open.end()) >= PAUSE {
                heard.close();
            }
        }
        self.release(false)
    }

    pub(crate) fn finish(&mut self) -> Vec<Line> {
        self.you.close();
        self.others.close();
        self.release(true)
    }

    fn side(&mut self, side: ListenSide) -> &mut Side {
        match side {
            ListenSide::You => &mut self.you,
            ListenSide::Others => &mut self.others,
        }
    }

    fn number(&mut self, speaker: u8) -> u8 {
        let place = self
            .speakers
            .iter()
            .position(|known| *known == speaker)
            .unwrap_or_else(|| {
                self.speakers.push(speaker);
                self.speakers.len() - 1
            });
        u8::try_from(place + 1).unwrap_or(u8::MAX)
    }

    /// Gives the finished lines in the order of their starts. A line waits until the other side
    /// has given its words up to the line's end, so that nothing earlier comes after it.
    fn release(&mut self, all: bool) -> Vec<Line> {
        let mut lines = Vec::new();
        loop {
            let you = self.you.done.front().map(Spoken::start);
            let others = self.others.done.front().map(Spoken::start);
            let side = match (you, others) {
                (None, None) => break,
                (Some(you), Some(others)) if you < others => ListenSide::You,
                (Some(_), None) => ListenSide::You,
                _ => ListenSide::Others,
            };
            let (own, other) = match side {
                ListenSide::You => (&mut self.you, &mut self.others),
                ListenSide::Others => (&mut self.others, &mut self.you),
            };
            let Some(next) = own.done.front() else {
                break;
            };
            let (start, end) = (next.start(), next.end());
            let stalled = own.until >= end.saturating_add(STALLED);
            if !all && other.until < end && !stalled {
                break;
            }
            if side == ListenSide::You {
                match self.echo() {
                    Echo::None => {}
                    Echo::Whole => {
                        self.you.done.pop_front();
                        continue;
                    }
                    Echo::Part(kept) => {
                        if let Some(line) = self.you.done.front_mut() {
                            line.length = kept.iter().map(|word| word.text.len()).sum();
                            line.words = kept;
                        }
                        continue;
                    }
                }
            }
            let other = match side {
                ListenSide::You => &mut self.others,
                ListenSide::Others => &mut self.you,
            };
            if other.open.as_ref().is_some_and(|open| open.start() < start) {
                other.cut(start);
                continue;
            }
            if let Some(spoken) = self.side(side).done.pop_front() {
                lines.push(spoken.line());
            }
        }
        lines
    }

    /// With loudspeakers the microphone also hears the call, about at the moment that the other
    /// people speak. Words of the person that they said within a moment of them are that sound. The
    /// speech recognizer also hears that sound as other words: while the call shows such sound, a
    /// short piece that the other people's speech mostly covers is that sound too, and so is a line
    /// that has much of their words and that their speech covers.
    fn echo(&mut self) -> Echo {
        let Some(line) = self.you.done.front() else {
            return Echo::None;
        };
        let heard = |word: &ListenWord| {
            let mut words = plain_words(&word.text).peekable();
            words.peek().is_some()
                && words.all(|plain| {
                    self.said.iter().any(|(start, _, said)| {
                        *said == plain && start.abs_diff(word.start) <= ECHO_NEAR
                    })
                })
        };
        let words = line.words.clone();
        let matched: Vec<bool> = words.iter().map(heard).collect();
        let echo: Vec<bool> = (0..words.len())
            .map(|at| {
                matched[at]
                    && (at.checked_sub(1).is_some_and(|before| matched[before])
                        || matched.get(at + 1).copied().unwrap_or(false))
            })
            .chain(std::iter::once(true))
            .collect();
        let mut kept = Vec::new();
        let mut piece = Vec::new();
        let mut echoed = 0;
        for (word, end_of_piece) in words
            .iter()
            .chain(std::iter::once(&ListenWord {
                text: String::new(),
                start: u32::MAX,
                end: u32::MAX,
                speaker: None,
            }))
            .zip(echo)
        {
            if !end_of_piece {
                piece.push(word.clone());
                continue;
            }
            if word.start != u32::MAX {
                echoed += 1;
                self.echoed = Some(word.start);
            }
            let sounds = self.echoed.is_some_and(|at| {
                piece
                    .last()
                    .is_some_and(|last| last.end.saturating_sub(at) <= ECHO_RECENT)
            });
            if !(sounds && piece.len() <= ECHO_PIECE && self.covered(&piece) >= 5) {
                kept.append(&mut piece);
            }
            piece.clear();
        }
        if kept.is_empty() || (echoed * 10 >= words.len() * 4 && self.covered(&kept) >= 8) {
            Echo::Whole
        } else if kept.len() == words.len() {
            Echo::None
        } else {
            Echo::Part(kept)
        }
    }

    /// The share, in tenths, of the time of `words` in which the other people speak.
    fn covered(&self, words: &[ListenWord]) -> u32 {
        let (Some(first), Some(last)) = (words.first(), words.last()) else {
            return 0;
        };
        let (start, end) = (first.start, last.end.max(first.start + 1));
        let mut spans: Vec<(u32, u32)> = self
            .said
            .iter()
            .map(|(said_start, said_end, _)| {
                (
                    said_start.saturating_sub(SPEECH_GAP).max(start),
                    said_end.saturating_add(SPEECH_GAP).min(end),
                )
            })
            .filter(|(from, to)| from < to)
            .collect();
        spans.sort_unstable();
        let (mut covered, mut reached) = (0, start);
        for (from, to) in spans {
            let from = from.max(reached);
            if to > from {
                covered += to - from;
                reached = to;
            }
        }
        covered * 10 / (end - start)
    }
}

pub(crate) enum Ended {
    /// The place of the file that the call had, which is gone.
    Empty(PathBuf),
    /// The transcript's place as Dosi's agent names it, and whether the person wants its notes.
    Transcript {
        name: String,
        notes: bool,
        room: bool,
    },
}

/// A call that Dosi listens to now. Its transcript is a file in Dosi's folder that grows.
pub(crate) struct Listening {
    call: Uuid,
    source: String,
    since: i64,
    offset: UtcOffset,
    path: PathBuf,
    name: String,
    transcript: Transcript,
    lines: usize,
    bytes: u64,
    /// A line did not fit into the transcript.
    full: bool,
    notes: bool,
    room: bool,
    /// The connection of the app that hears the call: no words come after it closes.
    app: CancellationToken,
}

impl Listening {
    pub(crate) fn start(
        folder: &Path,
        source: &str,
        now: i64,
        offset_minutes: i16,
        notes: bool,
        room: bool,
        app: CancellationToken,
    ) -> io::Result<Self> {
        let offset =
            UtcOffset::from_whole_seconds(i32::from(offset_minutes) * 60).unwrap_or(UtcOffset::UTC);
        let at = moment(now, offset);
        let day = format!(
            "{:04}-{:02}-{:02}",
            at.year(),
            u8::from(at.month()),
            at.day()
        );
        let title = |time: &str| {
            let (day, time) = (day.clone(), time.to_owned());
            if room {
                text!("Meeting {day} {time}", day = day, time = time)
            } else {
                text!("Call {day} {time}", day = day, time = time)
            }
            .in_language(language())
        };
        let hour = format!("{:02}.{:02}", at.hour(), at.minute());
        let stem: String = title(&hour)
            .chars()
            .filter(|character| !matches!(character, '/' | ':' | '\\') && !character.is_control())
            .collect();
        let clock = format!("{:02}:{:02}", at.hour(), at.minute());
        let about = if room {
            text!(
                "Dosi listened to the people in this room through your microphone. Everyone in the room knows that Dosi writes it down."
            )
        } else {
            text!(
                "Dosi listened to {source} and to your microphone. Everyone in the call knows that Dosi writes it down.",
                source = source.to_owned(),
            )
        };
        let head = format!(
            "# {}\n\n{}\n\n",
            title(&clock),
            about.in_language(language()),
        );
        let calls = folder.join(FOLDER);
        let mut free = None;
        for copy in 1..=99 {
            let name = if copy == 1 {
                format!("{stem}.md")
            } else {
                format!("{stem} {copy}.md")
            };
            match kodosi_os::fs::write_private_new(&calls.join(&name), head.as_bytes()) {
                Ok(()) => {
                    free = Some(name);
                    break;
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
        let name = free.ok_or_else(|| io::Error::other("the folder of calls has no free name"))?;
        let path = calls.join(&name);
        Ok(Self {
            call: Uuid::now_v7(),
            source: source.to_owned(),
            since: now,
            offset,
            path: kodosi_os::fs::canonicalize(&path).unwrap_or(path),
            name: format!("{FOLDER}/{name}"),
            transcript: if room {
                Transcript::of_a_room()
            } else {
                Transcript::default()
            },
            lines: 0,
            bytes: head.len() as u64,
            full: false,
            notes,
            room,
            app,
        })
    }

    pub(crate) fn is(&self, call: &str) -> bool {
        self.call.to_string() == call
    }

    pub(crate) fn state(&self) -> DosiListen {
        DosiListen {
            call: self.call.to_string(),
            since: self.since,
            source: self.source.clone(),
            file: self.path.to_string_lossy().into_owned(),
        }
    }

    /// The transcript's place as Dosi's agent names it, from its own folder.
    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn has_lost_its_app(&self) -> bool {
        self.app.is_cancelled()
    }

    pub(crate) const fn is_over(&self, now: i64) -> bool {
        now.saturating_sub(self.since) >= LONGEST || self.full
    }

    pub(crate) fn hear(
        &mut self,
        side: ListenSide,
        words: Vec<ListenWord>,
        until: u32,
    ) -> io::Result<()> {
        let lines = self.transcript.hear(side, words, until);
        self.write(&lines)
    }

    /// Writes the last lines. A call in which Dosi heard no words leaves no file.
    pub(crate) fn finish(mut self) -> Ended {
        let lines = self.transcript.finish();
        if let Err(error) = self.write(&lines) {
            tracing::warn!(%error, "the last lines of a call were not written");
        }
        if self.lines > 0 {
            return Ended::Transcript {
                name: self.name,
                notes: self.notes,
                room: self.room,
            };
        }
        if let Err(error) = fs::remove_file(&self.path) {
            tracing::warn!(%error, "the empty transcript of a call stays");
        }
        Ended::Empty(self.path)
    }

    fn write(&mut self, lines: &[Line]) -> io::Result<()> {
        let mut text = String::new();
        let mut written = 0;
        for line in lines {
            let voice = match line.voice {
                Voice::You => text!("You"),
                Voice::Other(Some(number)) => {
                    text!("Speaker {number}", number = number.to_string())
                }
                Voice::Other(None) => text!("Others"),
            };
            let at = moment(
                self.since.saturating_add(i64::from(line.start)),
                self.offset,
            );
            let clock = format!("{:02}:{:02}:{:02}", at.hour(), at.minute(), at.second());
            let entry = format!(
                "**{clock} {}:** {}\n\n",
                voice.in_language(language()),
                line.text
            );
            if self.bytes + (text.len() + entry.len()) as u64 > MOST_BYTES {
                self.full = true;
                break;
            }
            text.push_str(&entry);
            written += 1;
        }
        if text.is_empty() {
            return Ok(());
        }
        fs::OpenOptions::new()
            .append(true)
            .open(&self.path)?
            .write_all(text.as_bytes())?;
        self.lines += written;
        self.bytes += text.len() as u64;
        Ok(())
    }
}

const LONGEST: i64 = 4 * 60 * 60 * 1000;

fn moment(at: i64, offset: UtcOffset) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp_nanos(i128::from(at) * 1_000_000)
        .unwrap_or(OffsetDateTime::UNIX_EPOCH)
        .to_offset(offset)
}

fn plain_words(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|character: char| !character.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str, start: u32, speaker: Option<u8>) -> Vec<ListenWord> {
        text.split(' ')
            .enumerate()
            .map(|(index, word)| {
                let at = start + u32::try_from(index).unwrap() * 300;
                ListenWord {
                    text: format!(" {word}"),
                    start: at,
                    end: at + 250,
                    speaker,
                }
            })
            .collect()
    }

    fn shown(lines: &[Line]) -> Vec<String> {
        lines
            .iter()
            .map(|line| {
                let voice = match line.voice {
                    Voice::You => "You".to_owned(),
                    Voice::Other(Some(number)) => format!("Speaker {number}"),
                    Voice::Other(None) => "Others".to_owned(),
                };
                format!("{} {voice}: {}", line.start, line.text)
            })
            .collect()
    }

    #[test]
    fn a_line_ends_when_the_voice_changes_or_stops_and_voices_count_from_the_first_word() {
        let mut transcript = Transcript::default();
        let mut heard = words("We ship on Friday.", 0, Some(5));
        heard.extend(words("Is the canvas ready?", 1_300, Some(2)));
        heard.extend(words("It is.", 5_000, Some(5)));
        let mut lines = transcript.hear(ListenSide::Others, heard, 6_000);
        lines.extend(transcript.hear(ListenSide::You, Vec::new(), 9_000));
        lines.extend(transcript.finish());
        assert_eq!(
            shown(&lines),
            [
                "0 Speaker 1: We ship on Friday.",
                "1300 Speaker 2: Is the canvas ready?",
                "5000 Speaker 1: It is.",
            ]
        );
    }

    #[test]
    fn a_word_of_the_person_goes_into_the_middle_of_the_others_long_line() {
        let mut transcript = Transcript::default();
        let mut lines = transcript.hear(
            ListenSide::Others,
            words("The plan has three parts and the first", 0, Some(0)),
            2_400,
        );
        lines.extend(transcript.hear(ListenSide::You, words("Go on.", 1_000, None), 4_000));
        lines.extend(transcript.hear(
            ListenSide::Others,
            words("part is the canvas.", 2_400, Some(0)),
            6_000,
        ));
        lines.extend(transcript.finish());
        assert_eq!(
            shown(&lines),
            [
                "0 Speaker 1: The plan has three",
                "1000 You: Go on.",
                "1200 Speaker 1: parts and the first part is the canvas.",
            ]
        );
    }

    #[test]
    fn the_call_that_the_microphone_hears_from_the_loudspeakers_is_not_the_person() {
        let mut transcript = Transcript::default();
        let mut lines = transcript.hear(
            ListenSide::Others,
            words("We ship the canvas on Friday morning.", 0, Some(0)),
            4_000,
        );
        lines.extend(transcript.hear(
            ListenSide::You,
            words("we ship the canvas on Friday mourning", 150, None),
            4_000,
        ));
        lines.extend(transcript.hear(
            ListenSide::You,
            words("Good, I agree with that.", 4_500, None),
            8_000,
        ));
        lines.extend(transcript.finish());
        assert_eq!(
            shown(&lines),
            [
                "0 Speaker 1: We ship the canvas on Friday morning.",
                "4500 You: Good, I agree with that.",
            ]
        );
    }

    #[test]
    fn speech_with_no_end_of_a_sentence_still_comes_in_lines() {
        let mut transcript = Transcript::default();
        let said = vec!["and so on"; 200].join(" ");
        let lines = transcript.hear(ListenSide::Others, words(&said, 0, Some(0)), 180_000);
        let lines = [lines, transcript.hear(ListenSide::You, Vec::new(), 180_000)].concat();
        assert!(
            lines
                .first()
                .is_some_and(|line| line.text.starts_with("and so on"))
        );
    }

    #[test]
    fn a_room_gives_its_lines_at_once_since_it_has_no_side_of_the_person() {
        let mut transcript = Transcript::of_a_room();
        let mut heard = words("Shall we start?", 0, Some(3));
        heard.extend(words("Yes, the plan first.", 1_200, Some(1)));
        let lines = transcript.hear(ListenSide::Others, heard, 4_000);
        assert_eq!(
            shown(&lines),
            [
                "0 Speaker 1: Shall we start?",
                "1200 Speaker 2: Yes, the plan first."
            ]
        );
    }

    #[test]
    fn a_side_that_gives_nothing_more_does_not_hold_the_lines_of_the_other() {
        let mut transcript = Transcript::default();
        let mut lines = transcript.hear(ListenSide::You, words("Can you hear me?", 0, None), 3_000);
        assert_eq!(shown(&lines), Vec::<String>::new());
        lines.extend(transcript.hear(ListenSide::You, Vec::new(), 12_000));
        assert_eq!(shown(&lines), Vec::<String>::new());
        lines.extend(transcript.hear(ListenSide::You, Vec::new(), 25_000));
        assert_eq!(shown(&lines), ["0 You: Can you hear me?"]);
    }
}
