use std::{
    cell::LazyCell,
    collections::{BTreeMap, BTreeSet, VecDeque},
    io,
    ops::Bound,
    path::Path,
};

use crate::{
    body::{Body, subsequence, task},
    book::{self, PAGES, PageEntry, Unit},
    chunks,
    contract::{
        DayEntry, LeafState, LeafSummary, MOST_CATEGORY_CHARS, MOST_EDIT_BYTES, MOST_EDIT_PARTS,
        MOST_FILE_BYTES, MOST_NAME_CHARS, MOST_PAGES, MOST_VIEW_PART_BYTES, MOST_VIEW_PARTS, Reach,
        ToNotes, ToView,
    },
    date,
    edit::{Changes, EditBase},
    merge,
    store::{Receipt, Replica, Store},
};

const MOST_UNIT_BYTES: usize = 30 * 1024;
const MOST_SKETCH_UNIT_BYTES: usize = 256 * 1024;
const MOST_FILE_UNIT_BYTES: usize = 34 * 1024;
const MOST_BOOK_LEAF_BYTES: usize = 1024 * 1024;
const MOST_CATEGORIES: usize = 64;
const MOST_PAST: usize = 96;
const MOST_PAST_OF_LEAF: usize = 12;
const MOST_PAST_LISTS: usize = 16;
const MOST_UNANSWERED: usize = 4;
const MOST_PARTIAL_EDITS: usize = 4;
const MOST_PARTIAL_BYTES: usize = MOST_EDIT_BYTES;
const MOST_RECLAIMED_FILES: usize = 12;

struct Edit {
    seq: u32,
    epoch: String,
    base: EditBase,
    restore: Option<Changes>,
    change: Changes,
}

impl Edit {
    fn apply(self, base: Body, now: &Body) -> Option<(Body, Body)> {
        let from = match self.restore {
            Some(restore) => restore.apply(base)?,
            None => base,
        };
        let mine = self.change.apply(from.clone())?;
        let merged = if &from == now {
            let mut clean = mine.clone();
            clean.tidy();
            clean
        } else {
            merge::body(&from, &mine, now)
        };
        Some((mine, merged))
    }
}

#[derive(Debug)]
enum Submitted {
    Revision(u32),
    BeforeMerge(Body),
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
    pub artwork: Option<crate::ArtworkRequest>,
    pub changed: bool,
}

#[derive(Debug)]
struct PreparedPut {
    name: String,
    next: Replica,
    local: Unit,
    was: Body,
    body: Body,
    changed: bool,
}

#[derive(Debug)]
struct PartialEdit {
    seq: u32,
    epoch: String,
    total: u16,
    bytes: usize,
    parts: Vec<Option<String>>,
    rejected: bool,
}

