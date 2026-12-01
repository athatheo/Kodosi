//! One person's notebook on one device. Views read and edit it through [`Notes::frame`]. Whatever
//! syncs units between the person's devices takes the next unit to send from [`Notes::push`] and
//! passes each unit that arrives to [`Notes::fetched`].

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    io,
    ops::Bound,
    path::Path,
};

use crate::{
    body::{Body, OPEN, task},
    book::{self, PAGES, PageEntry, Unit},
    contract::{LeafState, MOST_NAME_CHARS, MOST_PAGES, ToNotes, ToView},
    date, merge,
    store::{Replica, Store},
};

/// Maximum size of one encoded unit, so that it fits in what the devices exchange.
const MOST_UNIT_BYTES: usize = 30 * 1024;
const MOST_SUGGESTIONS: usize = 32;
/// How many past leaf revisions a notebook keeps, of all leaves and of one leaf, for edits made
/// against an older revision.
const MOST_PAST: usize = 96;
const MOST_PAST_OF_LEAF: usize = 12;
const MOST_PAST_LISTS: usize = 16;
/// How many pushes of one unit a notebook remembers while it does not know whether the others
/// accepted them.
const MOST_UNANSWERED: usize = 4;

struct Edit {
    seq: u32,
    base: u32,
    was: Option<String>,
    text: String,
    ink: Option<BTreeMap<String, crate::Ink>>,
}

/// A unit to send to the other devices, as the replacement for version `expected`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Push {
    pub unit: String,
    pub expected: u64,
    pub bytes: Vec<u8>,
}

#[derive(Debug)]
pub struct Notes {
    store: Store,
    units: BTreeMap<String, Replica>,
    revs: BTreeMap<String, u32>,
    past: VecDeque<(String, u32, Body)>,
    past_pages: VecDeque<(u32, Vec<PageEntry>)>,
    views: BTreeSet<String>,
    suggestions: Vec<String>,
    sending: Option<(String, Unit)>,
    pushed_last: String,
    refused: BTreeMap<String, Unit>,
    full: bool,
}

impl Notes {
    pub fn open(folder: &Path) -> io::Result<Self> {
        let (store, mut units) = Store::open(folder)?;
        units.retain(|name, _| Unit::blank(name).is_some());
        Ok(Self {
            store,
            units,
            revs: BTreeMap::new(),
            past: VecDeque::new(),
            past_pages: VecDeque::new(),
            views: BTreeSet::new(),
            suggestions: Vec::new(),
            sending: None,
            pushed_last: String::new(),
            refused: BTreeMap::new(),
            full: false,
        })
    }

    /// Handles a message from a view and returns the resulting messages for the views.
    pub fn frame(&mut self, frame: &str) -> io::Result<Vec<String>> {
        let Ok(message) = serde_json::from_str::<ToNotes>(frame) else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        match message {
            ToNotes::Open { view, today } => {
                if !date::is_day(&today) {
                    return Ok(Vec::new());
                }
                self.views.insert(view.clone());
                self.carry(&today, &mut out)?;
                let mut leaves: Vec<LeafState> = self
                    .pages()
                    .iter()
                    .map(|page| self.state(&format!("page:{}", page.id)))
                    .collect();
                leaves.extend(self.week(&today));
                out.insert(
                    0,
                    ToView::Book {
                        to: view,
                        rev: self.rev(PAGES),
                        pages: self.pages(),
                        suggestions: self.suggestions.clone(),
                        leaves,
                        full: self.full,
                    },
                );
            }
            ToNotes::Week { view, monday } => {
                if date::monday(&monday).as_deref() == Some(monday.as_str()) {
                    let leaves = self.week(&monday);
                    out.push(ToView::Week {
                        to: view,
                        monday,
                        leaves,
                    });
                }
            }
            ToNotes::Edit {
                view,
                leaf,
                seq,
                base,
                was,
                text,
                ink,
            } => {
                let mine = Edit {
                    seq,
                    base,
                    was,
                    text,
                    ink,
                };
                self.edit(view, &leaf, mine, &mut out)?;
            }
            ToNotes::Pages { view, base, pages } => self.list(&view, base, pages, &mut out)?,
            ToNotes::Close { view } => {
                self.views.remove(&view);
            }
        }
        Ok(out
            .iter()
            .filter_map(|message| serde_json::to_string(message).ok())
            .collect())
    }

    /// Sets the names that the views suggest for a new page.
    pub fn suggest(&mut self, mut names: Vec<String>) -> Vec<String> {
        names.truncate(MOST_SUGGESTIONS);
        if names == self.suggestions {
            return Vec::new();
        }
        self.suggestions.clone_from(&names);
        self.said(&[ToView::Suggestions { names }])
    }

    /// Sets whether the other devices have room for more of the notebook, which the views tell the
    /// person.
    pub fn full(&mut self, full: bool) -> Vec<String> {
        if full == self.full {
            return Vec::new();
        }
        self.full = full;
        self.said(&[ToView::Room { full }])
    }

