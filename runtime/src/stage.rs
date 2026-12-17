use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

pub const MOST: usize = 6;
const MOST_DEPARTURES: usize = 64;
const MOST_SAVED_SESSIONS: usize = 64;
const MOST_SAVED_PINS: usize = 32;
const MOST_SAVED_FOLDERS: usize = 128;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Layout {
    #[default]
    Single,
    Grid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Reading {
    Unread,
    Read,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Stage {
    pub staged: Vec<String>,
    pub selected: Option<String>,
    pub focused: Option<String>,
    pub layout: Layout,
    pub canvas: Option<String>,
    pub unreads: BTreeSet<String>,
    reading: Option<Reading>,
    pub pins: Vec<String>,
    pub folder_order: Vec<String>,
    looks: Vec<String>,
    waiting: Vec<String>,
    waiting_selected: Option<Selection>,
    saved_order: Vec<String>,
    canvases_left_open: BTreeSet<String>,
    departures: Vec<Departure>,
    closing: BTreeSet<String>,
    origins: BTreeMap<String, Origin>,
    showing: BTreeSet<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Origin {
    pub owner: Option<String>,
    pub host: Option<String>,
}

impl Origin {
    fn identity(&self) -> Option<(&str, &str)> {
        let owner = self.owner.as_deref()?;
        let host = self.host.as_deref()?;
        (!owner.is_empty() && !host.is_empty()).then_some((owner, host))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Selection {
    id: String,
    canvas_open: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Departure {
    id: String,
    place: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Listed {
    pub id: String,
    pub owner: Option<String>,
    pub host: Option<String>,
    pub local: bool,
    pub hidden: bool,
    pub restored_from: Option<String>,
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
    Account(Saved),
    Sessions {
        sessions: Vec<Listed>,
    },
    Unreads {
        ids: Option<BTreeSet<String>>,
        viewing: Option<String>,
    },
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
    Dismiss {
        id: String,
    },
    Step {
        offset: i64,
    },
    Layout {
        layout: Layout,
    },
    Focus {
        id: String,
    },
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
    ArrangePins {
        ids: Vec<String>,
    },
    ArrangeFolders {
        keys: Vec<String>,
    },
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
    KeepShown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Effect {
    MadeRoom { id: String },
    Arrived { ids: Vec<String> },
    CanvasClosed { id: String },
    Full,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Saved {
    pub terminals: Vec<String>,
    pub origins: BTreeMap<String, Origin>,
    pub selected: Option<String>,
    pub canvas_open: bool,
    pub pins: Vec<String>,
    pub folder_order: Vec<String>,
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
    let membership_changed = matches!(
        action,
        Action::Account(_)
            | Action::Sessions { .. }
            | Action::Show { .. }
            | Action::Dismiss { .. }
            | Action::Pin { .. }
    );
    match action {
        Action::Account(Saved {
            terminals: sessions,
            origins,
            selected,
            canvas_open,
            pins,
            folder_order,
        }) => {
            stage = Stage {
                layout: stage.layout,
                waiting: sessions.clone(),
                waiting_selected: selected.map(|id| Selection { id, canvas_open }),
                saved_order: sessions,
                origins,
                pins,
                folder_order,
                ..Stage::default()
            };
        }
        Action::Sessions { sessions } => stage.follow_list(&sessions, &mut effects),
        Action::Unreads { ids, viewing } => stage.group_unreads(ids, viewing),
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
            stage.show_canvas(&id);
        }
        Action::HideCanvas => stage.close_canvas(),
        Action::Pin { id, origin } => {
            if stage.pins.contains(&id) {
                stage.pins.retain(|pin| *pin != id);
            } else {
                stage.origins.entry(id.clone()).or_insert(origin);
                stage.pins.push(id);
            }
        }
        Action::ArrangePins { ids } => stage.arrange_pins(&ids),
        Action::ArrangeFolders { keys } => stage.arrange_folders(&keys),
        Action::Move { id, target } => stage.move_tile(&id, &target),
        Action::Closing { id } => {
            stage.closing.insert(id);
        }
        Action::NotClosing { id } => {
            stage.closing.remove(&id);
        }
        Action::KeepShown => stage.keep_shown(),
    }
    if membership_changed {
        stage.origins.retain(|id, _| {
            stage.staged.contains(id)
                || stage.waiting.contains(id)
                || stage.pins.contains(id)
                || stage.departures.iter().any(|departure| &departure.id == id)
        });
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

    fn leave_unreads(&mut self) {
        if self.reading.take() == Some(Reading::Read)
            && let Some(previous) = &self.selected
        {
            self.unreads.remove(previous);
        }
    }

    fn select(&mut self, id: Option<String>) {
        if self.selected != id {
            self.leave_unreads();
        }
        if let Some(id) = &id {
            self.looks.retain(|looked| looked != id);
            self.looks.push(id.clone());
        }
        self.selected = id;
    }

    fn keep_shown(&mut self) {
        if self.selected.is_some() {
            self.waiting_selected = None;
        }
    }

    fn choose(&mut self, id: &str) {
        self.select(Some(id.to_owned()));
        if self.reading.is_none() && self.unreads.contains(id) {
            self.reading = Some(Reading::Unread);
        }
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

    fn show_canvas(&mut self, id: &str) {
        self.choose(id);
        self.focused = Some(id.to_owned());
        self.canvases_left_open.remove(id);
        self.canvas = Some(id.to_owned());
    }

    fn close_canvas(&mut self) {
        if let Some(target) = &mut self.waiting_selected {
            target.canvas_open = false;
        }
        self.hide_canvas();
    }

    fn hide_canvas(&mut self) {
        self.canvas = None;
        if self.layout == Layout::Grid {
            self.focused = None;
        }
    }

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
        if self
            .waiting_selected
            .as_ref()
            .is_some_and(|target| target.id == id)
        {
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
                }
                self.close_canvas();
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
        let mut seen = BTreeSet::new();
        let arranged = ids
            .iter()
            .filter(|id| self.pins.contains(id) && seen.insert(id.as_str()))
            .collect::<Vec<_>>();
        self.pins
            .sort_by_key(|id| seen.contains(id.as_str()) || self.unreads.contains(id));
        let slots = self.pins.iter_mut().filter(|id| seen.contains(id.as_str()));
        for (slot, moved) in slots.zip(arranged) {
            slot.clone_from(moved);
        }
    }

    fn arrange_folders(&mut self, keys: &[String]) {
        let mut arranged = Vec::new();
        for key in keys {
            if !key.is_empty() && !arranged.contains(key) {
                arranged.push(key.clone());
            }
        }
        if arranged.is_empty() {
            return;
        }
        let mut moved = arranged.iter();
        let mut insert = self.folder_order.len();
        for (at, slot) in self.folder_order.iter_mut().enumerate() {
            if arranged.contains(slot)
                && let Some(key) = moved.next()
            {
                slot.clone_from(key);
                insert = at + 1;
            }
        }
        self.folder_order.splice(insert..insert, moved.cloned());
        while self.folder_order.len() > MOST_SAVED_FOLDERS {
            if let Some(victim) = self
                .folder_order
                .iter()
                .rposition(|key| !arranged.contains(key))
            {
                self.folder_order.remove(victim);
            } else {
                self.folder_order.truncate(MOST_SAVED_FOLDERS);
                break;
            }
        }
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

    fn group_unreads(&mut self, ids: Option<BTreeSet<String>>, viewing: Option<String>) {
        let Some(mut unreads) = ids else {
            self.unreads.clear();
            self.reading = None;
            return;
        };
        if let Some(id) = &self.selected
            && (self.reading.is_some() || self.selected == viewing)
            && self.unreads.contains(id)
        {
            self.reading = Some(if unreads.insert(id.clone()) {
                Reading::Read
            } else {
                Reading::Unread
            });
        }
        self.unreads = unreads;
    }

    fn follow_list(&mut self, sessions: &[Listed], effects: &mut Vec<Effect>) {
        let mut by_id = BTreeMap::new();
        let mut local = BTreeMap::new();
        let mut remote = BTreeMap::new();
        for session in sessions {
            by_id.insert(session.id.as_str(), session);
            if let Some(before) = session.restored_from.as_deref() {
                if session.local {
                    local.entry(before).or_insert(session);
                } else if let (Some(owner), Some(host)) =
                    (session.owner.as_deref(), session.host.as_deref())
                {
                    remote.entry((before, owner, host)).or_insert(session);
                }
            }
        }
        let listed = |id: &str| by_id.get(id).copied();
        let restart = |id: &str, origin: Option<&Origin>| {
            local.get(id).copied().or_else(|| {
                let (owner, host) = origin?.identity()?;
                remote.get(&(id, owner, host)).copied()
            })
        };
        let remap = |id: &mut String| {
            if let Some(next) = restart(id, self.origins.get(id)) {
                id.clone_from(&next.id);
            }
        };
        self.waiting.iter_mut().for_each(remap);
        self.saved_order.iter_mut().for_each(remap);
        if let Some(target) = &mut self.waiting_selected {
            remap(&mut target.id);
        }

        for place in (0..self.staged.len()).rev() {
            let id = self.staged[place].clone();
            if let Some(session) = listed(&id) {
                self.origins.insert(id.clone(), session.origin());
                if restart(&id, self.origins.get(&id)).is_none() {
                    continue;
                }
            }
            if self.origins.contains_key(&id) {
                self.depart(&id, place);
            } else {
                self.dismiss(&id);
            }
        }

        let mut pins = Vec::with_capacity(self.pins.len());
        for id in &self.pins {
            let next = restart(id, self.origins.get(id)).or_else(|| listed(id));
            let pinned = if let Some(session) = next {
                self.origins.insert(session.id.clone(), session.origin());
                &session.id
            } else {
                id
            };
            if !pins.contains(pinned) {
                pins.push(pinned.clone());
            }
        }
        self.pins = pins;

        self.showing = sessions
            .iter()
            .filter(|session| session.shows_canvas)
            .map(|session| session.id.clone())
            .collect();
        self.canvases_left_open.retain(|id| listed(id).is_some());
        self.closing.retain(|id| listed(id).is_some());

        let mut arrived = Vec::new();
        for departure in self.departures.clone().into_iter().rev() {
            let Some(next) = restart(&departure.id, self.origins.get(&departure.id)) else {
                continue;
            };
            self.departures.retain(|kept| kept.id != departure.id);
            if next.hidden || self.on_stage(&next.id) || self.staged.len() >= MOST {
                continue;
            }
            self.staged
                .insert(departure.place.min(self.staged.len()), next.id.clone());
            self.origins.insert(next.id.clone(), next.origin());
            if let Some(target) = &mut self.waiting_selected
                && target.id == departure.id
            {
                target.id = next.id.clone();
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
        Self::include_in_order(&mut self.staged, &restored, &self.saved_order);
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
        if self.selected.as_deref() == Some(id) {
            self.leave_unreads();
        }
        if self.closing.remove(id) {
            self.dismiss(id);
            return;
        }
        self.departures.push(Departure {
            id: id.to_owned(),
            place,
        });
        let extra = self.departures.len().saturating_sub(MOST_DEPARTURES);
        self.departures.drain(..extra);
        let selected = self.selected.take_if(|selected| selected == id);
        let canvas_open = self.canvas.as_deref() == Some(id);
        self.dismiss(id);
        if let Some(id) = selected {
            self.waiting_selected
                .get_or_insert(Selection { id, canvas_open });
        }
    }

    fn select_after(&mut self, restored: bool) {
        if let Some(target) = self.waiting_selected.take() {
            if self.on_stage(&target.id) {
                if target.canvas_open {
                    self.show_canvas(&target.id);
                } else {
                    self.pick(&target.id);
                }
            } else if self.waiting.contains(&target.id)
                || self.departures.iter().any(|d| d.id == target.id)
            {
                self.waiting_selected = Some(target);
            }
        }
        if self.selected.is_none() && restored {
            self.select(self.staged.first().cloned());
        }
        if self.single() && self.focused.is_none() {
            let shown = self
                .selected
                .clone()
                .filter(|selected| self.on_stage(selected))
                .or_else(|| self.staged.first().cloned());
            if let Some(target) = shown {
                self.select(Some(target.clone()));
                self.stand_alone(&target);
            }
        }
    }

    fn include_in_order(staged: &mut Vec<String>, pending: &[String], order: &[String]) {
        if pending.is_empty() {
            return;
        }
        let ranks: BTreeMap<_, _> = order.iter().enumerate().map(|(i, id)| (id, i)).collect();
        for id in pending {
            if staged.contains(id) {
                continue;
            }
            let rank = ranks.get(id);
            let place = staged
                .iter()
                .position(|other| ranks.get(other) > rank)
                .unwrap_or(staged.len());
            staged.insert(place, id.clone());
        }
    }

    fn saved(&self) -> Saved {
        let mut sessions = self.staged.clone();
        Self::include_in_order(&mut sessions, &self.waiting, &self.saved_order);
        let mut selected = self.canvas.as_ref().or(self.selected.as_ref());
        let mut canvas_open = self.canvas.is_some();
        if let Some(target) = &self.waiting_selected {
            if target.canvas_open
                && let Some(departure) = self.departures.iter().find(|d| d.id == target.id)
            {
                sessions.insert(departure.place.min(sessions.len()), target.id.clone());
            }
            if sessions.contains(&target.id) {
                selected = Some(&target.id);
                canvas_open = target.canvas_open;
            }
        }
        sessions.truncate(MOST_SAVED_SESSIONS);
        let pins = self.pins[self.pins.len().saturating_sub(MOST_SAVED_PINS)..].to_vec();
        let origins = sessions
            .iter()
            .chain(&pins)
            .filter_map(|id| {
                let origin = self.origins.get(id)?;
                origin.identity()?;
                Some((id.clone(), origin.clone()))
            })
            .collect();
        Saved {
            origins,
            terminals: sessions,
            selected: selected.cloned(),
            canvas_open,
            pins,
            folder_order: self.folder_order[..self.folder_order.len().min(MOST_SAVED_FOLDERS)]
                .to_vec(),
        }
    }
}

#[cfg(test)]
mod tests;
