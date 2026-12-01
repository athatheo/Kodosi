//! The stage of a desktop app: which sessions show, in which layout, and which one the person
//! works in.
//!
//! The Mac app and the Linux and Windows app follow this one set of rules. An app gives its stage
//! and one thing that happened, and gets the next stage, what it must do now, and what it saves.
//! The app keeps the stage and draws it. Nothing here reads or writes anything.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// The most sessions that show at one time.
pub const MOST: usize = 6;
const MOST_DEPARTURES: usize = 64;
const MOST_SAVED_SESSIONS: usize = 64;
const MOST_SAVED_PINS: usize = 32;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Layout {
    /// One session fills the stage.
    #[default]
    Single,
    /// Each session on the stage has a tile.
    Grid,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Stage {
    /// The sessions on the stage, in the order of their tiles.
    pub staged: Vec<String>,
    /// The session that the person works in.
    pub selected: Option<String>,
    /// The session that stands alone: the one of the single view, or the one beside its canvas.
    pub focused: Option<String>,
    /// The layout that the person chose.
    pub layout: Layout,
    /// The session whose canvas is open beside it.
    pub canvas: Option<String>,
    pub pins: Vec<String>,
    /// The sessions that the person looked at, the last one at the end.
    looks: Vec<String>,
    /// The sessions of the saved stage that are not listed yet.
    waiting: Vec<String>,
    /// The session of the saved stage that was selected, until it shows or the person picks another.
    waiting_selected: Option<String>,
    saved_order: Vec<String>,
    /// The session that the single view shows in place of one that went away, until that one comes
    /// back or the person picks another.
    stand_in: Option<String>,
    /// The session whose canvas a person opened before it had anything to show.
    awaited_canvas: Option<String>,
    /// The sessions whose canvas was open when the person went to another session.
    canvases_left_open: BTreeSet<String>,
    departures: Vec<Departure>,
    /// The sessions that the person closes, so that a restart of one does not come back.
    closing: BTreeSet<String>,
    origins: BTreeMap<String, Origin>,
    pin_origins: BTreeMap<String, Origin>,
    /// The sessions whose canvas has something to show.
    showing: BTreeSet<String>,
}

/// The person and the computer of a session. A restart of the session has both.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Origin {
    pub owner: Option<String>,
    pub host: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Departure {
    id: String,
    origin: Origin,
    place: usize,
    selected: bool,
}

/// A session of the list, with what the stage needs of it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Listed {
    pub id: String,
    pub owner: Option<String>,
    pub host: Option<String>,
    /// The session runs on this computer.
    pub local: bool,
    pub hidden: bool,
    pub restored_from: Option<String>,
    /// Its canvas has something to show on this device.
    pub shows_canvas: bool,
}