    /// Returns the next unit that the other devices do not have yet. Only one push is in flight
    /// at a time, and it ends with [`Self::pushed`], [`Self::dropped`], or [`Self::fetched`] of
    /// the same unit. Units are picked round-robin, so one that the others keep rejecting does
    /// not block the rest.
    pub fn push(&mut self) -> io::Result<Option<Push>> {
        if self.sending.is_some() {
            return Ok(None);
        }
        let after = (Bound::Excluded(self.pushed_last.as_str()), Bound::Unbounded);
        let Some(name) = self
            .units
            .range::<str, _>(after)
            .chain(self.units.iter())
            .find(|(name, replica)| {
                replica.dirty && self.refused.get(*name) != Some(&replica.local)
            })
            .map(|(name, _)| name.clone())
        else {
            return Ok(None);
        };
        let Some(replica) = self.units.get_mut(&name) else {
            return Ok(None);
        };
        // The reply may never arrive, even across a restart, so the push is persisted before it is
        // sent.
        if !replica.unanswered.contains(&replica.local) {
            let mut next = replica.clone();
            if next.unanswered.len() == MOST_UNANSWERED {
                next.unanswered.remove(0);
            }
            next.unanswered.push(next.local.clone());
            self.store.keep(&name, &next)?;
            *replica = next;
        }
        self.sending = Some((name.clone(), replica.local.clone()));
        self.pushed_last.clone_from(&name);
        Ok(Some(Push {
            unit: name,
            expected: replica.version,
            bytes: replica.local.encode(),
        }))
    }

    /// The others accepted the push in flight as version `version`.
    pub fn pushed(&mut self, version: u64) -> io::Result<()> {
        let Some((name, sent)) = self.sending.take() else {
            return Ok(());
        };
        let Some(replica) = self.units.get_mut(&name) else {
            return Ok(());
        };
        let mut next = replica.clone();
        next.unanswered.clear();
        next.version = version;
        next.dirty = next.local != sent;
        next.base = next.dirty.then_some(sent);
        self.store.keep(&name, &next)?;
        *replica = next;
        Ok(())
    }

    /// The push in flight got no reply, or the others rejected it. With `again`, the unit is
    /// retried later; without it, only after it changes here or on another device. A push that
    /// got no reply may still have arrived, so [`Self::fetched`] recognizes it when it comes back.
    pub fn dropped(&mut self, again: bool) -> io::Result<()> {
        let Some((name, sent)) = self.sending.take() else {
            return Ok(());
        };
        if again {
            return Ok(());
        }
        let Some(replica) = self.units.get_mut(&name) else {
            return Ok(());
        };
        if replica.unanswered.contains(&sent) {
            let mut next = replica.clone();
            next.unanswered.retain(|unanswered| unanswered != &sent);
            self.store.keep(&name, &next)?;
            *replica = next;
        }
        self.refused.insert(name, sent);
        Ok(())
    }

    /// Applies a unit as the other devices have it. A version no newer than the one this device
    /// knows is ignored, so a duplicate or late delivery is harmless. A version that is one of
    /// this device's own pushes counts as accepted: what the person wrote after it stays as it is.
    pub fn fetched(&mut self, unit: &str, version: u64, bytes: &[u8]) -> io::Result<Vec<String>> {
        let Some(blank) = Unit::blank(unit) else {
            return Ok(Vec::new());
        };
        let Some(theirs) = Unit::decode(bytes) else {
            return Ok(Vec::new());
        };
        if std::mem::discriminant(&theirs) != std::mem::discriminant(&blank) {
            return Ok(Vec::new());
        }
        let mut next = self
            .units
            .get(unit)
            .cloned()
            .unwrap_or_else(|| Replica::new(blank));
        if version <= next.version {
            return Ok(Vec::new());
        }
        let sent = std::mem::take(&mut next.unanswered);
        let before = next.local.clone();
        if !next.dirty {
            next.local.clone_from(&theirs);
        } else if !sent.contains(&theirs) {
            let base = next
                .base
                .clone()
                .unwrap_or_else(|| Unit::shared(&next.local, &theirs));
            next.local = Unit::merged(&base, &next.local, &theirs);
        }
        next.version = version;
        next.dirty = next.local != theirs;
        next.base = next.dirty.then_some(theirs);
        self.store.keep(unit, &next)?;
        let after = next.local.clone();
        self.units.insert(unit.to_owned(), next);
        self.sending.take_if(|(name, _)| name == unit);
        self.refused.remove(unit);
        let mut out = Vec::new();
        self.changed(unit, &before, &after, &mut out)?;
        Ok(self.said(&out))
    }

    /// The other side lost its copy, or was replaced by a different one, so every unit with
    /// content is pushed again.
    pub fn start_over(&mut self) -> io::Result<()> {
        self.sending = None;
        self.refused.clear();
        for (name, replica) in &mut self.units {
            let mut next = replica.clone();
            next.unanswered.clear();
            next.version = 0;
            next.base = None;
            next.dirty = !next.local.is_blank();
            self.store.keep(name, &next)?;
            *replica = next;
        }
        Ok(())
    }

    pub fn versions(&self) -> impl Iterator<Item = (&str, u64)> {
        self.units
            .iter()
            .map(|(name, replica)| (name.as_str(), replica.version))
    }

    fn said(&self, out: &[ToView]) -> Vec<String> {
        if self.views.is_empty() {
            return Vec::new();
        }
        out.iter()
            .filter_map(|message| serde_json::to_string(message).ok())
            .collect()
    }

    fn rev(&self, of: &str) -> u32 {
        self.revs.get(of).copied().unwrap_or(1)
    }