#[derive(Debug)]
pub struct Notes {
    store: Store,
    epoch: String,
    submitted: VecDeque<(Receipt, Submitted)>,
    partials: BTreeMap<(String, String), PartialEdit>,
    reclaimed_files: VecDeque<(String, Unit)>,
    units: BTreeMap<String, Replica>,
    revs: BTreeMap<String, u32>,
    past: VecDeque<(String, u32, Body)>,
    past_pages: VecDeque<(u32, Vec<PageEntry>, Vec<String>)>,
    views: BTreeSet<String>,
    reply_id: u32,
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
        let mut nonce = [0; 16];
        getrandom::fill(&mut nonce).map_err(io::Error::other)?;
        let mut notes = Self {
            store,
            epoch: format!("{:032x}", u128::from_le_bytes(nonce)),
            submitted: VecDeque::new(),
            partials: BTreeMap::new(),
            reclaimed_files: VecDeque::new(),
            units,
            revs: BTreeMap::new(),
            past: VecDeque::new(),
            past_pages: VecDeque::new(),
            views: BTreeSet::new(),
            reply_id: 0,
            sending: None,
            pushed_last: String::new(),
            refused: BTreeMap::new(),
            full: false,
            reach: Reach::default(),
            told: None,
            wrote: false,
        };
        notes.resume_waiting(&mut Vec::new())?;
        notes.discard_unattached()?;
        Ok(notes)
    }

    pub fn unreadable(&self) -> usize {
        self.store.unread()
    }

    /// Keep the merged copy on disk before removing the original, even when it exceeds an edit limit.
    pub fn take_in(folder: &Path, from: &Path) -> io::Result<()> {
        let mut target = Self::open(folder)?;
        let source = Self::open(from)?;
        for (name, their) in &source.units {
            if matches!(their.local, Unit::Ink { .. }) {
                continue;
            }
            let Some(blank) = Unit::blank(name) else {
                continue;
            };
            if std::mem::discriminant(&their.local) != std::mem::discriminant(&blank) {
                continue;
            }
            let next = target
                .units
                .get(name)
                .cloned()
                .unwrap_or_else(|| Replica::new(blank));
            let mine = next.local.expanded(&target.units)?;
            let theirs = their.local.expanded(&source.units)?;
            let mut both = Unit::merged(&Unit::shared(&theirs, &mine), &theirs, &mine);
            if both != mine {
                target.archive(&mut both, &[&next.local])?;
                let old = target.write_local(name.clone(), next, both)?;
                target.retire(old)?;
            }
            source.store.forget(name)?;
        }
        if source.unreadable() == 0 {
            for (name, replica) in &source.units {
                if matches!(replica.local, Unit::Ink { .. }) {
                    source.store.forget(name)?;
                }
            }
        }
        drop(std::fs::remove_dir(from));
        Ok(())
    }

    pub fn frame(&mut self, frame: &str) -> io::Result<Answer> {
        if frame.len() > crate::MOST_FRAME_BYTES {
            return Ok(Answer::default());
        }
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
                let mut previews = BTreeMap::new();
                for page in &pages {
                    let leaf = format!("page:{}", page.id);
                    if let Some(Unit::Page { body }) = self.units.get(&leaf).map(|r| &r.local) {
                        previews.insert(leaf, summarize(body));
                    }
                }
                let mut used = serde_json::to_vec(&ToView::Book {
                    to: view.clone(),
                    epoch: self.epoch.clone(),
                    rev: self.rev(PAGES),
                    pages: pages.clone(),
                    categories: categories.clone(),
                    days: Vec::new(),
                    leaves: Vec::new(),
                    previews: Some(previews.clone()),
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
                let (days_here, deferred) = self.week(&monday);
                let mut week = deferred.is_empty().then_some(monday);
                for state in days_here {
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
                    if let Some(state) = self.opening_leaf(format!("page:{}", page.id))
                        && fits_opening(&mut used, &state, MOST_BOOK_LEAF_BYTES)
                    {
                        previews.remove(&state.leaf);
                        leaves.push(state);
                    }
                }
                out.insert(
                    0,
                    ToView::Book {
                        to: view,
                        epoch: self.epoch.clone(),
                        rev: self.rev(PAGES),
                        pages,
                        categories,
                        days,
                        leaves,
                        previews: (!previews.is_empty()).then_some(previews),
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
                    let (leaves, deferred) = self.week(&monday);
                    out.push(ToView::Week {
                        to: view,
                        monday,
                        leaves,
                        deferred,
                    });
                }
            }
            ToNotes::GetLeaf { view: _, leaf } => {
                if book::unit_of(&leaf).is_some() && !self.awaiting_first_copy(&leaf) {
                    out.push(ToView::Leaf {
                        rev: self.rev(&leaf),
                        body: self.current_body(&leaf)?,
                        leaf,
                    });
                }
            }
            ToNotes::Edit {
                view,
                leaf,
                seq,
                epoch,
                base,
                restore,
                change,
            } => {
                if let Some(partial) = self.partials.get(&(view.clone(), leaf.clone()))
                    && partial.seq <= seq
                {
                    self.partials.remove(&(view.clone(), leaf.clone()));
                }
                let mine = Edit {
                    seq,
                    epoch,
                    base,
                    restore,
                    change,
                };
                self.edit(view, &leaf, mine, &mut out)?;
            }
            ToNotes::EditPart {
                view,
                leaf,
                seq,
                epoch,
                index,
                total,
                part,
            } => self.edit_part(view, leaf, seq, epoch, index, total, part, &mut out)?,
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
            ToNotes::Artwork(request) => {
                return Ok(Answer {
                    artwork: self.views.contains(&request.view).then_some(request),
                    ..Answer::default()
                });
            }
            ToNotes::DropFile { id } => self.reclaim_files(&[id])?,
            ToNotes::Search { view, query } => self.search(view, &query, &mut out),
            ToNotes::Close { view } => {
                self.views.remove(&view);
                self.partials.retain(|(v, _), _| v != &view);
            }
            ToNotes::Add { day, text } => self.add(&day, &text, &mut out)?,
        }
        Ok(Answer {
            frames: self.frames(&out)?,
            changed: std::mem::take(&mut self.wrote),
            artwork: None,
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
                .find(|(name, replica)| {
                    replica.dirty
                        && replica.waiting.is_none()
                        && !self.refused.contains_key(*name)
                        && (!matches!(replica.local, Unit::Ink { .. })
                            || replica.local.is_blank()
                            || self.references(name))
                        && replica.local.blocks().all(|key| {
                            self.units
                                .get(key)
                                .is_some_and(|r| r.version > 0 && !r.dirty && !r.local.is_blank())
                        })
                })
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
        let mut expired = BTreeSet::new();
        if !replica.unanswered.contains(&replica.local) {
            let mut next = replica.clone();
            if next.unanswered.len() == MOST_UNANSWERED {
                expired.extend(next.unanswered.remove(0).blocks().map(str::to_owned));
            }
            next.unanswered.push(next.local.clone());
            self.store.keep(&name, &next)?;
            *replica = next;
        }
        let expected = replica.version;
        let sent = replica.local.clone();
        self.retire(expired)?;
        self.sending = Some((name.clone(), sent));
        self.pushed_last.clone_from(&name);
        Ok(Some(Push {
            unit: name,
            expected,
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
        let old = chunks::referenced(replica);
        let mut next = replica.clone();
        next.unanswered.clear();
        next.version = version;
        next.dirty = next.local != sent;
        next.base = next.dirty.then_some(sent);
        self.store.keep(&name, &next)?;
        *replica = next;
        self.refused.remove(&name);
        self.retire(old)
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
        let expired = sent.blocks().map(str::to_owned).collect();
        if replica.unanswered.contains(&sent) {
            let mut next = replica.clone();
            next.unanswered.retain(|unanswered| unanswered != &sent);
            self.store.keep(&name, &next)?;
            *replica = next;
        }
        if replica.local == sent {
            self.refused.insert(name, why);
        }
        self.retire(expired)
    }

    pub fn fetched(&mut self, unit: &str, version: u64, bytes: &[u8]) -> io::Result<Vec<String>> {
        let Some(blank) = Unit::blank(unit) else {
            return Ok(Vec::new());
        };
        let Some(theirs) = Unit::decode(bytes) else {
            return Ok(Vec::new());
        };
        if std::mem::discriminant(&theirs) != std::mem::discriminant(&blank)
            || theirs
                .blocks()
                .any(|key| !matches!(Unit::blank(key), Some(Unit::Ink { .. })))
        {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        self.accept(unit, version, theirs, &mut out)?;
        if unit.starts_with("ink:") {
            self.resume_waiting(&mut out)?;
        }
        Ok(self.said(&out))
    }

    fn resume_waiting(&mut self, out: &mut Vec<ToView>) -> io::Result<()> {
        let ready = self
            .units
            .iter()
            .filter_map(|(name, r)| {
                let (version, pending) = r.waiting.as_ref()?;
                (!pending.missing_ink(&self.units))
                    .then(|| (name.clone(), *version, pending.clone()))
            })
            .collect::<Vec<_>>();
        for (name, version, unit) in ready {
            self.accept(&name, version, unit, out)?;
        }
        Ok(())
    }

    fn accept(
        &mut self,
        unit: &str,
        version: u64,
        theirs: Unit,
        out: &mut Vec<ToView>,
    ) -> io::Result<()> {
        let Some(blank) = Unit::blank(unit) else {
            return Ok(());
        };
        let mut next = self
            .units
            .get(unit)
            .cloned()
            .unwrap_or_else(|| Replica::new(blank));
        if version <= next.version || next.waiting.as_ref().is_some_and(|(v, _)| version < *v) {
            return Ok(());
        }
        let old = chunks::referenced(&next);
        if theirs.missing_ink(&self.units) {
            next.waiting = Some((version, theirs));
            self.store.keep(unit, &next)?;
            self.units.insert(unit.to_owned(), next);
            return self.retire(old);
        }
        next.waiting = None;
        let sent = std::mem::take(&mut next.unanswered);
        let before = next.local.expanded(&self.units)?;
        let Ok(incoming) = theirs.expanded(&self.units) else {
            return Ok(());
        };
        if matches!(theirs, Unit::Ink { .. }) {
            if !theirs.is_blank() && !next.local.is_blank() && next.local != theirs {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "an ink block changed",
                ));
            }
            if !theirs.is_blank() || !self.references(unit) {
                next.local.clone_from(&theirs);
            }
        } else if !next.dirty {
            next.local.clone_from(&theirs);
        } else if !sent.contains(&theirs) {
            let base = match &next.base {
                Some(unit) => unit.expanded(&self.units)?,
                None => Unit::shared(&before, &incoming),
            };
            let mut merged = Unit::merged(&base, &before, &incoming);
            if merged == incoming {
                next.local.clone_from(&theirs);
            } else if merged != before {
                self.archive(&mut merged, &[&next.local, &theirs])?;
                next.local = merged;
            }
        }
        next.version = version;
        next.dirty = next.local != theirs;
        next.base = next.dirty.then_some(theirs);
        let after = next.local.expanded(&self.units)?;
        self.store.keep(unit, &next)?;
        self.units.insert(unit.to_owned(), next);
        self.sending.take_if(|(name, _)| name == unit);
        self.refused.remove(unit);
        self.changed(unit, &before, &after, out)?;
        self.retire(old)
    }

    pub fn start_over(&mut self) -> io::Result<()> {
        self.sending = None;
        self.refused.clear();
        for (name, replica) in &mut self.units {
            let mut next = replica.clone();
            next.unanswered.clear();
            next.waiting = None;
            next.version = 0;
            next.base = None;
            next.dirty = !next.local.is_blank();
            self.store.keep(name, &next)?;
            *replica = next;
        }
        self.discard_unattached()
    }

    pub fn versions(&self) -> impl Iterator<Item = (&str, u64)> {
        self.units
            .iter()
            .map(|(name, replica)| (name.as_str(), replica.version))
    }

    fn said(&mut self, out: &[ToView]) -> Vec<String> {
        if self.views.is_empty() {
            return Vec::new();
        }
        self.frames(out).unwrap_or_default()
    }

    fn frames(&mut self, out: &[ToView]) -> io::Result<Vec<String>> {
        let mut frames = Vec::new();
        for message in out {
            let json = serde_json::to_string(message)?;
            if json.len() <= 2 * MOST_VIEW_PART_BYTES {
                frames.push(json);
                continue;
            }
            let mut rest = json.as_str();
            let mut parts = Vec::new();
            while !rest.is_empty() {
                let (part, tail) = rest.split_at(rest.floor_char_boundary(MOST_VIEW_PART_BYTES));
                parts.push(part);
                rest = tail;
            }
            let total = parts.len();
            if total > MOST_VIEW_PARTS {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "oversized notebook reply",
                ));
            }
            self.reply_id = self.reply_id.wrapping_add(1);
            for (index, part) in parts.into_iter().enumerate() {
                let frame = ToView::Part {
                    id: self.reply_id,
                    index,
                    total,
                    part: part.to_owned(),
                };
                frames.push(serde_json::to_string(&frame)?);
            }
        }
        Ok(frames)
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

    fn stored_body(&self, leaf: &str) -> Body {
        let Some((unit, day)) = book::unit_of(leaf) else {
            return Body::default();
        };
        match (self.units.get(&unit).map(|replica| &replica.local), day) {
            (Some(Unit::Page { body }), None) => body.clone(),
            (Some(Unit::Week { days }), Some(day)) => days.get(day).cloned().unwrap_or_default(),
            _ => Body::default(),
        }
    }

    fn current_body(&self, leaf: &str) -> io::Result<Body> {
        let rev = self.rev(leaf);
        if let Some((_, _, body)) = self
            .past
            .iter()
            .rev()
            .find(|(name, at, _)| name == leaf && *at == rev)
        {
            return Ok(body.clone());
        }
        chunks::body(self.stored_body(leaf), &self.units)
    }

    #[cfg(test)]
    fn body(&self, leaf: &str) -> Body {
        self.current_body(leaf).unwrap()
    }

    fn awaiting_first_copy(&self, leaf: &str) -> bool {
        let Some((unit, day)) = book::unit_of(leaf) else {
            return false;
        };
        let Some(replica) = self.units.get(&unit) else {
            return false;
        };
        match (&replica.local, &replica.waiting, day) {
            (Unit::Page { body }, Some(_), None) => body.is_blank() && !replica.dirty,
            (Unit::Week { days }, Some((_, Unit::Week { days: incoming })), Some(day)) => {
                !days.contains_key(day) && incoming.contains_key(day)
            }
            _ => false,
        }
    }

    fn opening_leaf(&self, leaf: String) -> Option<LeafState> {
        let body = self.stored_body(&leaf);
        if body.ink.values().any(chunks::sealed)
            || (body.is_blank() && self.awaiting_first_copy(&leaf))
        {
            return None;
        }
        Some(LeafState {
            rev: self.rev(&leaf),
            leaf,
            body: chunks::body(body, &self.units).ok()?,
        })
    }

    fn week(&self, monday: &str) -> (Vec<LeafState>, Vec<String>) {
        let mut leaves = Vec::new();
        let mut deferred = Vec::new();
        if let Some(replica) = self.units.get(&format!("week:{monday}"))
            && let Unit::Week { days } = &replica.local
        {
            for day in days.keys() {
                let leaf = format!("day:{day}");
                if let Some(state) = self.opening_leaf(leaf.clone()) {
                    leaves.push(state);
                } else {
                    deferred.push(leaf);
                }
            }
            if let Some((_, Unit::Week { days: incoming })) = &replica.waiting {
                deferred.extend(
                    incoming
                        .keys()
                        .filter(|day| !days.contains_key(*day))
                        .map(|day| format!("day:{day}")),
                );
            }
        }
        (leaves, deferred)
    }

    fn prepare_put(&self, leaf: &str, body: Body, receipt: Option<Receipt>) -> Option<PreparedPut> {
        let (name, day) = book::unit_of(leaf)?;
        let blank = Unit::blank(&name)?;
        if !chunks::fits(&body) {
            return None;
        }
        let was = self.current_body(leaf).ok()?;
        let mut next = self
            .units
            .get(&name)
            .cloned()
            .unwrap_or_else(|| Replica::new(blank));
        let mut local = next.local.clone();
        let mut stored = body.clone();
        chunks::reuse(&mut stored, &was, &self.stored_body(leaf));
        match (&mut local, day) {
            (Unit::Page { body: page }, None) => *page = stored,
            (Unit::Week { days }, Some(day)) if body.is_blank() => {
                days.remove(day);
            }
            (Unit::Week { days }, Some(day)) => {
                days.insert(day.to_owned(), stored);
            }
            _ => return None,
        }
        if let Some(receipt) = receipt {
            next.record(receipt);
        }
        let changed = was != body;
        if changed {
            let only_removes = LazyCell::new(|| body.only_removes_from(&was));
            let fits = |sketches, limit| {
                local.edit_content(sketches).fits_edit(
                    Some(&next.local.edit_content(sketches)),
                    limit,
                    || *only_removes,
                )
            };
            if !fits(false, MOST_UNIT_BYTES)
                || ((local.has_sketch() || next.local.has_sketch())
                    && !fits(true, MOST_SKETCH_UNIT_BYTES))
            {
                return None;
            }
        }
        Some(PreparedPut {
            name,
            next,
            local,
            was,
            body,
            changed,
        })
    }

    fn commit_put(
        &mut self,
        leaf: &str,
        mut prepared: PreparedPut,
        record: bool,
    ) -> io::Result<()> {
        if !prepared.changed {
            if record {
                self.store.keep(&prepared.name, &prepared.next)?;
                self.units.insert(prepared.name, prepared.next);
            }
            return Ok(());
        }
        let sources = prepared
            .next
            .base
            .iter()
            .chain(&prepared.next.unanswered)
            .chain(std::iter::once(&prepared.next.local))
            .collect::<Vec<_>>();
        self.archive(&mut prepared.local, &sources)?;
        let old = self.write_local(prepared.name, prepared.next, prepared.local)?;
        self.turn(leaf, prepared.was, prepared.body);
        self.retire(old)
    }

    fn put(&mut self, leaf: &str, body: Body) -> io::Result<bool> {
        let Some(prepared) = self.prepare_put(leaf, body, None) else {
            return Ok(false);
        };
        self.commit_put(leaf, prepared, false)?;
        Ok(true)
    }

    fn write_local(
        &mut self,
        name: String,
        mut next: Replica,
        local: Unit,
    ) -> io::Result<BTreeSet<String>> {
        let mut old = chunks::referenced(&next);
        if !next.dirty {
            next.base = (next.version > 0).then(|| next.local.clone());
        }
        next.local = local;
        next.dirty = true;
        self.store.keep(&name, &next)?;
        for key in chunks::references(&next) {
            old.remove(key);
        }
        self.refused.remove(&name);
        self.units.insert(name, next);
        self.wrote = true;
        Ok(old)
    }

    fn archive(&mut self, unit: &mut Unit, previous: &[&Unit]) -> io::Result<()> {
        for (name, block) in chunks::archive(unit, previous, &self.units)? {
            if self.units.contains_key(&name) {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "duplicate ink block",
                ));
            }
            let mut replica = Replica::new(block);
            replica.dirty = true;
            self.store.keep(&name, &replica)?;
            self.units.insert(name, replica);
        }
        Ok(())
    }

    fn references(&self, block: &str) -> bool {
        self.units
            .values()
            .any(|r| chunks::references(r).any(|name| name == block))
    }

    fn discard_unattached(&mut self) -> io::Result<()> {
        if self.store.unread() != 0 {
            return Ok(());
        }
        let unattached = self
            .units
            .iter()
            .filter(|(_, r)| {
                r.version == 0 && r.unanswered.is_empty() && matches!(r.local, Unit::Ink { .. })
            })
            .map(|(name, _)| name.clone())
            .collect();
        self.retire(unattached)
    }

    fn retire(&mut self, mut candidates: BTreeSet<String>) -> io::Result<()> {
        if candidates.is_empty() {
            return Ok(());
        }
        for replica in self.units.values() {
            for name in chunks::references(replica) {
                candidates.remove(name);
            }
            if candidates.is_empty() {
                return Ok(());
            }
        }
        for name in candidates {
            let Some(replica) = self.units.get(&name) else {
                continue;
            };
            if !matches!(replica.local, Unit::Ink { .. }) {
                continue;
            }
            if replica.version == 0 && replica.unanswered.is_empty() {
                self.store.forget(&name)?;
                self.units.remove(&name);
            } else if !replica.local.is_blank() {
                let mut next = replica.clone();
                next.local = Unit::Ink {
                    block: chunks::Block::default(),
                };
                next.dirty = true;
                self.store.keep(&name, &next)?;
                self.units.insert(name.clone(), next);
            }
            self.refused.remove(&name);
        }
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
            return self.current_body(leaf).ok();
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
            dropped_files.extend(self.current_body(&leaf)?.files.into_keys());
            self.put(&leaf, Body::default())?;
        }
        self.reclaim_files(&dropped_files)
    }

    fn edit_base(&self, view: &str, leaf: &str, edit: &Edit) -> Option<Body> {
        if edit.epoch != self.epoch || (!self.views.contains(view) && edit.restore.is_none()) {
            return None;
        }
        match edit.base {
            EditBase::Revision(rev) => self.at(leaf, rev),
            EditBase::After { after } => {
                let (_, submitted) = self
                    .submitted
                    .iter()
                    .rev()
                    .find(|(r, _)| r.view == view && r.leaf == leaf && r.seq == after)?;
                match submitted {
                    Submitted::Revision(rev) => self.at(leaf, *rev),
                    Submitted::BeforeMerge(body) => Some(body.clone()),
                }
            }
        }
    }

    fn edit(
        &mut self,
        view: String,
        leaf: &str,
        edit: Edit,
        out: &mut Vec<ToView>,
    ) -> io::Result<()> {
        let seq = edit.seq;
        if !book::is_id(&view) || seq == 0 {
            return Ok(());
        }
        let Some(seen) = self.seen_seq(&view, leaf) else {
            return Ok(());
        };
        if seen >= seq && edit.epoch == self.epoch {
            return self.acknowledge_retry(view, leaf, seq, out);
        }
        let Some(base) = self.edit_base(&view, leaf, &edit) else {
            return self.push_rebase(view, leaf, seq, out);
        };
        let now = self.current_body(leaf)?;
        let rev = self.rev(leaf);
        let receipt = Receipt {
            leaf: leaf.to_owned(),
            view: view.clone(),
            seq,
        };
        let prepared = edit.apply(base, &now).and_then(|(mine, merged)| {
            let put = self.prepare_put(leaf, merged, Some(receipt.clone()))?;
            Some((mine, put))
        });
        let Some((mine, prepared)) = prepared else {
            out.push(ToView::Full {
                to: view,
                leaf: leaf.to_owned(),
                seq,
                epoch: self.epoch.clone(),
                seen,
                rev,
                body: now,
            });
            return Ok(());
        };
        let Some(staged_files) = self.stage_reclaimed_files(&now, &prepared.body) else {
            out.push(ToView::MissingFiles {
                to: view,
                leaf: leaf.to_owned(),
                seq,
                epoch: self.epoch.clone(),
                seen,
                rev,
                body: now,
            });
            return Ok(());
        };
        let merged = prepared.body.clone();
        let restored_files = self.commit_reclaimed_files(staged_files)?;
        self.commit_put(leaf, prepared, true)?;
        for id in restored_files {
            out.push(ToView::FileChanged { id });
        }
        let removed_files: Vec<String> = now
            .files
            .keys()
            .filter(|id| !merged.files.contains_key(*id))
            .cloned()
            .collect();
        self.reclaim_files(&removed_files)?;
        let rev = self.rev(leaf);
        let corrected = merged != mine;
        self.submitted
            .retain(|(r, _)| r.view != view || r.leaf != leaf);
        if self.submitted.len() == MOST_PAST {
            self.submitted.pop_front();
        }
        self.submitted.push_back((
            receipt,
            if corrected {
                Submitted::BeforeMerge(mine)
            } else {
                Submitted::Revision(rev)
            },
        ));
        let others = self.views.iter().any(|other| *other != view);
        out.push(ToView::Saved {
            to: view,
            epoch: self.epoch.clone(),
            leaf: leaf.to_owned(),
            seq,
            rev,
            body: corrected.then(|| merged.clone()),
        });
        if merged != now && others {
            out.push(ToView::Leaf {
                leaf: leaf.to_owned(),
                rev,
                body: merged.clone(),
            });
        }
        if leaf.starts_with("day:")
            && merged != now
            && (merged.ink.is_empty() != now.ink.is_empty()
                || merged.files.is_empty() != now.files.is_empty()
                || (merged.text != now.text
                    && (merged.is_blank() != now.is_blank()
                        || summarize(&merged) != summarize(&now))))
        {
            out.push(ToView::Days { days: self.days() });
        }
        Ok(())
    }

    fn seen_seq(&self, view: &str, leaf: &str) -> Option<u32> {
        let (unit, _) = book::unit_of(leaf)?;
        let receipt = self.units.get(&unit).and_then(|replica| {
            replica
                .receipts
                .iter()
                .find(|r| r.view == view && r.leaf == leaf)
        });
        Some(receipt.map_or(0, |r| r.seq))
    }

    fn acknowledge_retry(
        &self,
        to: String,
        leaf: &str,
        seq: u32,
        out: &mut Vec<ToView>,
    ) -> io::Result<()> {
        out.push(ToView::Saved {
            to,
            epoch: self.epoch.clone(),
            leaf: leaf.to_owned(),
            seq,
            rev: self.rev(leaf),
            body: Some(self.current_body(leaf)?),
        });
        Ok(())
    }

    fn push_rebase(
        &self,
        to: String,
        leaf: &str,
        seq: u32,
        out: &mut Vec<ToView>,
    ) -> io::Result<()> {
        let Some(seen) = self.seen_seq(&to, leaf) else {
            return Ok(());
        };
        out.push(ToView::Rebase {
            to,
            leaf: leaf.to_owned(),
            seq,
            epoch: self.epoch.clone(),
            rev: self.rev(leaf),
            body: self.current_body(leaf)?,
            seen,
        });
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn edit_part(
        &mut self,
        view: String,
        leaf: String,
        seq: u32,
        epoch: String,
        index: u16,
        total: u16,
        part: String,
        out: &mut Vec<ToView>,
    ) -> io::Result<()> {
        if !book::is_id(&view)
            || seq == 0
            || total < 2
            || total > MOST_EDIT_PARTS
            || index >= total
            || part.is_empty()
        {
            return Ok(());
        }
        let Some(seen) = self.seen_seq(&view, &leaf) else {
            return Ok(());
        };
        if epoch != self.epoch {
            if index + 1 == total {
                return self.push_rebase(view, &leaf, seq, out);
            }
            return Ok(());
        }
        if seen >= seq {
            if index + 1 == total {
                return self.acknowledge_retry(view, &leaf, seq, out);
            }
            return Ok(());
        }
        let key = (view.clone(), leaf.clone());
        let reset = match self.partials.get(&key) {
            Some(existing) if existing.seq > seq => return Ok(()),
            Some(existing)
                if existing.seq == seq && existing.epoch == epoch && existing.total == total =>
            {
                if existing.rejected {
                    return Ok(());
                }
                false
            }
            _ => true,
        };
        if reset {
            self.partials.remove(&key);
            if self.partials.len() >= MOST_PARTIAL_EDITS
                && let Some(oldest) = self.partials.keys().next().cloned()
                && let Some(evicted) = self.partials.remove(&oldest)
                && !evicted.rejected
            {
                self.push_rebase(oldest.0, &oldest.1, evicted.seq, out)?;
            }
            self.partials.insert(
                key.clone(),
                PartialEdit {
                    seq,
                    epoch: epoch.clone(),
                    total,
                    bytes: 0,
                    parts: vec![None; usize::from(total)],
                    rejected: false,
                },
            );
        }
        let Some(entry) = self.partials.get_mut(&key) else {
            return Ok(());
        };
        let slot = usize::from(index);
        if let Some(prev) = &entry.parts[slot] {
            if prev == &part {
                return Ok(());
            }
            entry.rejected = true;
            entry.bytes = 0;
            entry.parts.clear();
            return self.push_rebase(view, &leaf, seq, out);
        }
        if entry.bytes.saturating_add(part.len()) > MOST_EDIT_BYTES {
            entry.rejected = true;
            entry.bytes = 0;
            entry.parts.clear();
            out.push(ToView::Full {
                to: view,
                leaf: leaf.clone(),
                seq,
                epoch: self.epoch.clone(),
                seen,
                rev: self.rev(&leaf),
                body: self.current_body(&leaf)?,
            });
            return Ok(());
        }
        let needed = part.len();
        while self.partial_bytes().saturating_add(needed) > MOST_PARTIAL_BYTES {
            let Some(victim) = self.partials.keys().find(|other| *other != &key).cloned() else {
                break;
            };
            if let Some(evicted) = self.partials.remove(&victim)
                && !evicted.rejected
            {
                self.push_rebase(victim.0, &victim.1, evicted.seq, out)?;
            }
        }
        let Some(entry) = self.partials.get_mut(&key) else {
            return Ok(());
        };
        entry.bytes += part.len();
        entry.parts[slot] = Some(part);
        if entry.parts.iter().any(Option::is_none) {
            if index + 1 == total {
                self.partials.remove(&key);
                return self.push_rebase(view, &leaf, seq, out);
            }
            return Ok(());
        }
        let Some(complete) = self.partials.remove(&key) else {
            return Ok(());
        };
        let mut assembled = String::with_capacity(complete.bytes);
        for piece in complete.parts.into_iter().flatten() {
            assembled.push_str(&piece);
        }
        let Ok(ToNotes::Edit {
            view: inner_view,
            leaf: inner_leaf,
            seq: inner_seq,
            epoch: inner_epoch,
            base,
            restore,
            change,
        }) = serde_json::from_str::<ToNotes>(&assembled)
        else {
            return self.push_rebase(view, &leaf, seq, out);
        };
        if inner_view != view || inner_leaf != leaf || inner_seq != seq || inner_epoch != epoch {
            return self.push_rebase(view, &leaf, seq, out);
        }
        self.edit(
            view,
            &leaf,
            Edit {
                seq,
                epoch,
                base,
                restore,
                change,
            },
            out,
        )
    }

    fn partial_bytes(&self) -> usize {
        self.partials.values().map(|entry| entry.bytes).sum()
    }

    fn file_referenced(&self, id: &str) -> bool {
        self.units.values().any(|replica| match &replica.local {
            Unit::Page { body } => body.files.contains_key(id),
            Unit::Week { days } => days.values().any(|body| body.files.contains_key(id)),
            _ => false,
        })
    }

    fn stage_reclaimed_files(&self, now: &Body, merged: &Body) -> Option<Vec<(String, Unit)>> {
        let mut staged = Vec::new();
        for (id, meta) in &merged.files {
            if now.files.contains_key(id) {
                continue;
            }
            let unit_name = format!("file:{id}");
            let unit = self.units.get(&unit_name);
            if unit.is_some_and(|replica| !replica.local.is_blank()) {
                continue;
            }
            if let Some((_, saved)) = self.reclaimed_files.iter().find(|(kept, _)| kept == id) {
                staged.push((id.clone(), saved.clone()));
                continue;
            }
            // Intentionally path-only attachments never had a blob unit; blob-backed or tombstoned ones require bytes.
            if meta.local_path.is_some() && unit.is_none() {
                continue;
            }
            return None;
        }
        Some(staged)
    }

    fn commit_reclaimed_files(&mut self, staged: Vec<(String, Unit)>) -> io::Result<Vec<String>> {
        let mut restored = Vec::with_capacity(staged.len());
        for (id, saved) in staged {
            let unit_name = format!("file:{id}");
            let Some(blank) = Unit::blank(&unit_name) else {
                continue;
            };
            let next = self
                .units
                .get(&unit_name)
                .cloned()
                .unwrap_or_else(|| Replica::new(blank));
            self.write_local(unit_name, next, saved)?;
            self.reclaimed_files.retain(|(kept, _)| kept != &id);
            restored.push(id);
        }
        Ok(restored)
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
            if !next.local.is_blank() {
                self.reclaimed_files.retain(|(kept, _)| kept != id);
                if self.reclaimed_files.len() >= MOST_RECLAIMED_FILES {
                    self.reclaimed_files.pop_front();
                }
                self.reclaimed_files
                    .push_back((id.clone(), next.local.clone()));
            }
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
            self.reclaimed_files.retain(|(kept, _)| kept != id);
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
                let body = self.stored_body(&leaf);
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
                    entries.push(DayEntry {
                        day: day.clone(),
                        summary: summarize(body),
                    });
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
        let mut body = self.current_body(&leaf)?;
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
        if !candidate.fits_edit(
            self.units.get(PAGES).map(|r| &r.local),
            MOST_UNIT_BYTES,
            || subsequence(&now, &merged) && subsequence(&now_cats, &merged_cats),
        ) {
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
        let leaf = format!("day:{today}");
        let body = self.stored_body(&leaf);
        let mut lines = body.lines();
        if lines.is_empty() {
            lines.push("");
        }
        let originals = lines.len();
        let mut kept = BTreeMap::new();
        let mut added = BTreeMap::<Option<usize>, Vec<usize>>::new();
        let mut cleared = Vec::new();
        let earlier = self
            .units
            .values()
            .filter_map(|replica| match &replica.local {
                Unit::Week { days } => Some(days),
                _ => None,
            })
            .flatten()
            .filter(|(day, _)| day.as_str() < today)
            .map(|(day, page)| (day.as_str(), page));
        for (day, page) in std::iter::once((today, &body)).chain(earlier) {
            let mut path = Vec::<(usize, &str)>::new();
            let mut rest = Vec::new();
            let mut moved = false;
            for (index, (line, task)) in page.task_lines().enumerate() {
                let Some(task) = task else {
                    path.clear();
                    rest.push(line);
                    continue;
                };
                let depth = task.indent.len() + task.indent.matches('\t').count();
                while path.last().is_some_and(|(level, _)| *level >= depth) {
                    path.pop();
                }
                let parent = kept.get(&path).copied();
                path.push((depth, task.words));
                if day == today {
                    kept.insert(path.clone(), index);
                } else if task.done {
                    rest.push(line);
                } else {
                    moved = true;
                    kept.entry(path.clone()).or_insert_with(|| {
                        let at = lines.len();
                        lines.push(line);
                        added.entry(parent).or_default().push(at);
                        at
                    });
                }
            }
            if moved {
                cleared.push((format!("day:{day}"), rest.join("\n")));
            }
        }
        if !added.is_empty() {
            let mut order = (0..originals).map(Some).collect::<Vec<_>>();
            let first = lines[0].trim();
            let title = !first.starts_with("```")
                && !(first.starts_with('|') && first.ends_with('|'))
                && task(first).is_none();
            order.insert(usize::from(title), None);
            order.reverse();
            let mut merged = Vec::new();
            while let Some(row) = order.pop() {
                if let Some(at) = row {
                    merged.push(lines[at]);
                }
                if let Some(children) = added.remove(&row) {
                    order.extend(children.into_iter().rev().map(Some));
                }
            }
            let mut body = self.current_body(&leaf)?;
            body.replace_text(merged.join("\n"));
            if !self.put(&leaf, body.clone())? {
                return Ok(());
            }
            out.push(ToView::Leaf {
                leaf: leaf.clone(),
                rev: self.rev(&leaf),
                body,
            });
        }
        for (leaf, text) in cleared {
            let mut body = self.current_body(&leaf)?;
            body.replace_text(text);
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
        .strip_prefix("- ")
        .or_else(|| s.strip_prefix("* "))
        .or_else(|| s.strip_prefix("> "))
    {
        s = rest.trim();
    }
    s
}

fn summarize(body: &Body) -> LeafSummary {
    let mut title = String::new();
    let mut preview = String::new();
    let mut open_tasks = 0u32;
    for (raw, task) in body.task_lines() {
        if task.as_ref().is_some_and(|task| !task.done) {
            open_tasks += 1;
        }
        if !preview.is_empty() {
            continue;
        }
        if crate::body::drawing(raw).is_some() || crate::body::attachment(raw).is_some() {
            continue;
        }
        let clean = task.map_or_else(|| strip_markdown_prefix(raw), |task| task.words.trim());
        if clean.is_empty() || clean == "---" || clean.starts_with("```") {
            continue;
        }
        if title.is_empty() {
            title = clean.chars().take(120).collect();
        } else if preview.is_empty() {
            preview = clean.chars().take(160).collect();
        }
    }
    LeafSummary {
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
        let seq = notes.seen_seq(view, leaf).unwrap() + 1;
        let message = ToNotes::Edit {
            view: view.to_owned(),
            leaf: leaf.to_owned(),
            seq,
            epoch: notes.epoch.clone(),
            base: EditBase::Revision(base),
            restore: None,
            change: Changes {
                text: Some(crate::Splice {
                    at: 0,
                    remove: notes
                        .at(leaf, base)
                        .unwrap_or_default()
                        .text
                        .encode_utf16()
                        .count() as u32,
                    insert: text.to_owned(),
                }),
                ..Changes::default()
            },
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

    fn handwriting(first: u64, count: u64) -> Vec<crate::Stroke> {
        (first..first + count)
            .map(|id| {
                let mut seed = 0x9e37_79b9_u32.wrapping_mul(id as u32 + 1);
                let mut points = vec![3500, id as i32 * 80, 100];
                for _ in 0..60 {
                    seed ^= seed << 13;
                    seed ^= seed >> 17;
                    seed ^= seed << 5;
                    points.extend([
                        (seed & 255) as i32 - 50,
                        ((seed >> 8) & 511) as i32 - 256,
                        ((seed >> 17) & 127) as i32,
                    ]);
                }
                crate::Stroke {
                    id: crate::StrokeId(id),
                    width: 4,
                    points: points.into(),
                    subunits: std::num::NonZeroU8::new(64),
                    row: Some(1),
                    tool: None,
                    color: None,
                }
            })
            .collect()
    }

    #[test]
    fn a_long_handwritten_page_saves_offline_and_only_new_ink_travels_on_append() {
        let folder = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let leaf = "page:writing";
        let mut notes = Notes::open(folder.path()).unwrap();
        open(&mut notes, "view", "2026-12-15");
        notes.full(true);
        for batch in 0..10 {
            let added = handwriting(batch * 180, 180);
            let insert = added
                .iter()
                .enumerate()
                .map(|(i, s)| (batch as usize * 180 + i, s))
                .collect::<Vec<_>>();
            let request = serde_json::json!({
                "type":"edit","view":"view","leaf":leaf,"epoch":notes.epoch,"seq":batch+1,
                "base":notes.rev(leaf),"change":{"ink":{"page:":{"height":1000,"insert":insert}}}
            });
            let response = notes.frame(&request.to_string()).unwrap();
            assert!(matches!(
                said(&response.frames).first(),
                Some(ToView::Saved { body: None, .. })
            ));
        }
        drop(notes);
        let mut notes = Notes::open(folder.path()).unwrap();
        let original = notes.body(leaf);
        assert_eq!(original.ink[crate::ink::PAGE].strokes, handwriting(0, 1800));
        let mut uploads = Vec::new();
        while let Some(push) = notes.push().unwrap() {
            assert!(push.bytes.len() <= 512 * 1024);
            notes.pushed(1).unwrap();
            uploads.push(push);
        }
        let manifest = uploads.pop().unwrap();
        assert_eq!(manifest.unit, leaf);
        assert!(uploads.len() >= 2);
        let mut peer = Notes::open(other.path()).unwrap();
        peer.fetched(leaf, 1, &manifest.bytes).unwrap();
        assert!(peer.body(leaf).is_blank());
        open(&mut peer, "peer", "2026-12-15");
        let read = r#"{"type":"getLeaf","view":"peer","leaf":"page:writing"}"#;
        assert!(peer.frame(read).unwrap().frames.is_empty());
        drop(peer);
        let mut peer = Notes::open(other.path()).unwrap();
        for push in &uploads {
            peer.fetched(&push.unit, 1, &push.bytes).unwrap();
        }
        assert_eq!(peer.body(leaf), original);
        assert!(!peer.frame(read).unwrap().frames.is_empty());
        let mut longer = original;
        longer
            .ink
            .get_mut(crate::ink::PAGE)
            .unwrap()
            .strokes
            .extend(handwriting(1800, 1));
        assert!(notes.put(leaf, longer.clone()).unwrap());
        let mut bytes = 0;
        while let Some(push) = notes.push().unwrap() {
            bytes += push.bytes.len();
            assert!(!uploads.iter().any(|p| p.unit == push.unit));
            peer.fetched(&push.unit, push.expected + 1, &push.bytes)
                .unwrap();
            notes.pushed(push.expected + 1).unwrap();
        }
        assert!(bytes < 128 * 1024);
        assert_eq!(peer.body(leaf), longer);
    }

    #[test]
    fn simultaneous_edits_to_archived_ink_keep_erasures_rows_and_both_new_strokes() {
        let (one, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let mut a = Notes::open(one.path()).unwrap();
        let mut b = Notes::open(other.path()).unwrap();
        let mut kept = BTreeMap::new();
        let leaf = "day:2026-12-15";
        let mut start = Body {
            text: "Plan\nRoof".into(),
            ..Body::default()
        };
        start.ink.insert(
            crate::ink::PAGE.to_owned(),
            crate::Ink {
                strokes: handwriting(1, 1200),
                height: 1000,
                paper: Some(crate::Paper::Ruled),
                ..crate::Ink::default()
            },
        );
        assert!(a.put(leaf, start.clone()).unwrap());
        trade(&mut a, &mut b, &mut kept);
        let mut left = start.clone();
        let marks = &mut left.ink.get_mut(crate::ink::PAGE).unwrap().strokes;
        marks.remove(10);
        marks.extend(handwriting(4000, 1));
        left.replace_text("Before\nPlan\nRoof".into());
        let mut right = start;
        let marks = &mut right.ink.get_mut(crate::ink::PAGE).unwrap().strokes;
        marks.remove(501);
        marks.extend(handwriting(5000, 1));
        assert!(a.put(leaf, left).unwrap());
        assert!(b.put(leaf, right).unwrap());
        trade(&mut a, &mut b, &mut kept);
        trade(&mut b, &mut a, &mut kept);
        let expected = a.body(leaf);
        assert_eq!(b.body(leaf), expected);
        let strokes = &expected.ink[crate::ink::PAGE].strokes;
        assert_eq!(strokes.len(), 1200);
        assert!(
            strokes
                .iter()
                .all(|s| s.row == Some(2) && !matches!(s.id.0, 11 | 502))
        );
        assert!(strokes.iter().any(|s| s.id.0 == 4000));
        assert!(strokes.iter().any(|s| s.id.0 == 5000));
        drop(a);
        assert_eq!(Notes::open(one.path()).unwrap().body(leaf), expected);
    }

    #[test]
    fn a_long_stroke_spans_blocks_but_opens_as_one_mark_in_bounded_view_frames() {
        let folder = tempfile::tempdir().unwrap();
        let leaf = "day:2026-12-15";
        let mut notes = Notes::open(folder.path()).unwrap();
        let mut stroke = handwriting(1, 1).pop().unwrap();
        stroke.points = [i32::MIN, i32::MAX, 255].repeat(250_000).into();
        stroke.tool = Some(crate::Tool::Marker);
        stroke.color = Some(crate::Color::Purple);
        let body = Body {
            text: "🖊".repeat(530_000),
            ink: BTreeMap::from([(
                crate::ink::PAGE.to_owned(),
                crate::Ink {
                    strokes: vec![stroke],
                    height: 1000,
                    ..crate::Ink::default()
                },
            )]),
            ..Body::default()
        };
        assert!(notes.put(leaf, body.clone()).unwrap());
        drop(notes);
        let mut notes = Notes::open(folder.path()).unwrap();
        let book = open(&mut notes, "view", "2026-12-15");
        assert!(matches!(&book[0], ToView::Book { week: None, leaves, .. } if leaves.is_empty()));
        let week = notes
            .frame(r#"{"type":"week","view":"view","monday":"2026-12-14"}"#)
            .unwrap();
        assert!(
            matches!(&said(&week.frames)[0], ToView::Week { deferred, leaves, .. }
            if deferred == &[leaf] && leaves.is_empty())
        );
        let reply = notes
            .frame(r#"{"type":"getLeaf","view":"view","leaf":"day:2026-12-15"}"#)
            .unwrap();
        let joined = view_reply(&reply.frames);
        assert!(joined.len() > 8 * 1024 * 1024);
        assert!(
            matches!(serde_json::from_str(&joined).unwrap(), ToView::Leaf { body: restored, .. } if restored == body)
        );
    }

    fn view_reply(frames: &[String]) -> String {
        let mut joined = String::new();
        let mut first = None;
        for (i, frame) in frames.iter().enumerate() {
            assert!(serde_json::to_vec(frame).unwrap().len() < 8 * 1024 * 1024);
            let ToView::Part {
                id,
                index,
                total,
                part,
            } = serde_json::from_str(frame).unwrap()
            else {
                panic!("unbounded view reply");
            };
            assert_eq!(*first.get_or_insert(id), id);
            assert_eq!(index, i);
            assert_eq!(total, frames.len());
            assert!(part.len() <= MOST_VIEW_PART_BYTES);
            joined.push_str(&part);
        }
        joined
    }

    #[test]
    fn erasing_a_page_keeps_its_blocks_until_the_last_unanswered_manifest_is_settled() {
        let folder = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(folder.path()).unwrap();
        let leaf = "page:paper";
        let mut original = Body::default();
        original.ink.insert(
            crate::ink::PAGE.to_owned(),
            crate::Ink {
                height: 1000,
                strokes: handwriting(1, 300),
                ..crate::Ink::default()
            },
        );
        assert!(notes.put(leaf, original.clone()).unwrap());
        let first = notes.push().unwrap().unwrap();
        assert!(first.unit.starts_with("ink:"));
        notes.pushed(1).unwrap();
        let manifest = notes.push().unwrap().unwrap();
        assert_eq!(manifest.unit, leaf);
        notes.dropped(true).unwrap();
        assert!(notes.put(leaf, Body::default()).unwrap());
        drop(notes);
        let mut notes = Notes::open(folder.path()).unwrap();
        notes.fetched(leaf, 1, &manifest.bytes).unwrap();
        assert!(notes.body(leaf).is_blank());
        assert!(!notes.units[&first.unit].local.is_blank());
        let empty = notes.push().unwrap().unwrap();
        assert_eq!(empty.unit, leaf);
        notes.pushed(2).unwrap();
        let removal = notes.push().unwrap().unwrap();
        assert_eq!(removal.unit, first.unit);
        assert!(Unit::decode(&removal.bytes).unwrap().is_blank());
        notes.pushed(2).unwrap();
        assert!(notes.put(leaf, original.clone()).unwrap());
        drop(notes);
        let mut notes = Notes::open(folder.path()).unwrap();
        assert_eq!(notes.body(leaf), original);
        let restored = notes.push().unwrap().unwrap();
        assert_ne!(restored.unit, first.unit);
        assert!(restored.unit.starts_with("ink:"));
    }

    #[test]
    fn adding_days_one_by_one_does_not_keep_a_full_tail_for_each_day_in_the_week() {
        let folder = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(folder.path()).unwrap();
        for day in 14..=20 {
            let mut body = Body::default();
            body.ink.insert(
                crate::ink::PAGE.to_owned(),
                crate::Ink {
                    height: 1000,
                    strokes: handwriting(day * 1000, 190),
                    ..crate::Ink::default()
                },
            );
            assert!(notes.put(&format!("day:2026-12-{day}"), body).unwrap());
        }
        let week = &notes.units["week:2026-12-14"].local;
        assert!(serde_json::to_vec(week).unwrap().len() < 192 * 1024);
        drop(notes);
        let notes = Notes::open(folder.path()).unwrap();
        for day in 14..=20 {
            assert_eq!(
                notes.body(&format!("day:2026-12-{day}")).ink[crate::ink::PAGE].strokes,
                handwriting(day * 1000, 190)
            );
        }
    }

    #[test]
    fn an_unopened_drawing_has_a_searchable_summary_but_no_editable_partial_body() {
        let folder = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(folder.path()).unwrap();
        open(&mut notes, "v", "2026-12-15");
        list(&mut notes, "v", 1, &["paper"]);
        let mut body = Body {
            text: "# Roof\n[ ] Check scale".into(),
            ..Body::default()
        };
        body.ink.insert(
            crate::ink::PAGE.to_owned(),
            crate::Ink {
                height: 1000,
                strokes: handwriting(1, 300),
                ..crate::Ink::default()
            },
        );
        assert!(notes.put("page:paper", body.clone()).unwrap());
        drop(notes);
        let mut notes = Notes::open(folder.path()).unwrap();
        let answer = notes
            .frame(r#"{"type":"open","view":"v","today":"2026-12-15"}"#)
            .unwrap();
        let book: serde_json::Value = serde_json::from_str(&answer.frames[0]).unwrap();
        assert!(book["leaves"].as_array().unwrap().is_empty());
        let summary = &book["previews"]["page:paper"];
        assert_eq!(summary["hasInk"], true);
        assert_eq!(summary["title"], "Roof");
        assert_eq!(summary["openTasks"], 1);
        let read = notes
            .frame(r#"{"type":"getLeaf","view":"v","leaf":"page:paper"}"#)
            .unwrap();
        assert!(
            matches!(&said(&read.frames)[0], ToView::Leaf { body: loaded, .. } if loaded == &body)
        );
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
    fn moving_nested_tasks_keeps_archived_handwriting_on_its_line_in_both_days() {
        let folder = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(folder.path()).unwrap();
        let yesterday = "day:2026-11-27";
        let today = "day:2026-11-28";
        for (leaf, first, text) in [
            (yesterday, 1, "[ ] Release\n  [ ] Test\nMinutes"),
            (today, 301, "Today\n[ ] Release\nMinutes"),
        ] {
            let mut strokes = handwriting(first, 300);
            for stroke in &mut strokes {
                stroke.row = Some(2);
            }
            let mut body = Body {
                text: text.into(),
                ..Body::default()
            };
            body.ink.insert(
                crate::ink::PAGE.to_owned(),
                crate::Ink {
                    height: 1000,
                    strokes,
                    ..crate::Ink::default()
                },
            );
            assert!(notes.put(leaf, body).unwrap());
        }
        open(&mut notes, "v", "2026-11-28");
        drop(notes);
        let notes = Notes::open(folder.path()).unwrap();
        for (leaf, first, row) in [(yesterday, 1, 0), (today, 301, 3)] {
            let body = notes.body(leaf);
            assert_eq!(body.lines()[row], "Minutes");
            let mut expected = handwriting(first, 300);
            for stroke in &mut expected {
                stroke.row = Some(row as u32);
            }
            assert_eq!(body.ink[crate::ink::PAGE].strokes, expected);
        }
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
        open(&mut notes, "b", "2026-11-28");
        edit(&mut notes, "b", "page:ideas", 2, "One\nfrom b");
        edit(&mut notes, "a", "page:ideas", 2, "One coupon");
        let went_on = ToNotes::Edit {
            view: "a".to_owned(),
            leaf: "page:ideas".to_owned(),
            seq: 3,
            epoch: notes.epoch.clone(),
            base: EditBase::After { after: 2 },
            restore: None,
            change: Changes {
                text: Some(crate::Splice {
                    at: 10,
                    remove: 0,
                    insert: " each".to_owned(),
                }),
                ..Changes::default()
            },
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
    fn a_retried_delete_cannot_cut_the_next_character_even_after_the_notebook_reopens() {
        let folder = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(folder.path()).unwrap();
        open(&mut notes, "v", "2026-11-28");
        let leaf = "page:ideas";
        let before = format!("A🖊Z{}", "p".repeat(300 * 1024));
        notes
            .put(
                leaf,
                Body {
                    text: before.clone(),
                    ..Body::default()
                },
            )
            .unwrap();
        let request = |seq, at, remove| {
            serde_json::json!({
            "type":"edit","view":"v","leaf":leaf,"epoch":notes.epoch,"base":notes.rev(leaf),"seq":seq,
            "change":{"text":{"at":at,"remove":remove,"insert":""}}
        }).to_string()
        };
        let (invalid, delete) = (request(1, 2, 1), request(1, 1, 2));
        assert!(matches!(
            said(&notes.frame(&invalid).unwrap().frames)[0],
            ToView::Full { .. }
        ));
        assert_eq!(text(&notes, leaf), before);
        assert!(notes.frame(&delete).unwrap().changed);
        open(&mut notes, "other", "2026-11-28");
        let rev = notes.rev(leaf);
        let restored = before.replace("🖊", "new");
        let other = serde_json::json!({"type":"edit","view":"other","leaf":leaf,"seq":1,"base":rev,"epoch":notes.epoch,
            "change":{"text":{"at":1,"remove":0,"insert":"new"}}});
        assert!(notes.frame(&other.to_string()).unwrap().changed);
        assert!(!notes.frame(&delete).unwrap().changed);
        assert_eq!(text(&notes, leaf), restored);
        drop(notes);
        let mut notes = Notes::open(folder.path()).unwrap();
        open(&mut notes, "v", "2026-11-28");
        let answer = notes.frame(&delete).unwrap();
        assert!(!answer.changed);
        assert!(
            matches!(&said(&answer.frames)[0], ToView::Rebase { seen: 1, body, .. } if body.text == restored)
        );
        assert_eq!(text(&notes, leaf), restored);
    }

    #[test]
    fn a_closing_view_can_finish_its_rebase_after_the_notebook_restarts() {
        let folder = tempfile::tempdir().unwrap();
        let leaf = "day:2026-11-28";
        let mut notes = Notes::open(folder.path()).unwrap();
        open(&mut notes, "sheet", "2026-11-28");
        let mut last = serde_json::json!({
            "type": "edit", "view": "sheet", "leaf": leaf, "epoch": notes.epoch,
            "seq": 1, "base": 1, "change": { "text": { "at": 0, "remove": 0, "insert": "local" } }
        });
        drop(notes);

        let mut notes = Notes::open(folder.path()).unwrap();
        notes
            .frame(r#"{"type":"add","day":"2026-11-28","text":"remote"}"#)
            .unwrap();
        let pending = notes.frame(&last.to_string()).unwrap();
        notes.frame(r#"{"type":"close","view":"sheet"}"#).unwrap();
        let ToView::Rebase {
            epoch, rev, body, ..
        } = &said(&pending.frames)[0]
        else {
            panic!("expected a rebase");
        };
        last["epoch"] = serde_json::json!(epoch);
        last["base"] = serde_json::json!(rev);
        last["restore"] = serde_json::json!({
            "text": { "at": 0, "remove": body.text.encode_utf16().count(), "insert": "" }
        });
        let retry = last.to_string();
        let answer = notes.frame(&retry).unwrap();
        assert!(matches!(
            &said(&answer.frames)[0],
            ToView::Saved { seq: 1, .. }
        ));
        assert!(!notes.frame(&retry).unwrap().changed);
        drop(notes);

        let reopened = Notes::open(folder.path()).unwrap();
        let kept = text(&reopened, leaf);
        assert_eq!(kept.matches("local").count(), 1);
        assert_eq!(kept.matches("remote").count(), 1);
    }

    #[test]
    fn recovering_an_evicted_base_keeps_the_other_views_text_and_the_order_of_ink() {
        let folder = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(folder.path()).unwrap();
        let leaf = "page:ideas";
        open(&mut notes, "v", "2026-11-28");
        let body: Body = serde_json::from_value(serde_json::json!({
            "text":"remote\nfirst\n![](ink:s)", "ink":{"s":{"height":240,"strokes":[
                {"id":1,"width":1,"points":[0,0,0]}, {"id":2,"width":1,"points":[1,1,1]}
            ]}}
        }))
        .unwrap();
        notes.put(leaf, body).unwrap();
        let recovery = serde_json::json!({
            "type":"edit", "view":"v", "leaf":leaf, "epoch":notes.epoch, "seq":2, "base":notes.rev(leaf),
            "restore":{"text":{"at":0,"remove":7,"insert":""}},
            "change":{"text":{"at":5,"remove":0,"insert":"!"},"ink":{"s":{"height":240, "remove":[1],
            "insert":[[0,{"id":9007199254740991_u64,"width":3,"points":[4,4,0]}]]}}}
        });
        assert!(notes.frame(&recovery.to_string()).unwrap().changed);
        let merged = notes.body(leaf);
        assert_eq!(merged.text, "remote\nfirst!\n![](ink:s)");
        assert_eq!(
            merged.ink["s"]
                .strokes
                .iter()
                .map(|s| s.id.0)
                .collect::<Vec<_>>(),
            [9007199254740991, 2]
        );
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

    fn edit_parts(edit: &serde_json::Value, chunk_size: usize) -> Vec<String> {
        let json = edit.to_string();
        let chunks: Vec<&str> = json
            .as_bytes()
            .chunks(chunk_size)
            .map(|bytes| std::str::from_utf8(bytes).unwrap())
            .collect();
        let total = chunks.len();
        chunks
            .into_iter()
            .enumerate()
            .map(|(index, part)| {
                serde_json::json!({
                    "type": "editPart",
                    "view": edit["view"],
                    "leaf": edit["leaf"],
                    "seq": edit["seq"],
                    "epoch": edit["epoch"],
                    "index": index,
                    "total": total,
                    "part": part
                })
                .to_string()
            })
            .collect()
    }

    #[test]
    fn canonical_block_deletion_and_first_undo_without_put_file_restores_synced_bytes() {
        let folder = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(folder.path()).unwrap();
        open(&mut notes, "v", "2026-11-28");
        let leaf = "page:ideas";
        let put_file = serde_json::json!({
            "type": "putFile",
            "view": "v",
            "id": "paper",
            "name": "practice.svg",
            "mime": "image/svg+xml",
            "size": 6,
            "data": "PHN2Zy8+"
        });
        assert!(matches!(
            said(&notes.frame(&put_file.to_string()).unwrap().frames)[0],
            ToView::FileSaved { ok: true, .. }
        ));
        notes.push().unwrap().unwrap();
        notes.pushed(1).unwrap();

        let original = "Before\n![](file:paper)\nAfter";
        let file = serde_json::json!({"name": "practice.svg", "mime": "image/svg+xml", "size": 6});
        let marks = serde_json::json!({
            "height": 600, "insert": [[0, {"id": 7, "width": 3, "subunits": 64, "points": [12801, 25604, 128]}]]
        });
        let add = serde_json::json!({
            "type": "edit", "view": "v", "leaf": leaf, "seq": 1, "epoch": notes.epoch, "base": 1,
            "change": {
                "text": {"at": 0, "remove": 0, "insert": original},
                "files": {"paper": file},
                "ink": {"file:paper": marks}
            }
        });
        assert!(matches!(
            said(&notes.frame(&add.to_string()).unwrap().frames)[0],
            ToView::Saved { body: None, .. }
        ));
        let rev = notes.rev(leaf);
        let del = serde_json::json!({
            "type": "edit", "view": "v", "leaf": leaf, "seq": 2, "epoch": notes.epoch, "base": rev,
            "change": {
                "text": {"at": 7, "remove": 16, "insert": ""},
                "files": {"paper": null},
                "ink": {"file:paper": null}
            }
        });
        assert!(matches!(
            said(&notes.frame(&del.to_string()).unwrap().frames)[0],
            ToView::Saved { body: None, .. }
        ));
        let rev = notes.rev(leaf);
        let undo = serde_json::json!({
            "type": "edit", "view": "v", "leaf": leaf, "seq": 3, "epoch": notes.epoch, "base": rev,
            "change": {
                "text": {"at": 7, "remove": 0, "insert": "![](file:paper)\n"},
                "files": {"paper": file},
                "ink": {"file:paper": marks}
            }
        });
        let undo_out = said(&notes.frame(&undo.to_string()).unwrap().frames);
        assert!(
            undo_out
                .iter()
                .any(|m| matches!(m, ToView::FileChanged { id } if id == "paper"))
        );
        assert!(
            undo_out
                .iter()
                .any(|m| matches!(m, ToView::Saved { body: None, .. }))
        );
        drop(notes);

        let mut reopened = Notes::open(folder.path()).unwrap();
        open(&mut reopened, "v2", "2026-11-28");
        assert_eq!(text(&reopened, leaf), original);
        let body = reopened.body(leaf);
        assert_eq!(
            serde_json::to_value(&body.ink["file:paper"].strokes[0]).unwrap(),
            marks["insert"][0][1]
        );
        let get_file = serde_json::json!({"type": "getFile", "view": "v2", "id": "paper"});
        assert!(matches!(
            &said(&reopened.frame(&get_file.to_string()).unwrap().frames)[0],
            ToView::File { data, .. } if data == "PHN2Zy8+"
        ));
    }

    #[test]
    fn interrupted_edits_can_restart_at_another_chunk_size_and_commit_only_once() {
        let leaf = "page:ideas";
        let day = "2026-11-28";
        for width in [32, 64, 96] {
            let folder = tempfile::tempdir().unwrap();
            let mut notes = Notes::open(folder.path()).unwrap();
            open(&mut notes, "v", day);
            let change = serde_json::json!({
                "type": "edit", "view": "v", "leaf": leaf, "seq": 1,
                "epoch": notes.epoch, "base": notes.rev(leaf),
                "change": {"text": {"at": 0, "remove": 0, "insert": "first line\nsecond line"}}
            });
            let parts = edit_parts(&change, width);
            for cut in 1..parts.len() {
                for part in &parts[..cut] {
                    assert!(!notes.frame(part).unwrap().changed);
                }
                notes.frame(r#"{"type":"close","view":"v"}"#).unwrap();
                open(&mut notes, "v", day);
                assert_eq!(text(&notes, leaf), "");
            }
            for missing in 0..parts.len() - 1 {
                let mut answers = Vec::new();
                for (index, part) in parts.iter().enumerate() {
                    if index != missing {
                        let reply = notes.frame(part).unwrap();
                        assert!(!reply.changed);
                        answers.extend(said(&reply.frames));
                    }
                }
                assert!(matches!(&answers[..], [ToView::Rebase { seq: 1, .. }]));
                assert_eq!(text(&notes, leaf), "");
            }
            let mut commits = 0;
            for part in edit_parts(&change, width + 7).iter().chain(&parts) {
                if notes.frame(part).unwrap().changed {
                    commits += 1;
                }
            }
            assert_eq!(commits, 1);
            drop(notes);
            let saved = Notes::open(folder.path()).unwrap();
            assert_eq!(text(&saved, leaf), "first line\nsecond line");
        }
    }

    #[test]
    fn a_conflicting_duplicate_rejects_the_whole_edit_with_exactly_one_rebase() {
        let folder = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(folder.path()).unwrap();
        let leaf = "page:ideas";
        open(&mut notes, "v", "2026-11-28");
        let mut change = serde_json::json!({
            "type": "edit", "view": "v", "leaf": leaf, "seq": 1,
            "epoch": notes.epoch, "base": notes.rev(leaf),
            "change": {"text": {"at": 0, "remove": 0, "insert": "one edit"}}
        });
        let last = edit_parts(&change, 32).len() - 1;
        for index in 0..last {
            change["seq"] = serde_json::json!(index + 1);
            let parts = edit_parts(&change, 32);
            let mut conflict: serde_json::Value = serde_json::from_str(&parts[index]).unwrap();
            conflict["part"] = serde_json::json!("different");
            let conflict = conflict.to_string();
            let mut answers = Vec::new();
            for part in parts[..=index].iter().chain([&conflict]).chain(&parts) {
                let reply = notes.frame(part).unwrap();
                assert!(!reply.changed, "conflicting duplicate of part {index}");
                answers.extend(said(&reply.frames));
            }
            assert!(
                matches!(&answers[..], [ToView::Rebase { seq, .. }] if *seq as usize == index + 1)
            );
            assert_eq!(text(&notes, leaf), "");
        }
    }

    #[test]
    fn fragmented_over_quota_paste_rejects_atomically_without_overwriting_saved_note() {
        let folder = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(folder.path()).unwrap();
        open(&mut notes, "v", "2026-11-28");
        let leaf = "page:ideas";
        let original = "Keep this exact 42-byte saved note intact!";
        assert_eq!(original.len(), 42);
        edit(&mut notes, "v", leaf, 1, original);
        let rev = notes.rev(leaf);

        let mut seed = 0x9E37_79B9_u32;
        let random_tail: String = (0..80_000)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                char::from(b'a' + (seed % 26) as u8)
            })
            .collect();
        let huge_paste = format!("{}{random_tail}", "a".repeat(270 * 1024));
        let edit_json = serde_json::json!({
            "type": "edit",
            "view": "v",
            "leaf": leaf,
            "seq": 2,
            "epoch": notes.epoch,
            "base": rev,
            "change": {"text": {"at": 0, "remove": original.len(), "insert": huge_paste}}
        });
        let parts = edit_parts(&edit_json, 180 * 1024);
        assert!(parts.len() >= 2);
        for part in &parts[..parts.len() - 1] {
            assert!(part.len() <= crate::MOST_FRAME_BYTES);
            let ans = notes.frame(part).unwrap();
            assert!(!ans.changed && ans.frames.is_empty());
        }
        let last = notes.frame(parts.last().unwrap()).unwrap();
        assert!(!last.changed);
        assert!(matches!(
            &said(&last.frames)[0],
            ToView::Full { body, .. } if body.text == original
        ));
        assert_eq!(text(&notes, leaf), original);
        drop(notes);

        let reopened = Notes::open(folder.path()).unwrap();
        assert_eq!(text(&reopened, leaf), original);
    }

    #[test]
    fn fragmented_edit_handles_270k_rebase_retries_and_rejects_interrupted_or_mismatched_parts() {
        let folder = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(folder.path()).unwrap();
        open(&mut notes, "v", "2026-11-28");
        let leaf = "page:ideas";
        let initial = format!("Title\n{}", "a".repeat(270 * 1024));
        let remote = format!("RemoteTitle\n{}", "b".repeat(270 * 1024));
        notes
            .put(
                leaf,
                Body {
                    text: remote.clone(),
                    ..Body::default()
                },
            )
            .unwrap();
        let rev = notes.rev(leaf);

        let rebase = serde_json::json!({
            "type": "edit",
            "view": "v",
            "leaf": leaf,
            "seq": 1,
            "epoch": notes.epoch,
            "base": rev,
            "restore": {"text": {"at": 0, "remove": remote.len(), "insert": initial}},
            "change": {"text": {"at": 0, "remove": 0, "insert": "!"}}
        });
        let parts = edit_parts(&rebase, 180 * 1024);
        assert!(parts.len() >= 2);
        assert!(notes.frame(&parts[0]).unwrap().frames.is_empty());
        notes
            .frame(&serde_json::json!({"type": "close", "view": "v"}).to_string())
            .unwrap();
        assert!(notes.partials.is_empty());

        open(&mut notes, "v", "2026-11-28");
        let nested = serde_json::json!({
            "type": "editPart", "view": "v", "leaf": leaf, "seq": 1, "epoch": notes.epoch,
            "index": 0, "total": 2, "part": "{\"type\":\"close\","
        });
        let nested2 = serde_json::json!({
            "type": "editPart", "view": "v", "leaf": leaf, "seq": 1, "epoch": notes.epoch,
            "index": 1, "total": 2, "part": "\"view\":\"v\"}"
        });
        assert!(!notes.frame(&nested.to_string()).unwrap().changed);
        assert!(!notes.frame(&nested2.to_string()).unwrap().changed);
        assert_eq!(text(&notes, leaf), remote);

        assert!(notes.frame(&parts[0]).unwrap().frames.is_empty());
        assert!(notes.frame(&parts[0]).unwrap().frames.is_empty());
        let mut final_frames = Vec::new();
        for part in &parts[1..] {
            final_frames.extend(notes.frame(part).unwrap().frames);
        }
        assert!(matches!(
            &said(&final_frames)[0],
            ToView::Saved { body: Some(body), .. }
                if body.text == format!("RemoteTitle\n!Title\n{}", "b".repeat(270 * 1024))
        ));
        let dup = notes.frame(parts.last().unwrap()).unwrap();
        assert!(!dup.changed);
        assert!(matches!(&said(&dup.frames)[0], ToView::Saved { .. }));
    }

    #[test]
    fn reintroducing_missing_blob_file_is_refused_truthfully_while_path_only_attachment_is_allowed()
    {
        let folder = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(folder.path()).unwrap();
        open(&mut notes, "v", "2026-11-28");
        let leaf = "page:ideas";
        let put_file = serde_json::json!({
            "type": "putFile", "view": "v", "id": "paper",
            "name": "practice.txt", "mime": "text/plain", "size": 11, "data": "QXR0YWNobWUh"
        });
        notes.frame(&put_file.to_string()).unwrap();
        let add = serde_json::json!({
            "type": "edit", "view": "v", "leaf": leaf, "seq": 1, "epoch": notes.epoch, "base": 1,
            "change": {
                "text": {"at": 0, "remove": 0, "insert": "![](file:paper)"},
                "files": {"paper": {"name": "practice.txt", "mime": "text/plain", "size": 11}}
            }
        });
        notes.frame(&add.to_string()).unwrap();
        let rev = notes.rev(leaf);
        let del = serde_json::json!({
            "type": "edit", "view": "v", "leaf": leaf, "seq": 2, "epoch": notes.epoch, "base": rev,
            "change": {"text": {"at": 0, "remove": 15, "insert": ""}, "files": {"paper": null}}
        });
        notes.frame(&del.to_string()).unwrap();
        drop(notes);

        let mut restarted = Notes::open(folder.path()).unwrap();
        open(&mut restarted, "v", "2026-11-28");
        let rev = restarted.rev(leaf);
        let ghost = serde_json::json!({
            "type": "edit", "view": "v", "leaf": leaf, "seq": 3, "epoch": restarted.epoch, "base": rev,
            "change": {
                "text": {"at": 0, "remove": 0, "insert": "![](file:paper)"},
                "files": {"paper": {"name": "practice.txt", "mime": "text/plain", "size": 11}}
            }
        });
        let ans = restarted.frame(&ghost.to_string()).unwrap();
        assert!(!ans.changed);
        assert!(matches!(
            &said(&ans.frames)[0],
            ToView::MissingFiles { body, .. } if body.text.is_empty() && body.files.is_empty()
        ));
        assert_eq!(text(&restarted, leaf), "");

        let path_only = serde_json::json!({
            "type": "edit", "view": "v", "leaf": leaf, "seq": 4, "epoch": restarted.epoch, "base": rev,
            "change": {
                "text": {"at": 0, "remove": 0, "insert": "![](file:local1)"},
                "files": {"local1": {"name": "big.bin", "mime": "application/octet-stream", "size": 99999, "localPath": "/Users/test/big.bin"}}
            }
        });
        let ans = restarted.frame(&path_only.to_string()).unwrap();
        assert!(ans.changed);
        assert!(matches!(
            &said(&ans.frames)[0],
            ToView::Saved { body: None, .. }
        ));
    }

    #[test]
    fn fragmented_2250k_rebase_merges_and_persists_atomically() {
        let folder = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(folder.path()).unwrap();
        open(&mut notes, "v", "2026-11-28");
        let leaf = "page:ideas";
        let initial = format!("Title\n{}", "a".repeat(2_359_296));
        let remote = format!("RemoteTitle\n{}", "b".repeat(2_359_296));
        notes
            .put(
                leaf,
                Body {
                    text: remote.clone(),
                    ..Body::default()
                },
            )
            .unwrap();
        let rev = notes.rev(leaf);
        let rebase = serde_json::json!({
            "type": "edit",
            "view": "v",
            "leaf": leaf,
            "seq": 1,
            "epoch": notes.epoch,
            "base": rev,
            "restore": {"text": {"at": 0, "remove": remote.len(), "insert": initial}},
            "change": {"text": {"at": 0, "remove": 0, "insert": "!"}}
        });
        let parts = edit_parts(&rebase, 200 * 1024);
        assert!(parts.len() >= 10);
        let mut out = Vec::new();
        for part in &parts {
            assert!(part.len() <= crate::MOST_FRAME_BYTES);
            out.extend(notes.frame(part).unwrap().frames);
        }
        assert!(matches!(
            serde_json::from_str(&view_reply(&out)).unwrap(),
            ToView::Saved { body: Some(body), .. }
                if body.text == format!("RemoteTitle\n!Title\n{}", "b".repeat(2_359_296))
        ));
    }

    #[test]
    fn failed_put_file_write_preserves_reclaimed_blob_for_undo_after_disk_recovers() {
        let folder = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(folder.path()).unwrap();
        open(&mut notes, "v", "2026-11-28");
        let leaf = "page:ideas";
        let put_file = serde_json::json!({
            "type": "putFile", "view": "v", "id": "paper",
            "name": "practice.txt", "mime": "text/plain", "size": 11, "data": "QXR0YWNobWUh"
        });
        assert!(notes.frame(&put_file.to_string()).is_ok());
        notes.push().unwrap().unwrap();
        notes.pushed(1).unwrap();
        let add = serde_json::json!({
            "type": "edit", "view": "v", "leaf": leaf, "seq": 1, "epoch": notes.epoch, "base": 1,
            "change": {
                "text": {"at": 0, "remove": 0, "insert": "![](file:paper)"},
                "files": {"paper": {"name": "practice.txt", "mime": "text/plain", "size": 11}}
            }
        });
        notes.frame(&add.to_string()).unwrap();
        let rev = notes.rev(leaf);
        let del = serde_json::json!({
            "type": "edit", "view": "v", "leaf": leaf, "seq": 2, "epoch": notes.epoch, "base": rev,
            "change": {"text": {"at": 0, "remove": 15, "insert": ""}, "files": {"paper": null}}
        });
        notes.frame(&del.to_string()).unwrap();

        let blocker = folder.path().join("file-paper.new");
        std::fs::create_dir(&blocker).unwrap();
        assert!(notes.frame(&put_file.to_string()).is_err());
        std::fs::remove_dir(&blocker).unwrap();

        let rev = notes.rev(leaf);
        let undo = serde_json::json!({
            "type": "edit", "view": "v", "leaf": leaf, "seq": 3, "epoch": notes.epoch, "base": rev,
            "change": {
                "text": {"at": 0, "remove": 0, "insert": "![](file:paper)"},
                "files": {"paper": {"name": "practice.txt", "mime": "text/plain", "size": 11}}
            }
        });
        let ans = notes.frame(&undo.to_string()).unwrap();
        assert!(ans.changed);
        assert!(
            said(&ans.frames)
                .iter()
                .any(|m| matches!(m, ToView::Saved { body: None, .. }))
        );
        drop(notes);

        let mut reopened = Notes::open(folder.path()).unwrap();
        open(&mut reopened, "v2", "2026-11-28");
        let get_file = serde_json::json!({"type": "getFile", "view": "v2", "id": "paper"});
        assert!(matches!(
            &said(&reopened.frame(&get_file.to_string()).unwrap().frames)[0],
            ToView::File { data, .. } if data == "QXR0YWNobWUh"
        ));
    }

    #[test]
    fn edits_during_an_unanswered_push_reach_the_next_device_after_any_outcome() {
        let leaf = "page:ideas";
        let outcomes: [fn(&mut Notes) -> io::Result<()>; 4] = [
            |notes| notes.dropped(false),
            |notes| notes.dropped(true),
            Notes::too_large,
            |notes| notes.pushed(1),
        ];
        for finish in outcomes {
            for latest in ["one two", "one\n二", "short 🚀"] {
                let folder = tempfile::tempdir().unwrap();
                let mut notes = Notes::open(folder.path()).unwrap();
                open(&mut notes, "v", "2026-11-28");
                edit(&mut notes, "v", leaf, 1, "one");
                let earlier = notes.push().unwrap().unwrap();
                edit(&mut notes, "v", leaf, 2, latest);
                finish(&mut notes).unwrap();
                let next = notes.push().unwrap().unwrap();
                assert_ne!(next.bytes, earlier.bytes);
                let other = tempfile::tempdir().unwrap();
                let mut peer = Notes::open(other.path()).unwrap();
                peer.fetched(leaf, 1, &next.bytes).unwrap();
                assert_eq!(text(&peer, leaf), latest);
                notes.dropped(false).unwrap();
                assert!(notes.push().unwrap().is_none());
            }
        }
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
        assert!(matches!(
            edit(&mut notes, "a", "page:ideas", 9, "kept\nfrom long ago")[0],
            ToView::Rebase { seen: 1, .. }
        ));
        assert!(matches!(
            edit(
                &mut notes,
                "early",
                "page:ideas",
                3,
                "kept\nfrom a view that never opened",
            )[0],
            ToView::Rebase { seen: 0, .. }
        ));
        assert_eq!(text(&notes, "page:ideas"), "kept\nalso kept");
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
                .any(|d| d.day == "2026-10-12" && d.summary.title.contains("Architecture review"))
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
    fn rollover_keeps_equal_subtasks_under_their_own_parents_after_reopening() {
        let folder = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(folder.path()).unwrap();
        open(&mut notes, "v", "2026-11-27");
        let yesterday = "day:2026-11-27";
        let today = "day:2026-11-28";
        let tasks = "[ ] Ship Mac\n  [ ] Run tests\n[ ] Ship Android\n  [ ] Run tests";
        edit(&mut notes, "v", yesterday, 1, tasks);
        open(&mut notes, "v", "2026-11-28");
        assert_eq!(text(&notes, yesterday), "");
        drop(notes);
        let mut notes = Notes::open(folder.path()).unwrap();
        open(&mut notes, "v", "2026-11-28");
        assert_eq!(text(&notes, today), format!("\n{tasks}"));
    }

    #[test]
    fn rollover_merges_missing_children_into_the_matching_task_and_respects_done_copies() {
        let folder = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(folder.path()).unwrap();
        open(&mut notes, "v", "2026-11-27");
        edit(
            &mut notes,
            "v",
            "day:2026-11-27",
            1,
            "[ ] A\n  [ ] Build\n    [ ] Test\n[ ] B\n  [ ] Build\n    [ ] Test",
        );
        edit(
            &mut notes,
            "v",
            "day:2026-11-28",
            1,
            "Release\n[ ] A\n  [ ] Build\n[ ] B\n  [ ] Build\n    [x] Test",
        );
        open(&mut notes, "v", "2026-11-28");
        assert_eq!(
            text(&notes, "day:2026-11-28"),
            "Release\n[ ] A\n  [ ] Build\n    [ ] Test\n[ ] B\n  [ ] Build\n    [x] Test"
        );
    }

    #[test]
    fn rollover_and_calendar_ignore_fenced_tasks() {
        let folder = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(folder.path()).unwrap();
        open(&mut notes, "v", "2026-11-27");
        let yesterday = "day:2026-11-27";
        let today = "day:2026-11-28";
        let example = "```md\n```text\n[ ] Example\n  ```";
        let draft = "```md\n[ ] Rotate keys\n```\n```unfinished\n[ ] Publish";
        edit(
            &mut notes,
            "v",
            yesterday,
            1,
            &format!("{example}\n[ ] Rotate keys"),
        );
        edit(&mut notes, "v", today, 1, &format!("Notes\n{draft}"));
        let opened = open(&mut notes, "v", "2026-11-28");
        let ToView::Book { days, .. } = &opened[0] else {
            panic!()
        };
        assert_eq!(text(&notes, yesterday), example);
        assert_eq!(
            text(&notes, today),
            format!("Notes\n[ ] Rotate keys\n{draft}")
        );
        assert_eq!(
            days.iter()
                .find(|d| d.day == "2026-11-28")
                .unwrap()
                .summary
                .open_tasks,
            2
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

    #[test]
    fn take_in_preserves_intact_local_pages_and_weeks_that_have_waiting_sync_updates() {
        let root = tempfile::tempdir().unwrap();
        let (target_dir, source_dir) = (root.path().join("local"), root.path().join("deleted"));
        let page_leaf = "page:plan";
        let day_leaf = "day:2026-11-28";
        let week_unit = "week:2026-11-23";
        let local_strokes = handwriting(1, 320);

        {
            let mut source = Notes::open(&source_dir).unwrap();
            open(&mut source, "s", "2026-11-28");
            list(&mut source, "s", 1, &["plan"]);
            let mut page_body = Body {
                text: "Keep this local page".to_owned(),
                ..Body::default()
            };
            page_body.ink.insert(
                crate::ink::PAGE.to_owned(),
                crate::Ink {
                    height: 1000,
                    strokes: local_strokes.clone(),
                    ..crate::Ink::default()
                },
            );
            assert!(source.put(page_leaf, page_body).unwrap());
            edit(&mut source, "s", day_leaf, 1, "[ ] Keep this local week");

            // Deliver remote page and week updates that reference missing sealed ink blocks,
            // leaving both units with `waiting: Some(...)` while `local` stays intact.
            let missing_ref = crate::Ink {
                height: 1000,
                strokes: Vec::new(),
                parts: vec![chunks::Part::Run {
                    block: "ink:0123456789abcdef0123456789abcdef".to_owned(),
                    first: 0,
                    count: 1,
                    row: None,
                }],
                sketch: None,
                paper: None,
            };
            let remote_page = Unit::Page {
                body: Body {
                    text: "Remote page waiting on ink".to_owned(),
                    ink: BTreeMap::from([(crate::ink::PAGE.to_owned(), missing_ref.clone())]),
                    files: BTreeMap::new(),
                },
            };
            let remote_week = Unit::Week {
                days: BTreeMap::from([(
                    "2026-11-28".to_owned(),
                    Body {
                        text: "[ ] Remote week waiting on ink".to_owned(),
                        ink: BTreeMap::from([(crate::ink::PAGE.to_owned(), missing_ref)]),
                        files: BTreeMap::new(),
                    },
                )]),
            };
            source.fetched(page_leaf, 5, &remote_page.encode()).unwrap();
            source.fetched(week_unit, 5, &remote_week.encode()).unwrap();
            assert!(source.units[page_leaf].waiting.is_some());
            assert!(source.units[week_unit].waiting.is_some());
        }

        Notes::take_in(&target_dir, &source_dir).unwrap();
        assert!(!source_dir.exists());

        let target = Notes::open(&target_dir).unwrap();
        assert_eq!(text(&target, page_leaf), "Keep this local page");
        assert_eq!(
            target.body(page_leaf).ink[crate::ink::PAGE].strokes,
            local_strokes
        );
        assert_eq!(text(&target, day_leaf), "[ ] Keep this local week");
    }

    #[test]
    fn valid_160kib_sketch_saves_and_syncs_while_text_and_excessive_sketches_stay_bounded() {
        let folder = tempfile::tempdir().unwrap();
        let mut notes = Notes::open(folder.path()).unwrap();
        open(&mut notes, "v", "2026-11-28");

        let make_sketch = |seed_base: u64, count: usize| -> Vec<crate::SketchPath> {
            let mut state = seed_base;
            let mut next = || -> u32 {
                state = state
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                (state >> 33) as u32
            };
            let mut point = || {
                format!(
                    "{}.{} {}.{}",
                    next() % 1000,
                    next() % 10,
                    next() % 640,
                    next() % 10
                )
            };
            (0..count)
                .map(|_| {
                    let mut d = format!("M{}", point());
                    for _ in 0..8 {
                        use std::fmt::Write as _;
                        write!(d, "C{} {} {}", point(), point(), point()).unwrap();
                    }
                    crate::SketchPath {
                        d,
                        rgb: 0x282523,
                        tenths: 15,
                    }
                })
                .collect()
        };

        let sketch = make_sketch(0x1234_5678, 480);
        let raw_json_len = serde_json::to_vec(&sketch).unwrap().len();
        assert!(
            raw_json_len > 140 * 1024 && raw_json_len < 175 * 1024,
            "raw={raw_json_len}"
        );

        let leaf = "page:diagram";
        let existing_text = lines(0x517C_C1B7, 400);
        assert!(matches!(
            edit(&mut notes, "v", leaf, 1, &existing_text)[0],
            ToView::Saved { .. }
        ));
        let rev = notes.rev(leaf);
        let put_sketch = serde_json::json!({
            "type": "edit",
            "view": "v",
            "leaf": leaf,
            "seq": rev + 1,
            "epoch": notes.epoch,
            "base": rev,
            "change": {
                "text": { "at": existing_text.encode_utf16().count(), "remove": 0, "insert": "\n![](ink:s1)" },
                "ink": { "s1": { "height": 640, "sketch": sketch } }
            }
        });
        let reply = said(&notes.frame(&put_sketch.to_string()).unwrap().frames);
        assert!(
            matches!(reply.first(), Some(ToView::Saved { .. })),
            "{reply:?}"
        );
        let packed_size = notes.units[leaf].local.encode().len();
        assert!(packed_size > MOST_UNIT_BYTES, "packed={packed_size}");
        assert!(packed_size < 1024 * 1024, "packed={packed_size}");
        let synced = notes.units[leaf].local.for_sync().unwrap().unwrap();
        assert!(synced.len() < 1024 * 1024);

        let huge_text = lines(0xA5A5_5A5A, 1500);
        let rev = notes.rev(leaf);
        let grow_text = serde_json::json!({
            "type": "edit",
            "view": "v",
            "leaf": leaf,
            "seq": rev + 10,
            "epoch": notes.epoch,
            "base": rev,
            "change": { "text": { "at": 0, "remove": 0, "insert": format!("{huge_text}\n") } }
        });
        let text_reply = said(&notes.frame(&grow_text.to_string()).unwrap().frames);
        assert!(
            matches!(text_reply.first(), Some(ToView::Full { .. })),
            "{text_reply:?}"
        );

        let mut oversized_body = notes.body(leaf);
        for idx in 2..=8 {
            let id = format!("s{idx}");
            oversized_body.text.push_str(&format!("\n![](ink:{id})"));
            oversized_body.ink.insert(
                id,
                crate::Ink {
                    height: 640,
                    sketch: Some(make_sketch(idx as u64 * 99991, 340)),
                    ..crate::Ink::default()
                },
            );
        }
        assert!(!notes.put(leaf, oversized_body).unwrap());
    }
}