impl Listed {
    fn origin(&self) -> Origin {
        Origin {
            owner: self.owner.clone(),
            host: self.host.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Action {
    /// Another account signed in, or none: its saved stage waits for its sessions.
    #[serde(rename_all = "camelCase")]
    Account {
        #[serde(default)]
        terminals: Vec<String>,
        #[serde(default)]
        selected: Option<String>,
        #[serde(default)]
        pins: Vec<String>,
    },
    /// The list of sessions changed, or what a canvas has to show.
    Sessions {
        sessions: Vec<Listed>,
    },
    /// The person opens a session.
    #[serde(rename_all = "camelCase")]
    Show {
        id: String,
        #[serde(default)]
        origin: Origin,
        #[serde(default)]
        shows_canvas: bool,
    },
    Select {
        id: String,
    },
    /// The person minimizes a session.
    Dismiss {
        id: String,
    },
    /// The person goes to the next session, or to the one before with a negative step.
    Step {
        offset: i64,
    },
    Layout {
        layout: Layout,
    },
    /// The person toggles the key that lets a tile stand alone.
    Focus {
        id: String,
    },
    /// The canvas of a session opens beside it.
    #[serde(rename_all = "camelCase")]
    Canvas {
        id: String,
        #[serde(default)]
        shows_canvas: bool,
    },
    HideCanvas,
    Pin {
        id: String,
        #[serde(default)]
        origin: Origin,
    },
    /// The person puts the pinned sessions that the sidebar shows in this order. They count as
    /// the newest pins, so pins that it does not show are the first to go when there are too many.
    ArrangePins {
        ids: Vec<String>,
    },
    /// The person drops the tile of a session on the tile of another.
    Move {
        id: String,
        target: String,
    },
    Closing {
        id: String,
    },
    NotClosing {
        id: String,
    },
    /// The person uses the session that shows, so one that comes back later does not take its place.
    KeepShown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Effect {
    /// The session left the stage to make room for the one that the person opened.
    MadeRoom { id: String },
    /// Sessions came to the stage with no act of the person: the restart of one that was there, or
    /// sessions of the saved stage.
    Arrived { ids: Vec<String> },
    /// The canvas of the session closes, because the grid shows no canvas.
    CanvasClosed { id: String },
    /// Six sessions show, and none of them can make room.
    Full,
}

/// What an app writes to its settings for the account of the stage.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Saved {
    pub terminals: Vec<String>,
    pub selected: Option<String>,
    pub pins: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    pub stage: Stage,
    pub effects: Vec<Effect>,
    pub saved: Saved,
}

pub fn step(mut stage: Stage, action: Action) -> Step {
    let mut effects = Vec::new();
    match action {
        Action::Account {
            terminals: sessions,
            selected,
            pins,
        } => {
            stage = Stage {
                layout: stage.layout,
                waiting: sessions.clone(),
                waiting_selected: selected,
                saved_order: sessions,
                pins,
                ..Stage::default()
            };
        }
        Action::Sessions { sessions } => stage.follow_list(&sessions, &mut effects),
        Action::Show {
            id,
            origin,
            shows_canvas,
        } => stage.show(&id, origin, shows_canvas, &mut effects),
        Action::Select { id } => stage.pick(&id),
        Action::Dismiss { id } => stage.dismiss(&id),
        Action::Step { offset } => stage.go(offset),
        Action::Layout { layout } => stage.lay_out(layout, &mut effects),
        Action::Focus { id } => {
            stage.choose(&id);
            let alone = stage.canvas.is_some() || stage.focused.as_deref() == Some(id.as_str());
            stage.lay_out(
                if alone { Layout::Grid } else { Layout::Single },
                &mut effects,
            );
        }
        Action::Canvas { id, shows_canvas } => {
            stage.note_canvas(&id, shows_canvas);
            stage.choose(&id);
            stage.focused = Some(id.clone());
            stage.canvases_left_open.remove(&id);
            if shows_canvas {
                stage.canvas = Some(id);
                stage.awaited_canvas = None;
            } else {
                stage.awaited_canvas = Some(id);
            }
        }
        Action::HideCanvas => stage.hide_canvas(),
        Action::Pin { id, origin } => {
            if stage.pins.contains(&id) {
                stage.pins.retain(|pin| *pin != id);
                stage.pin_origins.remove(&id);
            } else {
                stage.pin_origins.insert(id.clone(), origin);
                stage.pins.push(id);
            }
        }
        Action::ArrangePins { ids } => stage.arrange_pins(&ids),
        Action::Move { id, target } => stage.move_tile(&id, &target),
        Action::Closing { id } => {
            stage.closing.insert(id);
        }
        Action::NotClosing { id } => {
            stage.closing.remove(&id);
        }
        Action::KeepShown => stage.keep_shown(),
    }
    let saved = stage.saved();
    Step {
        stage,
        effects,
        saved,
    }
}

impl Stage {
    fn single(&self) -> bool {
        self.layout == Layout::Single
    }

    fn on_stage(&self, id: &str) -> bool {
        self.staged.iter().any(|staged| staged == id)
    }

    fn select(&mut self, id: Option<String>) {
        if let Some(id) = &id {
            self.looks.retain(|looked| looked != id);
            self.looks.push(id.clone());
        }
        self.selected = id;
    }

    fn keep_shown(&mut self) {
        if self.selected.is_some() {
            self.waiting_selected = None;
            self.stand_in = None;
        }
    }

    fn choose(&mut self, id: &str) {
        self.select(Some(id.to_owned()));
        self.keep_shown();
    }

    fn pick(&mut self, id: &str) {
        self.choose(id);
        if self.single() && self.on_stage(id) {
            self.stand_alone(id);
        }
    }

    fn stand_alone(&mut self, id: &str) {
        self.focused = Some(id.to_owned());
        self.follow_canvas(id);
    }

    fn note_canvas(&mut self, id: &str, shows: bool) {
        if shows {
            self.showing.insert(id.to_owned());
        } else {
            self.showing.remove(id);
        }
    }

    fn hide_canvas(&mut self) {
        self.canvas = None;
        if self.layout == Layout::Grid {
            self.focused = None;
        }
    }

    /// The canvas goes with the person to a session only when a canvas is open now, or when they
    /// left the canvas of that session open.
    fn follow_canvas(&mut self, id: &str) {
        if self.canvas.as_deref() == Some(id) {
            return;
        }
        let back = self.canvases_left_open.remove(id);
        if let Some(open) = self.canvas.clone() {
            self.canvases_left_open.insert(open);
        }
        if self.showing.contains(id) && (back || self.canvas.is_some()) {
            self.canvas = Some(id.to_owned());
        } else {
            self.hide_canvas();
        }
    }

    fn show(&mut self, id: &str, origin: Origin, shows_canvas: bool, effects: &mut Vec<Effect>) {
        if !self.on_stage(id) && self.staged.len() >= MOST {
            let Some(leaving) = self.making_room() else {
                effects.push(Effect::Full);
                return;
            };
            self.dismiss(&leaving);
            effects.push(Effect::MadeRoom { id: leaving });
        }
        self.note_canvas(id, shows_canvas);
        self.origins.insert(id.to_owned(), origin);
        self.choose(id);
        if !self.on_stage(id) {
            self.staged.push(id.to_owned());
        }
        if self.single() || self.focused.is_some() {
            self.stand_alone(id);
        }
    }

    /// While one session stands alone, the others are out of sight, so the one that the person
    /// looked at least makes room. A grid shows them all, and none of them leaves by itself.
    fn making_room(&self) -> Option<String> {
        if !self.single() && self.focused.is_none() {
            return None;
        }
        let active = self.focused.as_ref().or(self.selected.as_ref());
        self.staged
            .iter()
            .filter(|id| Some(*id) != active)
            .min_by_key(|id| {
                self.looks
                    .iter()
                    .position(|looked| looked == *id)
                    .map_or(0, |place| place + 1)
            })
            .cloned()
    }

    fn dismiss(&mut self, id: &str) {
        self.looks.retain(|looked| looked != id);
        self.staged.retain(|staged| staged != id);
        self.origins.remove(id);
        if self.waiting_selected.as_deref() == Some(id) {
            self.waiting_selected = None;
        }
        self.canvases_left_open.remove(id);
        if self.canvas.as_deref() == Some(id) {
            self.hide_canvas();
        }
        if self.selected.as_deref() == Some(id) {
            let alone = self.focused.as_deref() == Some(id) || self.single();
            self.select(self.staged.first().cloned());
            if alone && let Some(next) = self.selected.clone() {
                self.stand_alone(&next);
            }
        }
        if self.focused.as_deref() == Some(id) {
            self.focused = None;
        }
    }

    fn go(&mut self, offset: i64) {
        let Ok(count) = i64::try_from(self.staged.len()) else {
            return;
        };
        if count == 0 {
            return;
        }
        let index = self
            .selected
            .as_ref()
            .and_then(|selected| self.staged.iter().position(|staged| staged == selected))
            .and_then(|index| i64::try_from(index).ok())
            .unwrap_or(0);
        let Ok(place) = usize::try_from((index + offset).rem_euclid(count)) else {
            return;
        };
        let next = self.staged[place].clone();
        self.choose(&next);
        if self.single() || self.focused.is_some() {
            self.stand_alone(&next);
        }
    }

    fn lay_out(&mut self, layout: Layout, effects: &mut Vec<Effect>) {
        self.layout = layout;
        match layout {
            Layout::Grid => {
                if let Some(open) = self.canvas.clone() {
                    effects.push(Effect::CanvasClosed { id: open });
                    self.hide_canvas();
                }
                self.focused = None;
            }
            Layout::Single => {
                let shown = self
                    .selected
                    .clone()
                    .filter(|selected| self.on_stage(selected))
                    .or_else(|| self.staged.first().cloned());
                if let Some(id) = shown {
                    self.select(Some(id.clone()));
                    self.stand_alone(&id);
                }
            }
        }
    }

    fn arrange_pins(&mut self, ids: &[String]) {
        let mut arranged = Vec::new();
        for id in ids {
            if self.pins.contains(id) && !arranged.contains(id) {
                arranged.push(id.clone());
            }
        }
        self.pins.retain(|pin| !arranged.contains(pin));
        self.pins.extend(arranged);
    }

    fn move_tile(&mut self, id: &str, target: &str) {
        let place = |wanted: &str| self.staged.iter().position(|staged| staged == wanted);
        let (Some(from), Some(to)) = (place(id), place(target)) else {
            return;
        };
        if from == to {
            return;
        }
        let moved = self.staged.remove(from);
        self.staged.insert(to, moved);
        self.pick(id);
    }

    fn follow_list(&mut self, sessions: &[Listed], effects: &mut Vec<Effect>) {
        let listed = |id: &str| sessions.iter().find(|session| session.id == id);
        let mut here = BTreeMap::new();
        for session in sessions.iter().filter(|session| session.local) {
            if let Some(before) = &session.restored_from {
                here.entry(before.as_str()).or_insert(session);
            }
        }
        // This computer knows the sessions that it restored, also before the server names their
        // computer. Another computer's restart must have the owner and the computer of the session
        // before it, so that nobody else's session takes its place.
        let restart = |id: &str, origin: Option<&Origin>| {
            here.get(id).copied().or_else(|| {
                let origin = origin?;
                sessions.iter().find(|session| {
                    session.restored_from.as_deref() == Some(id) && session.origin() == *origin
                })
            })
        };
        let now =
            |id: &String| restart(id, None).map_or_else(|| id.clone(), |next| next.id.clone());
        self.waiting = self.waiting.iter().map(now).collect();
        self.waiting_selected = self.waiting_selected.as_ref().map(now);

        for place in (0..self.staged.len()).rev() {
            let id = self.staged[place].clone();
            if let Some(session) = listed(&id) {
                self.origins.insert(id.clone(), session.origin());
                if restart(&id, Some(&session.origin())).is_none() {
                    continue;
                }
            }
            if self.origins.contains_key(&id) {
                self.depart(&id, place);
            } else {
                self.dismiss(&id);
            }
        }

        for id in &self.pins {
            if let Some(session) = listed(id) {
                self.pin_origins.insert(id.clone(), session.origin());
            }
        }
        let mut pins = Vec::new();
        for id in &self.pins {
            let next = if listed(id).is_some() {
                id.clone()
            } else {
                restart(id, self.pin_origins.get(id))
                    .map_or_else(|| id.clone(), |next| next.id.clone())
            };
            if !pins.contains(&next) {
                pins.push(next);
            }
        }
        for id in &pins {
            if let Some(session) = listed(id) {
                self.pin_origins.insert(id.clone(), session.origin());
            }
        }
        self.pin_origins.retain(|id, _| pins.contains(id));
        self.pins = pins;

        self.showing = sessions
            .iter()
            .filter(|session| session.shows_canvas)
            .map(|session| session.id.clone())
            .collect();
        if self
            .canvas
            .as_ref()
            .is_some_and(|id| !self.showing.contains(id))
        {
            self.hide_canvas();
        }
        if let Some(id) = self
            .awaited_canvas
            .clone()
            .filter(|id| self.showing.contains(id))
        {
            self.awaited_canvas = None;
            if self.focused.as_deref() == Some(id.as_str()) {
                self.canvas = Some(id);
            }
        }
        self.canvases_left_open.retain(|id| listed(id).is_some());
        self.closing.retain(|id| listed(id).is_some());

        let mut arrived = Vec::new();
        for departure in self.departures.clone().into_iter().rev() {
            let Some(next) = restart(&departure.id, Some(&departure.origin)) else {
                continue;
            };
            self.departures.retain(|kept| kept.id != departure.id);
            if next.hidden || self.on_stage(&next.id) || self.staged.len() >= MOST {
                continue;
            }
            self.staged
                .insert(departure.place.min(self.staged.len()), next.id.clone());
            self.origins.insert(next.id.clone(), next.origin());
            if departure.selected && (self.selected.is_none() || self.selected == self.stand_in) {
                self.stand_in = None;
                self.select(Some(next.id.clone()));
                if self.single() {
                    self.stand_alone(&next.id);
                }
            }
            arrived.push(next.id.clone());
        }

        let restored = self
            .waiting
            .iter()
            .filter(|id| listed(id).is_some_and(|session| !session.hidden))
            .take(MOST.saturating_sub(self.staged.len()))
            .cloned()
            .collect::<Vec<_>>();
        self.waiting.retain(|id| listed(id).is_none());
        let rank = |id: &String| self.saved_order.iter().position(|saved| now(saved) == *id);
        let mut staged = std::mem::take(&mut self.staged);
        for id in &restored {
            if staged.contains(id) {
                continue;
            }
            let place = staged
                .iter()
                .position(|other| rank(other) > rank(id))
                .unwrap_or(staged.len());
            staged.insert(place, id.clone());
        }
        self.staged = staged;
        for id in &restored {
            if let Some(session) = listed(id) {
                self.origins.insert(id.clone(), session.origin());
            }
        }
        self.select_after(!restored.is_empty());
        arrived.extend(restored);
        if !arrived.is_empty() {
            effects.push(Effect::Arrived { ids: arrived });
        }
    }

    fn depart(&mut self, id: &str, place: usize) {
        let origin = self.origins.get(id).cloned().unwrap_or_default();
        if !self.closing.remove(id) {
            let selected = self.selected.as_deref() == Some(id);
            self.departures.push(Departure {
                id: id.to_owned(),
                origin,
                place,
                selected: selected && self.stand_in.as_deref() != Some(id),
            });
            let extra = self.departures.len().saturating_sub(MOST_DEPARTURES);
            self.departures.drain(..extra);
            if selected {
                self.selected = None;
            }
        }
        self.dismiss(id);
    }

    fn select_after(&mut self, restored: bool) {
        if let Some(target) = self
            .waiting_selected
            .clone()
            .filter(|target| self.on_stage(target))
        {
            self.choose(&target);
            if self.single() {
                self.stand_alone(&target);
            }
        } else if self.selected.is_none() && restored {
            self.select(self.staged.first().cloned());
        }
        if self.single() && self.focused.is_none() {
            let shown = self
                .selected
                .clone()
                .filter(|selected| self.on_stage(selected))
                .or_else(|| self.staged.first().cloned());
            if let Some(target) = shown {
                if self.selected.as_ref() != Some(&target) {
                    self.stand_in = Some(target.clone());
                }
                self.select(Some(target.clone()));
                self.stand_alone(&target);
            }
        }
    }

    fn saved(&self) -> Saved {
        let mut sessions = self.staged.clone();
        sessions.extend(self.waiting.iter().filter(|id| !self.on_stage(id)).cloned());
        sessions.truncate(MOST_SAVED_SESSIONS);
        Saved {
            terminals: sessions,
            selected: self
                .waiting_selected
                .clone()
                .or_else(|| self.selected.clone()),
            pins: self.pins[self.pins.len().saturating_sub(MOST_SAVED_PINS)..].to_vec(),
        }
    }
}

#[cfg(test)]
mod tests;