    fn pages(&self) -> Vec<PageEntry> {
        match self.units.get(PAGES).map(|replica| &replica.local) {
            Some(Unit::Pages { pages }) => pages.clone(),
            _ => Vec::new(),
        }
    }

    fn body(&self, leaf: &str) -> Body {
        let Some((unit, day)) = book::unit_of(leaf) else {
            return Body::default();
        };
        match (self.units.get(&unit).map(|replica| &replica.local), day) {
            (Some(Unit::Page { body }), None) => body.clone(),
            (Some(Unit::Week { days }), Some(day)) => days.get(day).cloned().unwrap_or_default(),
            _ => Body::default(),
        }
    }

    fn state(&self, leaf: &str) -> LeafState {
        LeafState {
            leaf: leaf.to_owned(),
            rev: self.rev(leaf),
            body: self.body(leaf),
        }
    }

    fn week(&self, day: &str) -> Vec<LeafState> {
        let Some(monday) = date::monday(day) else {
            return Vec::new();
        };
        match self
            .units
            .get(&format!("week:{monday}"))
            .map(|replica| &replica.local)
        {
            Some(Unit::Week { days }) => days
                .keys()
                .map(|day| self.state(&format!("day:{day}")))
                .collect(),
            _ => Vec::new(),
        }
    }

    /// Writes a body into its unit and persists the unit. `Ok(false)` means nothing changed: the
    /// unit would exceed its size limit, or the leaf does not name a unit of the right kind.
    fn put(&mut self, leaf: &str, body: Body) -> io::Result<bool> {
        let Some((name, day)) = book::unit_of(leaf) else {
            return Ok(false);
        };
        let Some(blank) = Unit::blank(&name) else {
            return Ok(false);
        };
        let was = self.body(leaf);
        let mut next = self
            .units
            .get(&name)
            .cloned()
            .unwrap_or_else(|| Replica::new(blank));
        let mut local = next.local.clone();
        match (&mut local, day) {
            (Unit::Page { body: page }, None) => *page = body.clone(),
            (Unit::Week { days }, Some(day)) if body.is_blank() => {
                days.remove(day);
            }
            (Unit::Week { days }, Some(day)) => {
                days.insert(day.to_owned(), body.clone());
            }
            _ => return Ok(false),
        }
        if local == next.local {
            return Ok(true);
        }
        if local.encode().len() > MOST_UNIT_BYTES {
            return Ok(false);
        }
        if !next.dirty {
            next.base = (next.version > 0).then(|| next.local.clone());
        }
        next.local = local;
        next.dirty = true;
        self.store.keep(&name, &next)?;
        self.units.insert(name, next);
        self.turn(leaf, was, body);
        Ok(true)
    }

    /// Gives a leaf its next revision. The state it leaves is remembered as well, unless it
    /// already is, because a view may still send an edit made on it.
    fn turn(&mut self, leaf: &str, before: Body, after: Body) -> u32 {
        let rev = self.rev(leaf);
        if !self.past.iter().any(|(of, at, _)| of == leaf && *at == rev) {
            self.remember(leaf, rev, before);
        }
        self.revs.insert(leaf.to_owned(), rev + 1);
        self.remember(leaf, rev + 1, after);
        rev + 1
    }

    fn remember(&mut self, leaf: &str, rev: u32, body: Body) {
        let of_leaf = self.past.iter().filter(|(of, _, _)| of == leaf).count();
        let oldest = if of_leaf >= MOST_PAST_OF_LEAF {
            self.past.iter().position(|(of, _, _)| of == leaf)
        } else {
            (self.past.len() >= MOST_PAST).then_some(0)
        };
        if let Some(oldest) = oldest {
            self.past.remove(oldest);
        }
        self.past.push_back((leaf.to_owned(), rev, body));
    }

    fn at(&self, leaf: &str, rev: u32) -> Option<Body> {
        if rev == self.rev(leaf) {
            return Some(self.body(leaf));
        }
        self.past
            .iter()
            .find(|(of, at, _)| of == leaf && *at == rev)
            .map(|(_, _, body)| body.clone())
    }

    fn turn_list(&mut self, before: Vec<PageEntry>, after: Vec<PageEntry>) -> u32 {
        let rev = self.rev(PAGES);
        if !self.past_pages.iter().any(|(at, _)| *at == rev) {
            self.past_pages.push_back((rev, before));
        }
        self.revs.insert(PAGES.to_owned(), rev + 1);
        self.past_pages.push_back((rev + 1, after));
        while self.past_pages.len() > MOST_PAST_LISTS {
            self.past_pages.pop_front();
        }
        rev + 1
    }

    fn list_at(&self, rev: u32) -> Option<Vec<PageEntry>> {
        if rev == self.rev(PAGES) {
            return Some(self.pages());
        }
        self.past_pages
            .iter()
            .find(|(at, _)| *at == rev)
            .map(|(_, pages)| pages.clone())
    }

    /// A page removed from the list does not keep its content.
    fn forget(&mut self, before: &[PageEntry], after: &[PageEntry]) -> io::Result<()> {
        for gone in before
            .iter()
            .filter(|page| !after.iter().any(|kept| kept.id == page.id))
        {
            self.put(&format!("page:{}", gone.id), Body::default())?;
        }
        Ok(())
    }

