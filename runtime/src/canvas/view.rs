//! One device's view of one canvas.
//!
//! The host says what a canvas holds. A view keeps what one person chose there and what they
//! have seen, and answers what to draw: the thing in front and what is new. An app keeps one
//! view for each session and takes every press through [`step`].
//!
//! Tabs run from the last file to the first.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{CanvasMarks, CanvasOpen};
use crate::{
    paths::Place,
    pipe::{BROWSER_PIPE, CODE_PIPE, SCREEN_PIPE},
    text::{Arg, is_hidden, language, written_out},
};

const MOST_QUOTED: usize = 600;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Files,
    Browser,
    Screen,
    Code,
}

impl Kind {
    fn of(key: &str) -> Self {
        match key {
            BROWSER_PIPE => Self::Browser,
            SCREEN_PIPE => Self::Screen,
            CODE_PIPE => Self::Code,
            _ => Self::Files,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct File {
    pub key: String,
    pub changed: u64,
}

/// What the host holds, as far as a view reads it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Held {
    pub files: Vec<File>,
    /// When the browser last changed.
    pub browser: Option<u64>,
    pub screen: bool,
    /// Zero if enabled without a reveal. Absent when disabled.
    pub code: Option<u64>,
    /// The last thing the host asked every device to show.
    pub open: Option<CanvasOpen>,
    /// The last thing that changed on its own.
    pub change: Option<CanvasOpen>,
    /// The things that people drew on.
    pub marks: Vec<CanvasMarks>,
    /// Nothing that had changed by then is new: it came back with the session.
    pub restored: Option<u64>,
}

impl Held {
    /// When a thing last changed. Nothing when the canvas does not hold it.
    fn changed(&self, key: &str) -> Option<u64> {
        match Kind::of(key) {
            Kind::Files => self
                .files
                .iter()
                .find(|file| file.key == key)
                .map(|file| file.changed),
            kind => self.kind_changed(kind),
        }
    }

    fn kind_changed(&self, kind: Kind) -> Option<u64> {
        match kind {
            Kind::Files => self.files.iter().map(|file| file.changed).max(),
            Kind::Browser => self.browser,
            Kind::Screen => self.screen.then_some(0),
            Kind::Code => self.code,
        }
    }

    fn marks(&self, key: &str) -> Option<&CanvasMarks> {
        self.marks.iter().find(|marks| marks.key == key)
    }

    fn things(&self) -> impl Iterator<Item = (&str, u64)> {
        let files = self
            .files
            .iter()
            .map(|file| (file.key.as_str(), file.changed));
        files
            .chain(self.browser.map(|changed| (BROWSER_PIPE, changed)))
            .chain(self.screen.then_some((SCREEN_PIPE, 0)))
            .chain(self.code.filter(|at| *at != 0).map(|at| (CODE_PIPE, at)))
    }

    /// The thing that changed last, of one kind or of all. The first one wins a tie.
    fn newest(&self, kind: Option<Kind>) -> Option<&str> {
        self.things()
            .filter(|(key, _)| *key != CODE_PIPE || kind == Some(Kind::Code))
            .filter(|(key, _)| kind.is_none_or(|kind| kind == Kind::of(key)))
            .reduce(|newest, next| if next.1 > newest.1 { next } else { newest })
            .map(|(key, _)| key)
    }

    /// The tab that takes the place of a file that left: the next one, or else the one before.
    fn beside(&self, gone: &str, left: &Self) -> Option<String> {
        let place = self.files.iter().position(|file| file.key == gone)?;
        let stays = |file: &&File| left.changed(&file.key).is_some();
        let next = self.files[..place].iter().rev().find(stays);
        next.or_else(|| self.files[place + 1..].iter().find(stays))
            .map(|file| file.key.clone())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Picked {
    Item(String),
    EmptyFiles,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct View {
    held: Held,
    picked: Option<Picked>,
    last_file: Option<String>,
    /// When each thing had last changed as the person saw it.
    seen: BTreeMap<String, u64>,
    /// Set once the host's side is known: nothing that had changed by then is new.
    since: Option<u64>,
    /// The last show and the last change this device followed.
    opened: u64,
    noticed: u64,
    shelf: bool,
    /// The marks that the person put away, each with the time when somebody began to draw them. There is
    /// none yet for those that this canvas did not hear of.
    away: BTreeMap<String, Option<u64>>,
    /// The person closed the canvas. Only a show opens it again, not a change.
    shut: bool,
    /// A browser or a screen the person asked for that the host has not started yet.
    opening: Option<Kind>,
}

#[derive(Debug, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Action {
    /// What the host holds now. `started` is when this app started, given for a session on
    /// this computer. Another computer's clock is not ours, so its marks count from the first
    /// ones seen, once the session is connected or has a canvas.
    Observe {
        canvas: Option<Held>,
        started: Option<u64>,
        connected: bool,
    },
    Pick {
        key: String,
    },
    Show {
        kind: Kind,
    },
    /// The person opens the canvas. It shows what it showed, or the newest thing.
    Open,
    /// Brings one thing to the front.
    Reveal {
        key: String,
    },
    /// The person closes the canvas.
    Shut,
    Saw {
        key: String,
    },
    Shelf {
        shown: bool,
    },
    /// The person sees the thing in front, without what others may have drawn on it. `typing` says
    /// that they write in it now.
    Look {
        typing: bool,
    },
    /// The person puts the marks on a thing away. `drawn` says that there are some, which this canvas
    /// may hear of later.
    PutAway {
        key: String,
        drawn: bool,
    },
    /// The person asked the host for a kind it does not have yet. Nothing ends the wait.
    Expect {
        kind: Option<Kind>,
    },
    /// Takes what the host announced since the last follow. `open` says the canvas is on
    /// screen. `opens` says this app opens it by itself.
    Follow {
        open: bool,
        opens: bool,
    },
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Drawn {
    pub current: Option<String>,
    pub empty_files: bool,
    pub new: Vec<String>,
    pub shelf: bool,
    pub opening: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    pub view: View,
    pub drawn: Drawn,
    /// A follow brought something to the front: the app shows the canvas.
    pub revealed: bool,
    /// A follow left this for the person to open.
    pub arrived: Option<String>,
    /// Somebody draws on what the person looks at, so its marks open by themselves.
    pub marks: bool,
}

pub fn step(mut view: View, action: Action) -> Step {
    let (mut revealed, mut arrived, mut marks) = (false, None, false);
    match action {
        Action::Observe {
            canvas,
            started,
            connected,
        } => view.observe(canvas, started, connected),
        Action::Pick { key } => {
            view.chose(Some(Kind::of(&key)));
            view.pick(key);
        }
        Action::Show { kind } => {
            view.chose(Some(kind));
            view.show(kind);
        }
        Action::Open => view.shut = false,
        Action::Reveal { key } => {
            view.chose(Some(Kind::of(&key)));
            view.reveal(key);
        }
        Action::Shut => {
            view.chose(None);
            if view.picked == Some(Picked::EmptyFiles) {
                view.picked = None;
            }
            view.shut = true;
        }
        Action::Saw { key } => view.saw(key),
        Action::Shelf { shown } => {
            view.chose(Some(Kind::Files));
            view.shelf = shown;
        }
        Action::Look { typing } => marks = !typing && view.calls(),
        Action::PutAway { key, drawn } => view.put_away(key, drawn),
        Action::Expect { kind } => view.expect(kind),
        Action::Follow { open, opens } => (revealed, arrived) = view.follow(open, opens),
    }
    Step {
        drawn: view.drawn(),
        view,
        revealed,
        arrived,
        marks,
    }
}

impl View {
    /// The thing in front.
    fn current(&self) -> Option<&str> {
        match &self.picked {
            Some(Picked::EmptyFiles) => None,
            Some(Picked::Item(key)) if self.held.changed(key).is_some() => Some(key),
            // An older Code pointer never replaces another section. When
            // it is the only item, manually opening Canvas should show it.
            _ => self
                .held
                .newest(None)
                .or_else(|| self.held.newest(Some(Kind::Code))),
        }
    }

    fn drawn(&self) -> Drawn {
        Drawn {
            current: self.current().map(str::to_owned),
            empty_files: self.opening.is_none() && self.picked == Some(Picked::EmptyFiles),
            new: self
                .held
                .things()
                .filter(|(key, changed)| self.is_new(key, *changed))
                .map(|(key, _)| key.to_owned())
                .collect(),
            shelf: self.shelf,
            opening: self.opening.is_some(),
        }
    }

    fn is_new(&self, key: &str, changed: u64) -> bool {
        let seen = self.seen.get(key).copied().or(self.since);
        changed > seen.max(self.held.restored).unwrap_or(0)
    }

    fn observe(&mut self, canvas: Option<Held>, started: Option<u64>, connected: bool) {
        let heard = canvas.is_some();
        // An enabled Code switch alone tells us nothing about a peer's state.
        let known = started.is_some()
            || connected
            || canvas
                .as_ref()
                .is_some_and(|held| held.code != Some(0) || held.things().next().is_some());
        let before = std::mem::replace(&mut self.held, canvas.unwrap_or_default());
        let held = &self.held;
        if self.since.is_none() && known {
            let at = |mark: &Option<CanvasOpen>| mark.as_ref().map_or(0, |mark| mark.at);
            self.since = Some(held.things().map(|(_, changed)| changed).max().unwrap_or(0));
            self.opened = started.unwrap_or_else(|| at(&held.open));
            self.noticed = started.unwrap_or_else(|| at(&held.change));
        }
        self.seen.retain(|key, _| held.changed(key).is_some());
        if heard {
            self.away.retain(|key, began| match held.marks(key) {
                Some(marks) => {
                    began.get_or_insert(marks.at);
                    true
                }
                None => began.is_none(),
            });
        }
        if let Some(kind) = self.opening
            && held.kind_changed(kind).is_some()
        {
            self.opening = None;
            self.show(kind);
        }
        match &self.picked {
            Some(Picked::EmptyFiles) => {
                if let Some(file) = self.held.newest(Some(Kind::Files)) {
                    self.pick(file.to_owned());
                }
            }
            Some(Picked::Item(gone)) if self.held.changed(gone).is_none() => {
                let next = before.beside(gone, &self.held);
                if let Some(key) = &next {
                    self.last_file = Some(key.clone());
                }
                self.picked = next.map(Picked::Item);
            }
            _ => {}
        }
    }

    fn pick(&mut self, key: String) {
        if Kind::of(&key) == Kind::Files {
            self.last_file = Some(key.clone());
            self.shelf = false;
        }
        self.picked = Some(Picked::Item(key));
    }

    fn show(&mut self, kind: Kind) {
        self.settle();
        self.shut = false;
        self.picked = Some(match kind {
            Kind::Browser => Picked::Item(BROWSER_PIPE.to_owned()),
            Kind::Screen => Picked::Item(SCREEN_PIPE.to_owned()),
            Kind::Code => Picked::Item(CODE_PIPE.to_owned()),
            Kind::Files => self
                .last_file
                .as_deref()
                .filter(|key| self.held.changed(key).is_some())
                .or_else(|| self.held.newest(Some(Kind::Files)))
                .map_or(Picked::EmptyFiles, |key| Picked::Item(key.to_owned())),
        });
    }

    fn reveal(&mut self, key: String) {
        self.settle();
        self.shut = false;
        self.pick(key);
    }

    fn saw(&mut self, key: String) {
        let Some(changed) = self.held.changed(&key) else {
            return;
        };
        if self.picked.is_none() {
            self.picked = Some(Picked::Item(key.clone()));
        }
        if self.is_new(&key, changed) {
            self.seen.insert(key, changed);
        }
    }

    /// Whether somebody draws on the thing in front now, and the person did not put that away.
    fn calls(&self) -> bool {
        let marks = self.current().and_then(|key| self.held.marks(key));
        marks.is_some_and(|marks| marks.open && self.away.get(&marks.key) != Some(&Some(marks.at)))
    }

    fn put_away(&mut self, key: String, drawn: bool) {
        let began = self.held.marks(&key).map(|marks| marks.at);
        if drawn || began.is_some() {
            self.away.insert(key, began);
        }
    }

    /// A later press is the person's newer choice. A kind they asked for and that has not come yet
    /// then stays behind when it comes, unless the press was for that kind.
    fn chose(&mut self, kind: Option<Kind>) {
        self.opening.take_if(|opening| Some(*opening) != kind);
    }

    fn expect(&mut self, kind: Option<Kind>) {
        self.opening = kind;
        if kind.is_some() {
            self.shut = false;
        }
    }

    /// A press is the person's choice, so what the host announced before it is not followed.
    fn settle(&mut self) {
        let at = |mark: &Option<CanvasOpen>| mark.as_ref().map_or(0, |mark| mark.at);
        self.opened = self.opened.max(at(&self.held.open));
        self.noticed = self.noticed.max(at(&self.held.change));
    }

    fn follow(&mut self, mut open: bool, opens: bool) -> (bool, Option<String>) {
        let show = self.held.open.clone().filter(|mark| mark.at > self.opened);
        let change = self
            .held
            .change
            .clone()
            .filter(|mark| mark.at > self.noticed);
        let mut news: Vec<_> = show.map(|mark| (mark, true)).into_iter().collect();
        news.extend(change.map(|mark| (mark, false)));
        news.sort_by_key(|(mark, _)| mark.at);
        let (mut revealed, mut arrived) = (false, None);
        for (mark, shown) in news {
            if shown {
                self.opened = mark.at;
            } else {
                self.noticed = mark.at;
            }
            if self.held.changed(&mark.key).is_none() {
                continue;
            }
            if shown {
                self.shut = false;
            } else if open || self.shut {
                continue;
            }
            if open || opens {
                self.reveal(mark.key);
                (open, revealed) = (true, true);
            } else {
                arrived = Some(mark.key);
            }
        }
        (revealed, arrived)
    }
}

/// The start of a question about a thing on the canvas, as an app writes it for an agent that works in this folder.
/// The agent may read it in a terminal, so it is one line with nothing hidden in it: a hidden
/// character of the place is written out, and one in the quoted words becomes a space.
pub fn question(folder: &str, key: &str, address: &str, words: &str) -> String {
    let place = match Kind::of(key) {
        Kind::Files => {
            let file = Place::rooted(key).zip(Place::rooted(folder));
            let way = file.and_then(|(file, folder)| file.way_from(&folder));
            Arg::from(written_out(way.as_deref().unwrap_or(key)))
        }
        Kind::Browser if !address.is_empty() => Arg::from(written_out(address)),
        Kind::Browser => Arg::from(crate::text!("the canvas browser")),
        Kind::Code => Arg::from(written_out(key)),
        Kind::Screen => Arg::from(crate::text!("the screen of this computer")),
    };
    let shown: String = words
        .chars()
        .map(|letter| if is_hidden(letter) { ' ' } else { letter })
        .collect();
    let line = shown.split_whitespace().collect::<Vec<_>>().join(" ");
    let quoted: String = line.chars().take(MOST_QUOTED).collect();
    let question = if quoted.is_empty() {
        crate::text!("About {place}: ", place = place)
    } else {
        crate::text!(
            "About {place}: \"{words}\" ",
            place = place,
            words = quoted.trim_end(),
        )
    };
    question.in_language(language())
}

#[cfg(test)]
mod tests;
