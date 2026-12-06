use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    io,
    ops::Bound,
    path::Path,
};

use crate::{
    body::{Body, FileMeta, OPEN, subsequence, task},
    book::{self, PAGES, PageEntry, Unit},
    contract::{
        DayEntry, LeafState, MOST_FILE_BYTES, MOST_NAME_CHARS, MOST_PAGES, Reach, ToNotes, ToView,
    },
    date, merge,
    store::{Replica, Store},
};

const MOST_UNIT_BYTES: usize = 30 * 1024;
const MOST_FILE_UNIT_BYTES: usize = 34 * 1024;
const MOST_BOOK_LEAF_BYTES: usize = 1024 * 1024;
const MOST_CATEGORIES: usize = 64;
const MOST_CATEGORY_CHARS: usize = 40;
const MOST_PAST: usize = 96;
const MOST_PAST_OF_LEAF: usize = 12;
const MOST_PAST_LISTS: usize = 16;
const MOST_UNANSWERED: usize = 4;

struct Edit {
    seq: u32,
    base: u32,
    was: Option<String>,
    text: String,
    ink: Option<BTreeMap<String, crate::Ink>>,
    files: Option<BTreeMap<String, FileMeta>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Push {
    pub unit: String,
    pub expected: u64,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Refusal {
    Invalid,
    TooLarge,
}

#[derive(Debug, Default)]
pub struct Answer {
    pub frames: Vec<String>,
    /// The notebook now has something that the other devices lack.
    pub changed: bool,
}

#[derive(Debug)]
pub struct Notes {
    store: Store,
    units: BTreeMap<String, Replica>,
    revs: BTreeMap<String, u32>,
    past: VecDeque<(String, u32, Body)>,
    past_pages: VecDeque<(u32, Vec<PageEntry>, Vec<String>)>,
    views: BTreeSet<String>,
    sending: Option<(String, Unit)>,
    pushed_last: String,
    refused: BTreeMap<String, Refusal>,
    full: bool,
    reach: Reach,
    told: Option<(Reach, bool, Option<String>)>,
    wrote: bool,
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
            sending: None,
            pushed_last: String::new(),
            refused: BTreeMap::new(),
            full: false,
            reach: Reach::default(),
            told: None,
            wrote: false,
        })
    }

    /// Keep the merged copy on disk before removing the original, even when it exceeds an edit limit.
    pub fn take_in(folder: &Path, from: &Path) -> io::Result<()> {
        let (store, mut units) = Store::open(folder)?;
        let (theirs, taken) = Store::open(from)?;
        for (name, their) in taken {
            let Some(blank) = Unit::blank(&name) else {
                continue;
            };
            if std::mem::discriminant(&their.local) != std::mem::discriminant(&blank) {
                continue;
            }
            let mut next = units.remove(&name).unwrap_or_else(|| Replica::new(blank));
            let both = Unit::merged(
                &Unit::shared(&their.local, &next.local),
                &their.local,
                &next.local,
            );
            if both != next.local {
                if !next.dirty {
                    next.base = (next.version > 0).then(|| next.local.clone());
                }
                next.local = both;
                next.dirty = true;
                store.keep(&name, &next)?;
            }
            theirs.forget(&name)?;
        }
        drop(std::fs::remove_dir(from));
        Ok(())
    }

    pub fn frame(&mut self, frame: &str) -> io::Result<Answer> {
        let Ok(message) = serde_json::from_str::<ToNotes>(frame) else {
            return Ok(Answer::default());
        };
        self.wrote = false;
        let mut out = Vec::new();
        match message {
            ToNotes::Open { view, today } => {
                let Some(monday) = date::monday(&today) else {
                    return Ok(Answer::default());
                };
                self.views.insert(view.clone());
                self.carry(&today, &mut out)?;
                let pages = self.pages();
                let categories = self.categories();
                let (reach, unsent, oversized) = self.sync_state();
                self.told = Some((reach, unsent, oversized.clone()));
                let mut used = serde_json::to_vec(&ToView::Book {
                    to: view.clone(),
                    rev: self.rev(PAGES),
                    pages: pages.clone(),
                    categories: categories.clone(),
                    days: Vec::new(),
                    leaves: Vec::new(),
                    week: Some(monday.clone()),
                    full: self.full,
                    reach,
                    unsent,
                    oversized: oversized.clone(),
                })?
                .len();
                let days = self
                    .days()
                    .into_iter()
                    .take_while(|day| fits_opening(&mut used, day, MOST_BOOK_LEAF_BYTES / 2))
                    .collect();
                let mut leaves = Vec::new();
                let mut week = Some(monday.clone());
                for state in self.week(&monday) {
                    if !fits_opening(&mut used, &state, MOST_BOOK_LEAF_BYTES) {
                        week = None;
                        break;
                    }
                    leaves.push(state);
                }
                let mut ordered_pages: Vec<_> = pages.iter().collect();
                ordered_pages.sort_by(|a, b| {
                    b.pinned
                        .cmp(&a.pinned)
                        .then_with(|| b.updated_at.cmp(&a.updated_at))
                });
                for page in ordered_pages {
                    let state = self.state(&format!("page:{}", page.id));
                    if fits_opening(&mut used, &state, MOST_BOOK_LEAF_BYTES) {
                        leaves.push(state);
                    }
                }
                out.insert(
                    0,
                    ToView::Book {
                        to: view,
                        rev: self.rev(PAGES),
                        pages,
                        categories,
                        days,
                        leaves,
                        week,
                        full: self.full,
                        reach,
                        unsent,
                        oversized,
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
            ToNotes::GetLeaf { view: _, leaf } => {
                if book::unit_of(&leaf).is_some() {
                    let state = self.state(&leaf);
                    out.push(ToView::Leaf {
                        leaf: state.leaf,
                        rev: state.rev,
                        body: state.body,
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
                files,
            } => {
                let mine = Edit {
                    seq,
                    base,
                    was,
                    text,
                    ink,
                    files,
                };
                self.edit(view, &leaf, mine, &mut out)?;
            }
            ToNotes::Pages {
                view,
                base,
                pages,
                categories,
            } => self.list(&view, base, pages, categories, &mut out)?,
            ToNotes::PutFile {
                view,
                id,
                name,
                mime,
                size,
                data,
            } => self.put_file(view, &id, name, mime, size, data, &mut out)?,
            ToNotes::GetFile { view, id } => self.get_file(view, &id, &mut out),
            ToNotes::DropFile { id } => self.reclaim_files(&[id])?,
            ToNotes::Search { view, query } => self.search(view, &query, &mut out),
            ToNotes::Close { view } => {
                self.views.remove(&view);
            }
            ToNotes::Add { day, text } => self.add(&day, &text, &mut out)?,
        }
        Ok(Answer {
            frames: out
                .iter()
                .filter_map(|message| serde_json::to_string(message).ok())
                .collect(),
            changed: std::mem::take(&mut self.wrote),
        })
    }

    pub fn full(&mut self, full: bool) -> Vec<String> {
        if full == self.full {
            return Vec::new();
        }
        self.full = full;
        self.said(&[ToView::Room { full }])
    }

    pub fn reach(&mut self, reach: Reach) {
        self.reach = reach;
    }

    fn sync_state(&self) -> (Reach, bool, Option<String>) {
        let unsent = self.units.values().any(|replica| replica.dirty);
        let oversized = self
            .refused
            .iter()
            .find_map(|(name, why)| (*why == Refusal::TooLarge).then(|| name.clone()));
        (self.reach, unsent, oversized)
    }

    pub fn sync(&mut self) -> Vec<String> {
        let now = self.sync_state();
        if self.told.as_ref() == Some(&now) {
            return Vec::new();
        }
        self.told = Some(now.clone());
        let (reach, unsent, oversized) = now;
        self.said(&[ToView::Sync {
            reach,
            unsent,
            oversized,
        }])
    }

    pub fn push(&mut self) -> io::Result<Option<Push>> {
        if self.sending.is_some() {
            return Ok(None);
        }
        let (name, bytes) = loop {
            let after = (Bound::Excluded(self.pushed_last.as_str()), Bound::Unbounded);
            let Some((name, replica)) = self
                .units
                .range::<str, _>(after)
                .chain(self.units.iter())
                .find(|(name, replica)| replica.dirty && !self.refused.contains_key(*name))
            else {
                return Ok(None);
            };
            if let Some(bytes) = replica.local.for_sync()? {
                break (name.clone(), bytes);
            }
            self.refused.insert(name.clone(), Refusal::TooLarge);
            self.pushed_last.clone_from(name);
        };
        let Some(replica) = self.units.get_mut(&name) else {
            return Ok(None);
        };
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
            bytes,
        }))
    }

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
        self.refused.remove(&name);
        Ok(())
    }

    pub fn dropped(&mut self, again: bool) -> io::Result<()> {
        if again {
            self.sending = None;
            Ok(())
        } else {
            self.refuse(Refusal::Invalid)
        }
    }

    pub fn too_large(&mut self) -> io::Result<()> {
        self.refuse(Refusal::TooLarge)
    }

    fn refuse(&mut self, why: Refusal) -> io::Result<()> {
        let Some((name, sent)) = self.sending.take() else {
            return Ok(());
        };
        let Some(replica) = self.units.get_mut(&name) else {
            return Ok(());
        };
        if replica.unanswered.contains(&sent) {
            let mut next = replica.clone();
            next.unanswered.retain(|unanswered| unanswered != &sent);
            self.store.keep(&name, &next)?;
            *replica = next;
        }
        if replica.local == sent {
            self.refused.insert(name, why);
        }
        Ok(())
    }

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
            Some(Unit::Pages { pages, .. }) => pages.clone(),
            _ => Vec::new(),
        }
    }

    fn categories(&self) -> Vec<String> {
        match self.units.get(PAGES).map(|replica| &replica.local) {
            Some(Unit::Pages { categories, .. }) => categories.clone(),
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

    fn week(&self, monday: &str) -> Vec<LeafState> {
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

    fn put(&mut self, leaf: &str, body: Body) -> io::Result<bool> {
        let Some((name, day)) = book::unit_of(leaf) else {
            return Ok(false);
        };
        let Some(blank) = Unit::blank(&name) else {
            return Ok(false);
        };
        let was = self.body(leaf);
        let next = self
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
        if !self.fits_edit(&name, &local, || body.only_removes_from(&was)) {
            return Ok(false);
        }
        self.write_local(name, next, local)?;
        self.turn(leaf, was, body);
        Ok(true)
    }

    fn fits_edit(&self, name: &str, local: &Unit, only_removes: impl FnOnce() -> bool) -> bool {
        let size = local.encode().len();
        size <= MOST_UNIT_BYTES
            || self.units.get(name).is_some_and(|r| {
                let previous = r.local.encode().len();
                size <= previous || (previous > MOST_UNIT_BYTES && only_removes())
            })
    }

    fn write_local(&mut self, name: String, mut next: Replica, local: Unit) -> io::Result<()> {
        if !next.dirty {
            next.base = (next.version > 0).then(|| next.local.clone());
        }
        next.local = local;
        next.dirty = true;
        self.store.keep(&name, &next)?;
        self.refused.remove(&name);
        self.units.insert(name, next);
        self.wrote = true;
        Ok(())
    }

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

    fn turn_list(
        &mut self,
        before: Vec<PageEntry>,
        before_cats: Vec<String>,
        after: Vec<PageEntry>,
        after_cats: Vec<String>,
    ) -> u32 {
        let rev = self.rev(PAGES);
        if !self.past_pages.iter().any(|(at, _, _)| *at == rev) {
            self.past_pages.push_back((rev, before, before_cats));
        }
        self.revs.insert(PAGES.to_owned(), rev + 1);
        self.past_pages.push_back((rev + 1, after, after_cats));
        while self.past_pages.len() > MOST_PAST_LISTS {
            self.past_pages.pop_front();
        }
        rev + 1
    }

    fn list_at(&self, rev: u32) -> Option<(Vec<PageEntry>, Vec<String>)> {
        if rev == self.rev(PAGES) {
            return Some((self.pages(), self.categories()));
        }
        self.past_pages
            .iter()
            .find(|(at, _, _)| *at == rev)
            .map(|(_, pages, cats)| (pages.clone(), cats.clone()))
    }

    fn forget(&mut self, before: &[PageEntry], after: &[PageEntry]) -> io::Result<()> {
        let mut dropped_files = Vec::new();
        for gone in before
            .iter()
            .filter(|page| !after.iter().any(|kept| kept.id == page.id))
        {
            let leaf = format!("page:{}", gone.id);
            dropped_files.extend(self.body(&leaf).files.into_keys());
            self.put(&leaf, Body::default())?;
        }
        self.reclaim_files(&dropped_files)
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
            files: edit.files.unwrap_or_else(|| now.files.clone()),
        };
        mine.tidy();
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
        let removed_files: Vec<String> = now
            .files
            .keys()
            .filter(|id| !merged.files.contains_key(*id))
            .cloned()
            .collect();
        self.reclaim_files(&removed_files)?;
        let rev = self.rev(leaf);
        // The view that made the edit learns the result from `Saved`.
        let others = self.views.iter().any(|other| *other != view);
        out.push(ToView::Saved {
            to: view,
            leaf: leaf.to_owned(),
            seq: edit.seq,
            rev,
            body: (merged != mine).then(|| merged.clone()),
        });
        if merged != now && others {
            out.push(ToView::Leaf {
                leaf: leaf.to_owned(),
                rev,
                body: merged.clone(),
            });
        }
        if merged != now && leaf.starts_with("day:") {
            out.push(ToView::Days { days: self.days() });
        }
        Ok(())
    }

    fn file_referenced(&self, id: &str) -> bool {
        self.units.values().any(|replica| match &replica.local {
            Unit::Page { body } => body.files.contains_key(id),
            Unit::Week { days } => days.values().any(|body| body.files.contains_key(id)),
            _ => false,
        })
    }

    fn reclaim_files(&mut self, ids: &[String]) -> io::Result<()> {
        for id in ids {
            if self.file_referenced(id) {
                continue;
            }
            let unit_name = format!("file:{id}");
            let Some(next) = self.units.get(&unit_name).cloned() else {
                continue;
            };
            if next.version == 0 && next.unanswered.is_empty() {
                self.store.forget(&unit_name)?;
                self.units.remove(&unit_name);
                self.refused.remove(&unit_name);
                continue;
            }
            if next.local.is_blank() {
                continue;
            }
            let empty = Unit::File {
                name: String::new(),
                mime: String::new(),
                size: 0,
                data: String::new(),
            };
            self.write_local(unit_name, next, empty)?;
        }
        Ok(())
    }

    fn put_file(
        &mut self,
        view: String,
        id: &str,
        name: String,
        mime: String,
        size: u64,
        data: String,
        out: &mut Vec<ToView>,
    ) -> io::Result<()> {
        let unit_name = format!("file:{id}");
        let Some(blank) = Unit::blank(&unit_name) else {
            out.push(ToView::FileSaved {
                to: view,
                id: id.to_owned(),
                ok: false,
            });
            return Ok(());
        };
        let max_base64 = MOST_FILE_BYTES.div_ceil(3) * 4;
        if data.is_empty()
            || data.len() > max_base64
            || size > MOST_FILE_BYTES as u64
            || !data
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
        {
            out.push(ToView::FileSaved {
                to: view,
                id: id.to_owned(),
                ok: false,
            });
            return Ok(());
        }
        let local = Unit::File {
            name: name.chars().take(MOST_NAME_CHARS).collect(),
            mime: mime.chars().take(128).collect(),
            size,
            data,
        };
        if local.encode().len() > MOST_FILE_UNIT_BYTES {
            out.push(ToView::FileSaved {
                to: view,
                id: id.to_owned(),
                ok: false,
            });
            return Ok(());
        }
        let next = self
            .units
            .get(&unit_name)
            .cloned()
            .unwrap_or_else(|| Replica::new(blank));
        if next.local != local {
            self.write_local(unit_name, next, local)?;
        }
        out.push(ToView::FileSaved {
            to: view,
            id: id.to_owned(),
            ok: true,
        });
        Ok(())
    }

    fn get_file(&self, view: String, id: &str, out: &mut Vec<ToView>) {
        let unit_name = format!("file:{id}");
        if let Some(Unit::File {
            name,
            mime,
            size,
            data,
        }) = self.units.get(&unit_name).map(|replica| &replica.local)
        {
            out.push(ToView::File {
                to: view,
                id: id.to_owned(),
                name: name.clone(),
                mime: mime.clone(),
                size: *size,
                data: data.clone(),
            });
        } else {
            out.push(ToView::File {
                to: view,
                id: id.to_owned(),
                name: String::new(),
                mime: String::new(),
                size: 0,
                data: String::new(),
            });
        }
    }

    fn search(&self, view: String, query: &str, out: &mut Vec<ToView>) {
        let needle = query.trim().to_lowercase();
        let mut leaves = Vec::new();
        if !needle.is_empty() {
            for page in self.pages() {
                let leaf = format!("page:{}", page.id);
                let body = self.body(&leaf);
                if page.name.to_lowercase().contains(&needle)
                    || body.text.to_lowercase().contains(&needle)
                    || body
                        .files
                        .values()
                        .any(|file| file.name.to_lowercase().contains(&needle))
                {
                    leaves.push(leaf);
                }
            }
            for replica in self.units.values() {
                let Unit::Week { days } = &replica.local else {
                    continue;
                };
                for (day, body) in days {
                    if day.contains(&needle)
                        || body.text.to_lowercase().contains(&needle)
                        || body
                            .files
                            .values()
                            .any(|file| file.name.to_lowercase().contains(&needle))
                    {
                        leaves.push(format!("day:{day}"));
                    }
                }
            }
        }
        out.push(ToView::SearchResult {
            to: view,
            query: query.to_owned(),
            leaves,
        });
    }

    fn days(&self) -> Vec<DayEntry> {
        let mut entries = Vec::new();
        for replica in self.units.values() {
            let Unit::Week { days } = &replica.local else {
                continue;
            };
            for (day, body) in days {
                if !body.is_blank() {
                    entries.push(summarize_day(day, body));
                }
            }
        }
        entries.sort_by(|a, b| b.day.cmp(&a.day));
        entries
    }

    fn add(&mut self, day: &str, text: &str, out: &mut Vec<ToView>) -> io::Result<()> {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let text = text.trim();
        if !date::is_day(day) || text.is_empty() {
            return Ok(());
        }
        let leaf = format!("day:{day}");
        let mut body = self.body(&leaf);
        body.text = if body.text.trim().is_empty() {
            text.to_owned()
        } else {
            format!("{}\n{text}", body.text.trim_end())
        };
        body.tidy();
        if self.put(&leaf, body.clone())? {
            let rev = self.rev(&leaf);
            out.push(ToView::Leaf { leaf, rev, body });
        }
        Ok(())
    }

    fn list(
        &mut self,
        view: &str,
        base: u32,
        mut pages: Vec<PageEntry>,
        categories: Option<Vec<String>>,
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
            page.category = page
                .category
                .trim()
                .chars()
                .filter(|character| !character.is_control())
                .take(MOST_CATEGORY_CHARS)
                .collect();
        }
        let now = self.pages();
        let now_cats = self.categories();
        let (was, was_cats) = self
            .views
            .contains(view)
            .then(|| self.list_at(base))
            .flatten()
            .unwrap_or_default();
        let mut merged = merge::pages(&was, &pages, &now);
        if merged.len() > MOST_PAGES.max(now.len()) {
            merged.clone_from(&now);
        }
        let cat_cap = now_cats.len().max(MOST_CATEGORIES);
        let clean_cats = categories.map(|cats| {
            let mut dedup = Vec::new();
            for raw in cats {
                let c: String = raw
                    .trim()
                    .chars()
                    .filter(|ch| !ch.is_control())
                    .take(MOST_CATEGORY_CHARS)
                    .collect();
                if !c.is_empty() && !dedup.contains(&c) && dedup.len() < cat_cap {
                    dedup.push(c);
                }
            }
            dedup
        });
        let mut merged_cats = match clean_cats {
            Some(mine_cats) => merge::categories(&was_cats, &mine_cats, &now_cats),
            None => now_cats.clone(),
        };
        if merged_cats.len() > cat_cap {
            merged_cats.truncate(cat_cap);
        }
        let candidate = Unit::Pages {
            pages: merged.clone(),
            categories: merged_cats.clone(),
        };
        if !self.fits_edit(PAGES, &candidate, || {
            subsequence(&now, &merged) && subsequence(&now_cats, &merged_cats)
        }) {
            merged.clone_from(&now);
            merged_cats.clone_from(&now_cats);
        }
        self.forget(&now, &merged)?;
        self.set_pages(merged, merged_cats, out)
    }

    fn set_pages(
        &mut self,
        pages: Vec<PageEntry>,
        categories: Vec<String>,
        out: &mut Vec<ToView>,
    ) -> io::Result<()> {
        let before = self.pages();
        let before_cats = self.categories();
        if pages != before || categories != before_cats {
            let next = self.units.get(PAGES).cloned().unwrap_or_else(|| {
                Replica::new(Unit::Pages {
                    pages: Vec::new(),
                    categories: Vec::new(),
                })
            });
            let local = Unit::Pages {
                pages: pages.clone(),
                categories: categories.clone(),
            };
            self.write_local(PAGES.to_owned(), next, local)?;
        }
        let rev = self.turn_list(before, before_cats, pages.clone(), categories.clone());
        out.push(ToView::Pages {
            rev,
            pages,
            categories,
        });
        Ok(())
    }

    fn carry(&mut self, today: &str, out: &mut Vec<ToView>) -> io::Result<()> {
        let mut carried: Vec<String> = Vec::new();
        let mut cleared: Vec<(String, Body)> = Vec::new();
        for replica in self.units.values() {
            let Unit::Week { days } = &replica.local else {
                continue;
            };
            for (day, body) in days.iter().filter(|(day, _)| day.as_str() < today) {
                let mut open = Vec::new();
                let mut rest = Vec::new();
                let mut in_fence = false;
                for line in body.lines() {
                    if line.trim_start().starts_with("```") {
                        in_fence = !in_fence;
                        rest.push(line);
                        continue;
                    }
                    if !in_fence && line.trim_start_matches([' ', '\t']).starts_with(OPEN) {
                        open.push(line.to_owned());
                    } else {
                        rest.push(line);
                    }
                }
                if open.is_empty() {
                    continue;
                }
                carried.extend(open);
                let rest = Body {
                    text: rest.join("\n"),
                    ink: body.ink.clone(),
                    files: body.files.clone(),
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
        let mut kept = BTreeSet::new();
        let mut in_fence = false;
        for line in &lines {
            if line.trim_start().starts_with("```") {
                in_fence = !in_fence;
                continue;
            }
            if !in_fence && let Some((_, words)) = task(line) {
                kept.insert(words.to_owned());
            }
        }
        carried.retain(|open| task(open).is_some_and(|(_, words)| kept.insert(words.to_owned())));
        if !carried.is_empty() {
            if lines.is_empty() {
                lines.push(String::new());
            }
            // Insert after the title line unless line 0 starts a code fence or table.
            let insert_at = if lines[0].trim_start().starts_with("```")
                || (lines[0].trim().starts_with('|') && lines[0].trim().ends_with('|'))
            {
                0
            } else {
                1
            };
            lines.splice(insert_at..insert_at, carried);
            body.text = lines.join("\n");
            if !self.put(&leaf, body.clone())? {
                return Ok(());
            }
            out.push(ToView::Leaf {
                leaf: leaf.clone(),
                rev: self.rev(&leaf),
                body,
            });
        }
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

    fn changed(
        &mut self,
        unit: &str,
        before: &Unit,
        after: &Unit,
        out: &mut Vec<ToView>,
    ) -> io::Result<()> {
        match (before, after) {
            (
                Unit::Pages {
                    pages: before,
                    categories: before_cats,
                },
                Unit::Pages { pages, categories },
            ) if before != pages || before_cats != categories => {
                let rev = self.turn_list(
                    before.clone(),
                    before_cats.clone(),
                    pages.clone(),
                    categories.clone(),
                );
                out.push(ToView::Pages {
                    rev,
                    pages: pages.clone(),
                    categories: categories.clone(),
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
                let mut changed = false;
                for day in all {
                    if before.get(day) != days.get(day) {
                        changed = true;
                        let leaf = format!("day:{day}");
                        let was = before.get(day).cloned().unwrap_or_default();
                        let body = days.get(day).cloned().unwrap_or_default();
                        let rev = self.turn(&leaf, was, body.clone());
                        out.push(ToView::Leaf { leaf, rev, body });
                    }
                }
                if changed {
                    out.push(ToView::Days { days: self.days() });
                }
            }
            (Unit::File { .. }, Unit::File { .. }) if before != after => {
                if let Some(id) = unit.strip_prefix("file:") {
                    out.push(ToView::FileChanged { id: id.to_owned() });
                }
            }
            _ => {}
        }
        Ok(())
    }
}

fn strip_markdown_prefix(line: &str) -> &str {
    let mut s = line.trim();
    if let Some(rest) = s
        .strip_prefix("### ")
        .or_else(|| s.strip_prefix("## "))
        .or_else(|| s.strip_prefix("# "))
    {
        s = rest.trim();
    } else if let Some(rest) = s
        .strip_prefix("[ ] ")
        .or_else(|| s.strip_prefix("[x] "))
        .or_else(|| s.strip_prefix("- "))
        .or_else(|| s.strip_prefix("* "))
        .or_else(|| s.strip_prefix("> "))
    {
        s = rest.trim();
    }
    s
}

fn summarize_day(day: &str, body: &Body) -> DayEntry {
    let mut title = String::new();
    let mut preview = String::new();
    let mut open_tasks = 0u32;
    for raw in body.lines() {
        if let Some((done, _)) = task(raw)
            && !done
        {
            open_tasks += 1;
        }
        if crate::body::drawing(raw).is_some() || crate::body::attachment(raw).is_some() {
            continue;
        }
        let clean = strip_markdown_prefix(raw);
        if clean.is_empty() || clean == "---" || clean.starts_with("```") {
            continue;
        }
        if title.is_empty() {
            title = clean.chars().take(120).collect();
        } else if preview.is_empty() {
            preview = clean.chars().take(160).collect();
        }
    }
    DayEntry {
        day: day.to_owned(),
        title,
        preview,
        open_tasks,
        has_ink: !body.ink.is_empty(),
        has_files: !body.files.is_empty(),
    }
}

fn fits_opening(used: &mut usize, item: &impl serde::Serialize, limit: usize) -> bool {
    let Ok(bytes) = serde_json::to_vec(item) else {
        return false;
    };
    let next = used.saturating_add(bytes.len() + 1);
    if next > limit {
        return false;
    }
    *used = next;
    true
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
                .unwrap()
                .frames,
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
            files: None,
        };
        said(
            &notes
                .frame(&serde_json::to_string(&message).unwrap())
                .unwrap()
                .frames,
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
                    created_at: 0,
                    updated_at: 0,
                    pinned: false,
                    category: String::new(),
                })
                .collect(),
            categories: None,
        };
        notes
            .frame(&serde_json::to_string(&message).unwrap())
            .unwrap();
    }

    fn text(notes: &Notes, leaf: &str) -> String {
        notes.body(leaf).text
    }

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
    fn words_from_outside_the_notebook_go_at_the_end_of_their_day_and_to_the_other_devices() {
        let (one, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (mut mac, mut phone) = (
            Notes::open(one.path()).unwrap(),
            Notes::open(other.path()).unwrap(),
        );
        let mut kept = BTreeMap::new();
        open(&mut mac, "m", "2026-11-28");
        edit(&mut mac, "m", "day:2026-11-28", 1, "Finish the total\n");
        let message = ToNotes::Add {
            day: "2026-11-28".to_owned(),
            text: "  Gift cards\r\nare not coupons \n".to_owned(),
        };
        let added = mac
            .frame(&serde_json::to_string(&message).unwrap())
            .unwrap();
        assert!(added.changed);
        assert!(matches!(
            &said(&added.frames)[..],
            [ToView::Leaf { leaf, .. }] if leaf == "day:2026-11-28"
        ));
        trade(&mut mac, &mut phone, &mut kept);
        assert_eq!(
            text(&phone, "day:2026-11-28"),
            "Finish the total\nGift cards\nare not coupons"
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
    fn writing_that_went_on_while_an_edit_merged_does_not_double_its_line() {
        let folder = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(folder.path()).unwrap();
        open(&mut notes, "a", "2026-11-28");
        edit(&mut notes, "a", "page:ideas", 1, "One");
        edit(&mut notes, "b", "page:ideas", 2, "One\nfrom b");
        edit(&mut notes, "a", "page:ideas", 2, "One coupon");
        let went_on = ToNotes::Edit {
            view: "a".to_owned(),
            leaf: "page:ideas".to_owned(),
            seq: 1,
            base: 4,
            was: Some("One coupon".to_owned()),
            text: "One coupon each".to_owned(),
            ink: None,
            files: None,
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

    fn lines(seed: u32, count: usize) -> String {
        let mut seed = seed;
        (0..count)
            .map(|_| {
                (0..50)
                    .map(|_| {
                        seed ^= seed << 13;
                        seed ^= seed >> 17;
                        seed ^= seed << 5;
                        char::from(b'a' + (seed % 26) as u8)
                    })
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn packed(notes: &Notes, day: &str) -> usize {
        let monday = date::monday(day.trim_start_matches("day:")).unwrap();
        notes.units[&format!("week:{monday}")].local.encode().len()
    }

    #[test]
    fn a_day_that_a_merge_made_too_long_takes_a_shorter_edit_and_no_longer_one() {
        let (one, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (mut mac, mut phone) = (
            Notes::open(one.path()).unwrap(),
            Notes::open(other.path()).unwrap(),
        );
        let mut kept = BTreeMap::new();
        let day = "day:2026-11-28";
        open(&mut mac, "m", "2026-11-28");
        open(&mut phone, "p", "2026-11-28");
        edit(&mut mac, "m", day, 1, "start");
        trade(&mut mac, &mut phone, &mut kept);
        let (mine, theirs) = (lines(0x9E37_79B9, 700), lines(0x85EB_CA6B, 700));
        let (at_mac, at_phone) = (mac.rev(day), phone.rev(day));
        edit(&mut mac, "m", day, at_mac, &format!("start\n{mine}"));
        edit(&mut phone, "p", day, at_phone, &format!("start\n{theirs}"));
        trade(&mut mac, &mut phone, &mut kept);
        let merged = text(&phone, day);
        assert!(merged.contains(&mine) && merged.contains(&theirs));
        assert!(packed(&phone, day) > MOST_UNIT_BYTES);

        let shorter = merged.rsplit_once('\n').unwrap().0.to_owned();
        let at = phone.rev(day);
        let answer = edit(&mut phone, "p", day, at, &shorter);
        assert!(matches!(&answer[0], ToView::Saved { .. }));
        assert_eq!(text(&phone, day), shorter);

        let longer = format!("{shorter}\nmore");
        let at = phone.rev(day);
        let answer = edit(&mut phone, "p", day, at, &longer);
        assert!(matches!(&answer[0], ToView::Full { .. }));
        assert_eq!(text(&phone, day), shorter);
    }

    #[test]
    fn deleting_one_letter_from_an_oversized_page_can_make_its_compressed_copy_larger() {
        let folder = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(folder.path()).unwrap();
        let mut words = lines(0x9E37_79B9, 1120).replace('\n', "");
        let page = Unit::Page {
            body: Body {
                text: words.clone(),
                ..Body::default()
            },
        };
        notes.fetched("page:ideas", 1, &page.encode()).unwrap();
        open(&mut notes, "v", "2026-11-28");
        words.remove(10);
        let rev = notes.rev("page:ideas");
        assert!(matches!(
            edit(&mut notes, "v", "page:ideas", rev, &words)[0],
            ToView::Saved { .. }
        ));
        assert_eq!(text(&notes, "page:ideas"), words);
    }

    #[test]
    fn notes_kept_with_no_account_join_whole_when_a_day_grows_too_long() {
        let folders = tempfile::tempdir().unwrap();
        let [account, own] = ["account", "own"].map(|name| folders.path().join(name));
        let day = "day:2026-11-28";
        let (signed_in, alone) = (lines(0x9E37_79B9, 700), lines(0x85EB_CA6B, 700));
        let names = |side: &str| (0..70).map(|at| format!("{side}{at}")).collect::<Vec<_>>();
        let (theirs, ours) = (names("a"), names("o"));
        {
            let mut synced = Notes::open(&account).unwrap();
            open(&mut synced, "a", "2026-11-28");
            list(
                &mut synced,
                "a",
                1,
                &theirs.iter().map(String::as_str).collect::<Vec<_>>(),
            );
            edit(&mut synced, "a", day, 1, &signed_in);
            let mut kept = Notes::open(&own).unwrap();
            open(&mut kept, "o", "2026-11-28");
            list(
                &mut kept,
                "o",
                1,
                &ours.iter().map(String::as_str).collect::<Vec<_>>(),
            );
            edit(&mut kept, "o", day, 1, &alone);
        }
        Notes::take_in(&account, &own).unwrap();
        assert!(!own.exists());
        let mut synced = Notes::open(&account).unwrap();
        let joined = text(&synced, day);
        assert!(joined.contains(&signed_in) && joined.contains(&alone));
        assert!(packed(&synced, day) > MOST_UNIT_BYTES);
        assert_eq!(synced.pages().len(), 140);

        open(&mut synced, "a", "2026-11-28");
        let fewer: Vec<String> = synced
            .pages()
            .into_iter()
            .skip(1)
            .map(|page| page.id)
            .collect();
        let at = synced.rev(PAGES);
        list(
            &mut synced,
            "a",
            at,
            &fewer.iter().map(String::as_str).collect::<Vec<_>>(),
        );
        assert_eq!(synced.pages().len(), 139);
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
                files: BTreeMap::new(),
            },
        };
        notes.fetched("page:ideas", 1, &theirs.encode()).unwrap();
        assert_eq!(text(&notes, "page:ideas"), "theirs\nmine");
        assert_eq!(notes.push().unwrap().unwrap().expected, 1);
    }

    #[test]
    fn one_oversized_unit_stays_local_without_blocking_others_then_syncs_when_shortened() {
        let folder = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(folder.path()).unwrap();
        open(&mut notes, "v", "2026-11-28");
        edit(&mut notes, "v", "page:a", 1, "long writing");
        edit(&mut notes, "v", "page:b", 1, "another page");
        assert_eq!(notes.push().unwrap().unwrap().unit, "page:a");
        notes.too_large().unwrap();
        assert_eq!(notes.push().unwrap().unwrap().unit, "page:b");
        notes.pushed(1).unwrap();
        assert!(notes.push().unwrap().is_none());
        assert!(
            matches!(said(&notes.sync()).as_slice(), [ToView::Sync { oversized: Some(unit), .. }] if unit == "page:a")
        );
        assert_eq!(text(&notes, "page:a"), "long writing");
        let rev = notes.rev("page:a");
        edit(&mut notes, "v", "page:a", rev, "short");
        assert!(matches!(
            said(&notes.sync()).as_slice(),
            [ToView::Sync {
                oversized: None,
                unsent: true,
                ..
            }]
        ));
        assert_eq!(notes.push().unwrap().unwrap().unit, "page:a");
        notes.pushed(1).unwrap();
        assert!(matches!(
            said(&notes.sync()).as_slice(),
            [ToView::Sync {
                oversized: None,
                unsent: false,
                ..
            }]
        ));
    }

    #[test]
    fn a_notebook_taken_into_another_adds_its_writing_once_and_reaches_the_other_devices() {
        let folders = tempfile::tempdir().unwrap();
        let [account, own, copy, far] =
            ["account", "own", "copy", "far"].map(|name| folders.path().join(name));
        let mut phone = Notes::open(&far).unwrap();
        let mut kept = BTreeMap::new();
        {
            let mut synced = Notes::open(&account).unwrap();
            open(&mut synced, "a", "2026-11-28");
            list(&mut synced, "a", 1, &["plan"]);
            edit(&mut synced, "a", "page:plan", 1, "Monday");
            edit(&mut synced, "a", "day:2026-11-28", 1, "[ ] Call Leo");
            trade(&mut synced, &mut phone, &mut kept);
            let mut alone = Notes::open(&own).unwrap();
            open(&mut alone, "o", "2026-11-28");
            list(&mut alone, "o", 1, &["ideas"]);
            edit(&mut alone, "o", "page:ideas", 1, "A boat");
            edit(&mut alone, "o", "day:2026-11-28", 1, "[ ] Buy milk");
        }
        std::fs::create_dir(&copy).unwrap();
        for file in std::fs::read_dir(&own).unwrap() {
            let file = file.unwrap();
            std::fs::copy(file.path(), copy.join(file.file_name())).unwrap();
        }
        for from in [&own, &copy] {
            Notes::take_in(&account, from).unwrap();
            assert!(!from.exists());
        }
        let mut synced = Notes::open(&account).unwrap();
        open(&mut synced, "a", "2026-11-28");
        trade(&mut synced, &mut phone, &mut kept);
        open(&mut phone, "p", "2026-11-28");
        for notes in [&synced, &phone] {
            let pages: Vec<String> = notes.pages().into_iter().map(|page| page.id).collect();
            assert_eq!(pages, ["ideas", "plan"]);
            assert_eq!(text(notes, "page:plan"), "Monday");
            assert_eq!(text(notes, "page:ideas"), "A boat");
            assert_eq!(text(notes, "day:2026-11-28"), "[ ] Call Leo\n[ ] Buy milk");
        }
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
    fn attached_files_sync_between_devices_and_oversized_files_are_refused() {
        let (one, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (mut mac, mut phone) = (
            Notes::open(one.path()).unwrap(),
            Notes::open(other.path()).unwrap(),
        );
        let mut kept = BTreeMap::new();
        open(&mut mac, "m", "2026-11-28");
        open(&mut phone, "p", "2026-11-28");

        let put = ToNotes::PutFile {
            view: "m".to_owned(),
            id: "img1".to_owned(),
            name: "sketch.png".to_owned(),
            mime: "image/png".to_owned(),
            size: 12,
            data: "aGVsbG8gd29ybGQ=".to_owned(),
        };
        let saved = said(
            &mac.frame(&serde_json::to_string(&put).unwrap())
                .unwrap()
                .frames,
        );
        assert!(matches!(&saved[0], ToView::FileSaved { id, ok: true, .. } if id == "img1"));

        trade(&mut mac, &mut phone, &mut kept);

        let get = ToNotes::GetFile {
            view: "p".to_owned(),
            id: "img1".to_owned(),
        };
        let loaded = said(
            &phone
                .frame(&serde_json::to_string(&get).unwrap())
                .unwrap()
                .frames,
        );
        assert!(matches!(
            &loaded[0],
            ToView::File { id, name, data, .. } if id == "img1" && name == "sketch.png" && data == "aGVsbG8gd29ybGQ="
        ));

        let mut seed = 0x1234_5678_u32;
        let huge: String = (0..120_000)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                char::from(b'A' + (seed % 26) as u8)
            })
            .collect();
        let refused = said(
            &mac.frame(
                &serde_json::to_string(&ToNotes::PutFile {
                    view: "m".to_owned(),
                    id: "big1".to_owned(),
                    name: "huge.bin".to_owned(),
                    mime: "application/octet-stream".to_owned(),
                    size: 120_000,
                    data: huge,
                })
                .unwrap(),
            )
            .unwrap()
            .frames,
        );
        assert!(matches!(&refused[0], ToView::FileSaved { id, ok: false, .. } if id == "big1"));
    }

    #[test]
    fn a_partial_opening_does_not_lose_the_rest_of_the_week() {
        let folder = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(folder.path()).unwrap();
        let text = "a".repeat(220 * 1024);
        for day in 23..=28 {
            let leaf = format!("day:2026-11-{day}");
            assert!(
                notes
                    .put(
                        &leaf,
                        Body {
                            text: text.clone(),
                            ..Body::default()
                        }
                    )
                    .unwrap()
            );
        }
        let opened = open(&mut notes, "v", "2026-11-28");
        let ToView::Book { week, leaves, .. } = &opened[0] else {
            panic!("no book")
        };
        assert!(week.is_none() && leaves.len() < 6);
        let answer = notes
            .frame(r#"{"type":"week","view":"v","monday":"2026-11-23"}"#)
            .unwrap();
        assert!(
            matches!(said(&answer.frames).as_slice(), [ToView::Week { leaves, .. }]
            if leaves.len() == 6 && leaves.last().unwrap().body.text == text)
        );
    }

    #[test]
    fn search_and_day_summaries_find_notes_across_earlier_weeks() {
        let folder = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(folder.path()).unwrap();
        open(&mut notes, "v", "2026-11-28");
        list(&mut notes, "v", 1, &["roadmap"]);
        edit(
            &mut notes,
            "v",
            "page:roadmap",
            1,
            "# Launch Notes\nShip the table widget #release",
        );
        edit(
            &mut notes,
            "v",
            "day:2026-10-12",
            1,
            "Architecture review #arch\n[ ] Check sync latency",
        );

        let opened = open(&mut notes, "v", "2026-11-28");
        let ToView::Book { days, .. } = &opened[0] else {
            panic!("expected Book frame");
        };
        assert!(
            days.iter()
                .any(|d| d.day == "2026-10-12" && d.title.contains("Architecture review"))
        );

        let found = said(
            &notes
                .frame(
                    &serde_json::to_string(&ToNotes::Search {
                        view: "v".to_owned(),
                        query: "architecture".to_owned(),
                    })
                    .unwrap(),
                )
                .unwrap()
                .frames,
        );
        assert!(matches!(
            &found[0],
            ToView::SearchResult { leaves, .. } if leaves == &["day:2026-10-12"]
        ));
    }

    #[test]
    fn rollover_ignores_tasks_inside_todays_code_fence() {
        let folder = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(folder.path()).unwrap();
        open(&mut notes, "v", "2026-11-27");
        edit(&mut notes, "v", "day:2026-11-27", 1, "[ ] Rotate keys");
        edit(
            &mut notes,
            "v",
            "day:2026-11-28",
            1,
            "Notes\n```md\n[ ] Rotate keys\n```",
        );
        open(&mut notes, "v", "2026-11-28");
        assert_eq!(text(&notes, "day:2026-11-27"), "");
        assert_eq!(
            text(&notes, "day:2026-11-28"),
            "Notes\n[ ] Rotate keys\n```md\n[ ] Rotate keys\n```"
        );
    }

    #[test]
    fn file_sync_notifies_views_and_drop_file_cleans_unreferenced_blob() {
        let (one, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (mut mac, mut phone) = (
            Notes::open(one.path()).unwrap(),
            Notes::open(other.path()).unwrap(),
        );
        open(&mut mac, "m", "2026-11-28");
        open(&mut phone, "p", "2026-11-28");
        let put = ToNotes::PutFile {
            view: "m".to_owned(),
            id: "f1".to_owned(),
            name: "doc.txt".to_owned(),
            mime: "text/plain".to_owned(),
            size: 5,
            data: "aGVsbG8=".to_owned(),
        };
        mac.frame(&serde_json::to_string(&put).unwrap()).unwrap();
        let pushed = mac.push().unwrap().unwrap();
        let arrived = said(&phone.fetched(&pushed.unit, 1, &pushed.bytes).unwrap());
        assert!(
            arrived
                .iter()
                .any(|msg| matches!(msg, ToView::FileChanged { id } if id == "f1"))
        );

        // Unreferenced unsynced local file is deleted completely by DropFile.
        let orphan = ToNotes::PutFile {
            view: "p".to_owned(),
            id: "orphan1".to_owned(),
            name: "tmp.txt".to_owned(),
            mime: "text/plain".to_owned(),
            size: 5,
            data: "aGVsbG8=".to_owned(),
        };
        phone
            .frame(&serde_json::to_string(&orphan).unwrap())
            .unwrap();
        phone
            .frame(
                &serde_json::to_string(&ToNotes::DropFile {
                    id: "orphan1".to_owned(),
                })
                .unwrap(),
            )
            .unwrap();
        assert!(phone.push().unwrap().is_none());
    }
}