    fn edit(
        &mut self,
        view: String,
        leaf: &str,
        edit: Edit,
        out: &mut Vec<ToView>,
    ) -> io::Result<()> {
        if book::unit_of(leaf).is_none() {
            return Ok(());
        }
        let now = self.body(leaf);
        let mut mine = Body {
            text: edit.text,
            ink: edit.ink.unwrap_or_else(|| now.ink.clone()),
        };
        mine.tidy();
        // A view that never opened this notebook cannot have seen the revision it names.
        let seen = self
            .views
            .contains(&view)
            .then(|| self.at(leaf, edit.base))
            .flatten();
        let merged = if edit.was.is_none() && edit.base == self.rev(leaf) && seen.is_some() {
            mine.clone()
        } else {
            let mut from = seen.unwrap_or_else(|| merge::shared(&mine, &now));
            if let Some(was) = &edit.was {
                from.text.clone_from(was);
            }
            merge::body(&from, &mine, &now)
        };
        if !self.put(leaf, merged.clone())? {
            out.push(ToView::Full {
                to: view,
                leaf: leaf.to_owned(),
                seq: edit.seq,
                rev: self.rev(leaf),
                body: now,
            });
            return Ok(());
        }
        let rev = self.rev(leaf);
        out.push(ToView::Saved {
            to: view,
            leaf: leaf.to_owned(),
            seq: edit.seq,
            rev,
            body: (merged != mine).then(|| merged.clone()),
        });
        if merged != now {
            out.push(ToView::Leaf {
                leaf: leaf.to_owned(),
                rev,
                body: merged,
            });
        }
        Ok(())
    }

    fn list(
        &mut self,
        view: &str,
        base: u32,
        mut pages: Vec<PageEntry>,
        out: &mut Vec<ToView>,
    ) -> io::Result<()> {
        let mut seen = BTreeSet::new();
        pages.retain(|page| book::is_id(&page.id) && seen.insert(page.id.clone()));
        for page in &mut pages {
            page.name = page
                .name
                .chars()
                .filter(|character| !character.is_control())
                .take(MOST_NAME_CHARS)
                .collect();
        }
        let now = self.pages();
        // Without the list that the view changed, no page counts as removed.
        let was = self
            .views
            .contains(view)
            .then(|| self.list_at(base))
            .flatten()
            .unwrap_or_default();
        let mut merged = merge::pages(&was, &pages, &now);
        // Cutting a list to its limit would remove pages with what is written on them, so a list
        // that is too long changes nothing.
        if merged.len() > MOST_PAGES {
            merged.clone_from(&now);
        }
        self.forget(&now, &merged)?;
        self.set_pages(merged, out)
    }

    fn set_pages(&mut self, pages: Vec<PageEntry>, out: &mut Vec<ToView>) -> io::Result<()> {
        let before = self.pages();
        if pages != before {
            let mut next = self
                .units
                .get(PAGES)
                .cloned()
                .unwrap_or_else(|| Replica::new(Unit::Pages { pages: Vec::new() }));
            if !next.dirty {
                next.base = (next.version > 0).then(|| next.local.clone());
            }
            next.local = Unit::Pages {
                pages: pages.clone(),
            };
            next.dirty = true;
            self.store.keep(PAGES, &next)?;
            self.units.insert(PAGES.to_owned(), next);
        }
        let rev = self.turn_list(before, pages.clone());
        out.push(ToView::Pages { rev, pages });
        Ok(())
    }

    /// Moves the open tasks of earlier days to today, so that unfinished work never stays behind
    /// on a past day.
    fn carry(&mut self, today: &str, out: &mut Vec<ToView>) -> io::Result<()> {
        let mut carried: Vec<String> = Vec::new();
        let mut cleared: Vec<(String, Body)> = Vec::new();
        for replica in self.units.values() {
            let Unit::Week { days } = &replica.local else {
                continue;
            };
            for (day, body) in days.iter().filter(|(day, _)| day.as_str() < today) {
                if !body.lines().iter().any(|line| line.starts_with(OPEN)) {
                    continue;
                }
                let (open, rest): (Vec<&str>, Vec<&str>) = body
                    .lines()
                    .into_iter()
                    .partition(|line| line.starts_with(OPEN));
                carried.extend(open.into_iter().map(str::to_owned));
                let rest = Body {
                    text: rest.join("\n"),
                    ink: body.ink.clone(),
                };
                cleared.push((format!("day:{day}"), rest));
            }
        }
        if carried.is_empty() {
            return Ok(());
        }
        let leaf = format!("day:{today}");
        let mut body = self.body(&leaf);
        let mut lines: Vec<String> = body.lines().into_iter().map(str::to_owned).collect();
        // A task that today has already, open or done, is the same task. Two devices that bring
        // their copies together can each hold it, one ticked on today and one open on the day
        // before.
        let mut kept: BTreeSet<String> = lines
            .iter()
            .filter_map(|line| task(line))
            .map(|(_, words)| words.to_owned())
            .collect();
        carried.retain(|open| task(open).is_some_and(|(_, words)| kept.insert(words.to_owned())));
        if lines.is_empty() {
            lines.push(String::new());
        }
        lines.splice(1..1, carried);
        body.text = lines.join("\n");
        // Today is written before the earlier days are cleared, so that a week with no room left
        // loses no tasks.
        if !self.put(&leaf, body.clone())? {
            return Ok(());
        }
        out.push(ToView::Leaf {
            leaf: leaf.clone(),
            rev: self.rev(&leaf),
            body,
        });
        for (leaf, body) in cleared {
            if self.put(&leaf, body.clone())? {
                out.push(ToView::Leaf {
                    leaf: leaf.clone(),
                    rev: self.rev(&leaf),
                    body,
                });
            }
        }
        Ok(())
    }

    /// Tells the views what a unit received from the other devices changed.
    fn changed(
        &mut self,
        unit: &str,
        before: &Unit,
        after: &Unit,
        out: &mut Vec<ToView>,
    ) -> io::Result<()> {
        match (before, after) {
            (Unit::Pages { pages: before }, Unit::Pages { pages }) if before != pages => {
                let rev = self.turn_list(before.clone(), pages.clone());
                out.push(ToView::Pages {
                    rev,
                    pages: pages.clone(),
                });
                self.forget(before, pages)?;
            }
            (Unit::Page { body: before }, Unit::Page { body }) if before != body => {
                let rev = self.turn(unit, before.clone(), body.clone());
                out.push(ToView::Leaf {
                    leaf: unit.to_owned(),
                    rev,
                    body: body.clone(),
                });
            }
            (Unit::Week { days: before }, Unit::Week { days }) => {
                let all: BTreeSet<&String> = before.keys().chain(days.keys()).collect();
                for day in all {
                    if before.get(day) != days.get(day) {
                        let leaf = format!("day:{day}");
                        let was = before.get(day).cloned().unwrap_or_default();
                        let body = days.get(day).cloned().unwrap_or_default();
                        let rev = self.turn(&leaf, was, body.clone());
                        out.push(ToView::Leaf { leaf, rev, body });
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(notes: &mut Notes, view: &str, today: &str) -> Vec<ToView> {
        said(
            &notes
                .frame(&format!(
                    r#"{{"type":"open","view":"{view}","today":"{today}"}}"#
                ))
                .unwrap(),
        )
    }

    fn said(frames: &[String]) -> Vec<ToView> {
        frames
            .iter()
            .map(|frame| serde_json::from_str(frame).unwrap())
            .collect()
    }

    fn edit(notes: &mut Notes, view: &str, leaf: &str, base: u32, text: &str) -> Vec<ToView> {
        let message = ToNotes::Edit {
            view: view.to_owned(),
            leaf: leaf.to_owned(),
            seq: 1,
            base,
            was: None,
            text: text.to_owned(),
            ink: None,
        };
        said(
            &notes
                .frame(&serde_json::to_string(&message).unwrap())
                .unwrap(),
        )
    }

    fn list(notes: &mut Notes, view: &str, base: u32, ids: &[&str]) {
        let message = ToNotes::Pages {
            view: view.to_owned(),
            base,
            pages: ids
                .iter()
                .map(|id| PageEntry {
                    id: (*id).to_owned(),
                    name: (*id).to_owned(),
                    kind: book::Kind::Notes,
                })
                .collect(),
        };
        notes
            .frame(&serde_json::to_string(&message).unwrap())
            .unwrap();
    }

    fn text(notes: &Notes, leaf: &str) -> String {
        notes.body(leaf).text
    }

    /// Syncs every pending unit from one device to the other, as the runtime does through the
    /// backend: the version store rejects a push that does not replace the newest version.
    fn trade(from: &mut Notes, to: &mut Notes, kept: &mut BTreeMap<String, (u64, Vec<u8>)>) {
        while let Some(push) = from.push().unwrap() {
            let newest = kept.get(&push.unit).map_or(0, |(version, _)| *version);
            if newest == push.expected {
                kept.insert(push.unit.clone(), (newest + 1, push.bytes));
                from.pushed(newest + 1).unwrap();
            } else {
                let (version, bytes) = kept[&push.unit].clone();
                from.fetched(&push.unit, version, &bytes).unwrap();
            }
        }
        for (unit, (version, bytes)) in kept.iter() {
            to.fetched(unit, *version, bytes).unwrap();
        }
    }

    #[test]
    fn a_page_written_on_one_device_shows_on_the_other_and_after_a_restart() {
        let (one, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (mut mac, mut phone) = (
            Notes::open(one.path()).unwrap(),
            Notes::open(other.path()).unwrap(),
        );
        let mut kept = BTreeMap::new();
        open(&mut mac, "m", "2026-11-28");
        open(&mut phone, "p", "2026-11-28");
        edit(
            &mut mac,
            "m",
            "day:2026-11-28",
            1,
            "Finish the total\n[ ] Ask Leo",
        );
        trade(&mut mac, &mut phone, &mut kept);
        assert_eq!(
            text(&phone, "day:2026-11-28"),
            "Finish the total\n[ ] Ask Leo"
        );
        drop(phone);
        let phone = Notes::open(other.path()).unwrap();
        assert_eq!(
            text(&phone, "day:2026-11-28"),
            "Finish the total\n[ ] Ask Leo"
        );
    }

    #[test]
    fn two_devices_that_both_wrote_while_apart_keep_both_writings() {
        let (one, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (mut mac, mut phone) = (
            Notes::open(one.path()).unwrap(),
            Notes::open(other.path()).unwrap(),
        );
        let mut kept = BTreeMap::new();
        open(&mut mac, "m", "2026-11-28");
        open(&mut phone, "p", "2026-11-28");
        edit(
            &mut mac,
            "m",
            "day:2026-11-28",
            1,
            "Finish the total\n[ ] Ask Leo",
        );
        trade(&mut mac, &mut phone, &mut kept);
        edit(
            &mut mac,
            "m",
            "day:2026-11-28",
            2,
            "Finish the total\n[x] Ask Leo",
        );
        edit(
            &mut phone,
            "p",
            "day:2026-11-28",
            2,
            "Finish the total\n[ ] Ask Leo\nGift cards are not coupons",
        );
        trade(&mut mac, &mut phone, &mut kept);
        trade(&mut phone, &mut mac, &mut kept);
        let wanted = "Finish the total\n[x] Ask Leo\nGift cards are not coupons";
        assert_eq!(text(&mac, "day:2026-11-28"), wanted);
        assert_eq!(text(&phone, "day:2026-11-28"), wanted);
        assert!(mac.push().unwrap().is_none() && phone.push().unwrap().is_none());
    }

    #[test]
    fn open_tasks_of_earlier_days_move_to_today_once() {
        let folder = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(folder.path()).unwrap();
        open(&mut notes, "v", "2026-11-27");
        edit(&mut notes, "v", "day:2026-11-26", 1, "[ ] Thank Leo");
        edit(
            &mut notes,
            "v",
            "day:2026-11-27",
            1,
            "Write up the launch\n[x] Write it\n[ ] Thank Leo",
        );
        let book = open(&mut notes, "v", "2026-11-30");
        assert_eq!(
            text(&notes, "day:2026-11-27"),
            "Write up the launch\n[x] Write it"
        );
        assert_eq!(text(&notes, "day:2026-11-26"), "");
        assert_eq!(text(&notes, "day:2026-11-30"), "\n[ ] Thank Leo");
        assert!(matches!(&book[0], ToView::Book { .. }));
        open(&mut notes, "v", "2026-11-30");
        assert_eq!(text(&notes, "day:2026-11-30"), "\n[ ] Thank Leo");
    }

    #[test]
    fn the_views_hear_when_the_other_devices_are_full_also_when_they_open_later() {
        let folder = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(folder.path()).unwrap();
        assert_eq!(notes.full(true), Vec::<String>::new());
        let book = open(&mut notes, "v", "2026-11-28");
        assert!(matches!(&book[0], ToView::Book { full: true, .. }));
        assert_eq!(notes.full(true), Vec::<String>::new());
        assert_eq!(said(&notes.full(false)), [ToView::Room { full: false }]);
    }

    #[test]
    fn an_edit_made_on_an_older_state_merges_with_what_came_meanwhile() {
        let folder = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(folder.path()).unwrap();
        open(&mut notes, "a", "2026-11-28");
        open(&mut notes, "b", "2026-11-28");
        edit(
            &mut notes,
            "a",
            "page:ideas",
            1,
            "One coupon for each order",
        );
        edit(
            &mut notes,
            "a",
            "page:ideas",
            2,
            "One coupon for each order\nfrom a",
        );
        let answer = edit(
            &mut notes,
            "b",
            "page:ideas",
            2,
            "One coupon for each order\nfrom b",
        );
        let merged = "One coupon for each order\nfrom a\nfrom b";
        assert_eq!(text(&notes, "page:ideas"), merged);
        assert!(
            matches!(&answer[0], ToView::Saved { body: Some(body), rev: 4, .. } if body.text == merged)
        );
    }

    #[test]
    fn an_edit_made_on_the_first_state_of_a_leaf_merges_too() {
        let folder = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(folder.path()).unwrap();
        open(&mut notes, "a", "2026-11-28");
        open(&mut notes, "b", "2026-11-28");
        edit(&mut notes, "b", "page:ideas", 1, "from b");
        edit(&mut notes, "a", "page:ideas", 1, "from a");
        assert_eq!(text(&notes, "page:ideas"), "from b\nfrom a");
    }

    #[test]
    fn an_edit_made_on_a_state_the_notebook_does_not_know_removes_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(folder.path()).unwrap();
        open(&mut notes, "a", "2026-11-28");
        edit(&mut notes, "a", "page:ideas", 1, "kept\nalso kept");
        edit(&mut notes, "a", "page:ideas", 9, "kept\nfrom long ago");
        edit(
            &mut notes,
            "early",
            "page:ideas",
            3,
            "kept\nfrom a view that never opened",
        );
        assert_eq!(
            text(&notes, "page:ideas"),
            "kept\nalso kept\nfrom long ago\nfrom a view that never opened"
        );
    }

    #[test]
    fn writing_that_went_on_while_an_edit_merged_does_not_double_its_line() {
        let folder = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(folder.path()).unwrap();
        open(&mut notes, "a", "2026-11-28");
        edit(&mut notes, "a", "page:ideas", 1, "One");
        edit(&mut notes, "b", "page:ideas", 2, "One\nfrom b");
        // View `a` sent "One coupon" against revision 2, the edit was merged, and `a` kept writing.
        edit(&mut notes, "a", "page:ideas", 2, "One coupon");
        let went_on = ToNotes::Edit {
            view: "a".to_owned(),
            leaf: "page:ideas".to_owned(),
            seq: 1,
            base: 4,
            was: Some("One coupon".to_owned()),
            text: "One coupon each".to_owned(),
            ink: None,
        };
        notes
            .frame(&serde_json::to_string(&went_on).unwrap())
            .unwrap();
        assert_eq!(text(&notes, "page:ideas"), "One coupon each\nfrom b");
    }

    #[test]
    fn a_leaf_that_would_not_fit_stays_as_it_was() {
        let folder = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(folder.path()).unwrap();
        open(&mut notes, "v", "2026-11-28");
        edit(&mut notes, "v", "page:ideas", 1, "short");
        let mut seed = 0x9E37_79B9_u32;
        let noise: String = (0..200_000)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                char::from(b'a' + (seed % 26) as u8)
            })
            .collect();
        let answer = edit(&mut notes, "v", "page:ideas", 2, &noise);
        assert!(matches!(&answer[0], ToView::Full { body, .. } if body.text == "short"));
        assert_eq!(text(&notes, "page:ideas"), "short");
    }

    #[test]
    fn the_longest_list_of_pages_still_fits_its_unit_and_a_longer_one_changes_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(folder.path()).unwrap();
        open(&mut notes, "v", "2026-11-28");
        let list = |most: usize, base| {
            let pages = (0..most)
                .map(|at| PageEntry {
                    id: format!("page-{at}"),
                    name: format!("{at}\n").repeat(5_000),
                    kind: book::Kind::Notes,
                })
                .collect();
            serde_json::to_string(&ToNotes::Pages {
                view: "v".to_owned(),
                base,
                pages,
            })
            .unwrap()
        };
        notes.frame(&list(MOST_PAGES, 1)).unwrap();
        let push = notes.push().unwrap().unwrap();
        assert_eq!(push.unit, "pages");
        assert!(push.bytes.len() <= MOST_UNIT_BYTES);
        assert!(!notes.pages()[0].name.contains('\n'));
        notes.frame(&list(MOST_PAGES + 1, 2)).unwrap();
        assert_eq!(notes.pages().len(), MOST_PAGES);
    }

    #[test]
    fn a_page_that_leaves_the_list_leaves_no_words() {
        let folder = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(folder.path()).unwrap();
        open(&mut notes, "v", "2026-11-28");
        list(&mut notes, "v", 1, &["ideas"]);
        edit(&mut notes, "v", "page:ideas", 1, "words");
        list(&mut notes, "v", 2, &[]);
        assert_eq!(text(&notes, "page:ideas"), "");
        assert_eq!(notes.pages(), []);
    }

    #[test]
    fn a_page_removed_on_another_device_leaves_no_words_here() {
        let (one, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (mut mac, mut phone) = (
            Notes::open(one.path()).unwrap(),
            Notes::open(other.path()).unwrap(),
        );
        let mut kept = BTreeMap::new();
        open(&mut mac, "m", "2026-11-28");
        open(&mut phone, "p", "2026-11-28");
        list(&mut mac, "m", 1, &["ideas"]);
        edit(&mut mac, "m", "page:ideas", 1, "words");
        trade(&mut mac, &mut phone, &mut kept);
        edit(&mut phone, "p", "page:ideas", 2, "words\nmore words");
        list(&mut mac, "m", 2, &[]);
        trade(&mut mac, &mut phone, &mut kept);
        trade(&mut phone, &mut mac, &mut kept);
        assert_eq!(phone.pages(), []);
        assert_eq!(text(&phone, "page:ideas"), "");
        assert_eq!(text(&mac, "page:ideas"), "");
    }

    #[test]
    fn a_list_from_a_view_that_never_opened_the_notebook_removes_no_page() {
        let folder = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(folder.path()).unwrap();
        open(&mut notes, "v", "2026-11-28");
        list(&mut notes, "v", 1, &["ideas"]);
        edit(&mut notes, "v", "page:ideas", 1, "words");
        list(&mut notes, "early", 2, &["other"]);
        assert_eq!(notes.pages().len(), 2);
        assert_eq!(text(&notes, "page:ideas"), "words");
    }

    #[test]
    fn a_push_that_arrived_without_its_answer_counts_as_taken_when_it_comes_back() {
        let folder = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(folder.path()).unwrap();
        open(&mut notes, "v", "2026-11-28");
        edit(&mut notes, "v", "page:ideas", 1, "One coupon");
        let first = notes.push().unwrap().unwrap();
        notes.pushed(1).unwrap();
        edit(&mut notes, "v", "page:ideas", 2, "One coupon for each");
        let lost = notes.push().unwrap().unwrap();
        notes.dropped(true).unwrap();
        edit(
            &mut notes,
            "v",
            "page:ideas",
            3,
            "One coupon for each order",
        );
        let failed = notes.push().unwrap().unwrap();
        notes.dropped(true).unwrap();
        edit(
            &mut notes,
            "v",
            "page:ideas",
            4,
            "One coupon for each order\n[ ] Ask Leo",
        );
        assert_ne!(first.bytes, lost.bytes);
        assert_ne!(lost.bytes, failed.bytes);

        notes.fetched("page:ideas", 2, &lost.bytes).unwrap();
        assert_eq!(
            text(&notes, "page:ideas"),
            "One coupon for each order\n[ ] Ask Leo"
        );
        let next = notes.push().unwrap().unwrap();
        assert_eq!((next.unit.as_str(), next.expected), ("page:ideas", 2));
    }

    #[test]
    fn a_push_without_an_answer_is_still_known_after_a_restart() {
        let folder = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(folder.path()).unwrap();
        open(&mut notes, "v", "2026-11-28");
        edit(&mut notes, "v", "page:ideas", 1, "One coupon");
        notes.push().unwrap().unwrap();
        notes.pushed(1).unwrap();
        edit(&mut notes, "v", "page:ideas", 2, "One coupon for each");
        let lost = notes.push().unwrap().unwrap();
        drop(notes);

        let mut notes = Notes::open(folder.path()).unwrap();
        open(&mut notes, "v", "2026-11-28");
        edit(
            &mut notes,
            "v",
            "page:ideas",
            1,
            "One coupon for each order",
        );
        notes.fetched("page:ideas", 2, &lost.bytes).unwrap();
        assert_eq!(text(&notes, "page:ideas"), "One coupon for each order");
    }

    #[test]
    fn a_unit_that_cannot_go_out_does_not_hold_back_the_next() {
        let folder = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(folder.path()).unwrap();
        open(&mut notes, "v", "2026-11-28");
        edit(&mut notes, "v", "page:first", 1, "one");
        edit(&mut notes, "v", "page:second", 1, "two");
        assert_eq!(notes.push().unwrap().unwrap().unit, "page:first");
        notes.dropped(true).unwrap();
        assert_eq!(notes.push().unwrap().unwrap().unit, "page:second");
        notes.pushed(1).unwrap();
        assert_eq!(notes.push().unwrap().unwrap().unit, "page:first");
    }

    #[test]
    fn what_was_written_during_a_refused_push_goes_out_next() {
        let folder = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(folder.path()).unwrap();
        open(&mut notes, "v", "2026-11-28");
        edit(&mut notes, "v", "page:ideas", 1, "one");
        let refused = notes.push().unwrap().unwrap();
        edit(&mut notes, "v", "page:ideas", 2, "one two");
        notes.dropped(false).unwrap();
        let next = notes.push().unwrap().unwrap();
        assert_ne!(next.bytes, refused.bytes);
        notes.dropped(false).unwrap();
        assert!(notes.push().unwrap().is_none());
    }

    #[test]
    fn writing_that_the_others_refused_stays_when_their_copy_arrives() {
        let folder = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(folder.path()).unwrap();
        open(&mut notes, "v", "2026-11-28");
        edit(&mut notes, "v", "page:ideas", 1, "mine");
        notes.push().unwrap().unwrap();
        notes.dropped(false).unwrap();
        let theirs = Unit::Page {
            body: Body {
                text: "theirs".to_owned(),
                ink: BTreeMap::new(),
            },
        };
        notes.fetched("page:ideas", 1, &theirs.encode()).unwrap();
        assert_eq!(text(&notes, "page:ideas"), "theirs\nmine");
        assert_eq!(notes.push().unwrap().unwrap().expected, 1);
    }

    #[test]
    fn after_the_others_lost_everything_each_unit_goes_out_again() {
        let folder = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(folder.path()).unwrap();
        open(&mut notes, "v", "2026-11-28");
        edit(&mut notes, "v", "page:ideas", 1, "words");
        notes.push().unwrap().unwrap();
        notes.pushed(1).unwrap();
        assert!(notes.push().unwrap().is_none());
        notes.start_over().unwrap();
        let again = notes.push().unwrap().unwrap();
        assert_eq!((again.unit.as_str(), again.expected), ("page:ideas", 0));
    }

    #[test]
    fn copies_that_meet_again_after_a_fresh_start_keep_their_order_and_a_ticked_task_stays_done() {
        let (one, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (mut mac, mut phone) = (
            Notes::open(one.path()).unwrap(),
            Notes::open(other.path()).unwrap(),
        );
        let mut kept = BTreeMap::new();
        open(&mut mac, "m", "2026-11-27");
        open(&mut phone, "p", "2026-11-27");
        edit(
            &mut mac,
            "m",
            "page:plan",
            1,
            "Monday\nOne\nTwo\nThree\nFriday",
        );
        edit(&mut mac, "m", "day:2026-11-27", 1, "[ ] Thank Leo");
        trade(&mut mac, &mut phone, &mut kept);
        // Neither device hears what the other writes next before the person starts fresh.
        edit(
            &mut mac,
            "m",
            "page:plan",
            2,
            "Monday\nOne\nOne and a half\nTwo\nThree\nFriday",
        );
        edit(
            &mut phone,
            "p",
            "page:plan",
            2,
            "Monday\nOne\nTwo\nThree\nThree and a half\nFriday",
        );
        open(&mut mac, "m", "2026-11-28");
        edit(&mut mac, "m", "day:2026-11-28", 2, "\n[x] Thank Leo");
        mac.start_over().unwrap();
        phone.start_over().unwrap();
        let mut kept = BTreeMap::new();
        trade(&mut mac, &mut phone, &mut kept);
        open(&mut phone, "p", "2026-11-28");
        trade(&mut phone, &mut mac, &mut kept);
        for notes in [&mac, &phone] {
            assert_eq!(
                text(notes, "page:plan"),
                "Monday\nOne\nOne and a half\nTwo\nThree\nThree and a half\nFriday"
            );
            assert_eq!(text(notes, "day:2026-11-27"), "");
            assert_eq!(text(notes, "day:2026-11-28"), "\n[x] Thank Leo");
        }
    }
}
