use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};

use serde_json::{Value, json};

use crate::{
    contract::{
        self, Catchup, Changed, ClosedReason, Frame, Hash, Peer, RefusedReason, Rev, Seq, ToClient,
        ToDocument, Viewer,
    },
    format::{Assets, FileIds, Format, Ordered, Refused, Unreadable},
};

const MOST_SAVED_STATES: usize = 32;

pub type PipeId = u64;

pub fn journal_parts(record: &[u8]) -> (&[u8], Option<&[u8]>) {
    match record.iter().position(|byte| *byte == b'\n') {
        Some(end) => (&record[..end], Some(&record[end + 1..])),
        None => (record, None),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    Connected {
        pipe: PipeId,
        viewer: Viewer,
        recovery: bool,
    },
    Message {
        pipe: PipeId,
        frame: Vec<u8>,
    },
    Left {
        pipe: PipeId,
    },
    FileChanged {
        file: Vec<u8>,
        writer: String,
    },
    Saved {
        rev: Rev,
    },
    SaveWaits,
    Rebased {
        file: Vec<u8>,
        epoch: u64,
    },
    Closing {
        reason: ClosedReason,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    Send {
        to: Vec<PipeId>,
        frame: Arc<[u8]>,
        catchup: bool,
    },
    Drop {
        pipe: PipeId,
    },
    Append(Vec<u8>),
    Unsaved,
    FileTaken,
    Write {
        rev: Rev,
        file: Vec<u8>,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Restored {
    pub epoch: u64,
    pub first_rev: Rev,
    pub seqs: HashMap<String, Seq>,
    pub ids: FileIds,
    pub saved: Vec<Rev>,
}

struct Seat {
    viewer: Viewer,
    recovery: bool,
    client: Option<String>,
    place: Value,
}

struct External<M> {
    saved: Rev,
    model: M,
}

pub struct Document<F: Format> {
    model: F::Model,
    assets: Assets,
    original: Vec<u8>,
    original_ids: FileIds,
    external: Option<External<F::Model>>,
    epoch: u64,
    first_rev: Rev,
    sealed_rev: Rev,
    rev: Rev,
    log: Vec<Ordered<F::Change>>,
    seqs: HashMap<String, Seq>,
    seats: BTreeMap<PipeId, Seat>,
    saved_rev: Rev,
    saved_states: Vec<Rev>,
    waits: bool,
}

impl<F: Format> Document<F> {
    pub fn open(
        file: Vec<u8>,
        epoch: u64,
        taken: HashMap<String, Seq>,
    ) -> Result<Self, Unreadable> {
        F::opens(&file)?;
        let mut document = Self::start(file, epoch, 0, FileIds::default())?;
        document.seqs = taken;
        Ok(document)
    }

    fn start(
        file: Vec<u8>,
        epoch: u64,
        first_rev: Rev,
        original_ids: FileIds,
    ) -> Result<Self, Unreadable> {
        let mut assets = Assets::default();
        let mut model = F::read(&file, &mut assets)?;
        F::match_ids(&mut model, &original_ids);
        Ok(Self {
            model,
            assets,
            original: file,
            original_ids,
            external: None,
            epoch,
            first_rev,
            sealed_rev: 0,
            rev: first_rev,
            log: Vec::new(),
            seqs: HashMap::new(),
            seats: BTreeMap::new(),
            saved_rev: first_rev,
            saved_states: vec![first_rev],
            waits: false,
        })
    }

    pub fn restore(
        original: Vec<u8>,
        restored: Restored,
        records: &[Vec<u8>],
    ) -> Result<Self, Unreadable> {
        let mut document = Self::start(original, restored.epoch, restored.first_rev, restored.ids)?;
        document.seqs = restored.seqs;
        for record in records {
            let (record, outside) = journal_parts(record);
            if let Some(bytes) = outside {
                let (base, file) = bytes.split_first_chunk().ok_or_else(|| {
                    Unreadable("the journal has an incomplete outside write".to_owned())
                })?;
                let saved = Rev::from_be_bytes(*base);
                if !(document.first_rev..=document.rev).contains(&saved) {
                    return Err(Unreadable(
                        "the outside write has an invalid base".to_owned(),
                    ));
                }
                let model = F::read(file, &mut document.assets)?;
                document.external = Some(External { saved, model });
            }
            let changed: Changed = serde_json::from_slice(record)
                .map_err(|error| Unreadable(format!("the journal is broken: {error}")))?;
            document.replay(changed)?;
        }
        for saved in restored.saved {
            if !(document.saved_rev..=document.rev).contains(&saved) {
                return Err(Unreadable(
                    "the journal has an invalid saved revision".to_owned(),
                ));
            }
            document.remember_save(saved);
        }
        Ok(document)
    }

    fn replay(&mut self, changed: Changed) -> Result<(), Unreadable> {
        if self.rev.checked_add(1) != Some(changed.rev) {
            return Err(Unreadable(
                "the journal has a break in its revision history".to_owned(),
            ));
        }
        let change: F::Change = serde_json::from_value(changed.body)
            .map_err(|error| Unreadable(format!("the journal is broken: {error}")))?;
        let change = F::apply(&mut self.model, change, &[], &mut self.assets)
            .map_err(|error| Unreadable(format!("the journal is broken: {error}")))?;
        self.rev = changed.rev;
        if F::seals(&change) {
            self.sealed_rev = self.rev;
        }
        if changed.seq > 0 {
            self.seqs.insert(changed.client.clone(), changed.seq);
        }
        self.log.push(Ordered {
            rev: changed.rev,
            author: changed.author,
            client: changed.client,
            seq: changed.seq,
            change,
        });
        Ok(())
    }

    pub fn model(&self) -> &F::Model {
        &self.model
    }

    pub fn rev(&self) -> Rev {
        self.rev
    }

    pub fn needs_seal(&self) -> bool {
        self.sealed_rev > self.first_rev
    }

    pub fn saved_rev(&self) -> Rev {
        self.saved_rev
    }

    pub fn seqs(&self) -> &HashMap<String, Seq> {
        &self.seqs
    }

    pub fn file_ids(&self) -> FileIds {
        F::file_ids(&self.model)
    }

    pub fn is_empty(&self) -> bool {
        self.seats.is_empty()
    }

    pub fn step(&mut self, input: Input) -> Vec<Effect> {
        match input {
            Input::Connected {
                pipe,
                mut viewer,
                recovery,
            } => {
                viewer.can_edit &= !recovery;
                self.seats.insert(
                    pipe,
                    Seat {
                        viewer,
                        recovery,
                        client: None,
                        place: Value::Null,
                    },
                );
                Vec::new()
            }
            Input::Message { pipe, frame } => self.message(pipe, &frame),
            Input::Left { pipe } => self.left(pipe),
            Input::FileChanged { file, writer } => self.file_changed(&file, &writer),
            Input::Saved { rev } => self.saved(rev),
            Input::SaveWaits => self.save_waits(),
            Input::Rebased { file, epoch } => self.rebased(file, epoch),
            Input::Closing { reason } => {
                let frame = contract::encode_message(&ToClient::Closed { reason });
                vec![Effect::Send {
                    to: self.seats.keys().copied().collect(),
                    frame: frame.into(),
                    catchup: false,
                }]
            }
        }
    }

    fn message(&mut self, pipe: PipeId, frame: &[u8]) -> Vec<Effect> {
        let Ok(decoded) = contract::decode::<ToDocument>(frame) else {
            return vec![Effect::Drop { pipe }];
        };
        let message = match decoded {
            Frame::Asset { hash, bytes } if bytes.is_empty() => {
                return self.asset_frame(pipe, hash);
            }
            Frame::Asset { .. } => return vec![Effect::Drop { pipe }],
            Frame::Message(message) => message,
        };
        let connected = self
            .seats
            .get(&pipe)
            .and_then(|seat| seat.client.as_deref());
        let joined = connected.is_some();
        match message {
            ToDocument::Join {
                contract,
                client,
                epoch,
                rev,
                fresh,
            } if connected.is_none_or(|id| id == client) => {
                self.join(pipe, contract, client, epoch, rev, fresh)
            }
            ToDocument::Change { seq, base, body } if joined => self.change(pipe, seq, base, body),
            ToDocument::Place { rev, body } if joined => self.place(pipe, rev, body),
            ToDocument::Query { id, body } if joined => self.query(pipe, id, body),
            ToDocument::People { id } if joined => self.people(pipe, id),
            _ => vec![Effect::Drop { pipe }],
        }
    }

    fn asset_frame(&self, pipe: PipeId, hash: Hash) -> Vec<Effect> {
        self.assets.get(&hash).map_or_else(Vec::new, |asset| {
            vec![Effect::Send {
                to: vec![pipe],
                frame: contract::encode_asset(&hash, asset).into(),
                catchup: true,
            }]
        })
    }

    fn join(
        &mut self,
        pipe: PipeId,
        contract_number: u32,
        client: String,
        epoch: u64,
        rev: Rev,
        fresh: bool,
    ) -> Vec<Effect> {
        if contract_number != contract::CONTRACT {
            let reason = if contract_number < contract::CONTRACT {
                ClosedReason::ClientOutdated
            } else {
                ClosedReason::HostOutdated
            };
            let closed = ToClient::Closed { reason };
            return vec![send_to(vec![pipe], &closed), Effect::Drop { pipe }];
        }
        let mut effects: Vec<Effect> = self
            .seats
            .iter()
            .filter(|(other, seat)| **other != pipe && seat.client.as_ref() == Some(&client))
            .map(|(pipe, _)| Effect::Drop { pipe: *pipe })
            .collect();
        for effect in &effects {
            if let Effect::Drop { pipe } = effect {
                self.seats.remove(pipe);
            }
        }
        let catchup = self.catchup(epoch, rev);
        let peers = self.peers(pipe);
        let Some(seat) = self.seats.get_mut(&pipe) else {
            return effects;
        };
        let reloading = seat.client.is_some();
        seat.client = Some(client.clone());
        let seq = self.seqs.get(&client).copied();
        if seat.viewer.can_edit && fresh {
            self.seqs.entry(client.clone()).or_insert(0);
        }
        let joined = ToClient::Joined {
            id: client.clone(),
            name: seat.viewer.name.clone(),
            can_edit: seat.viewer.can_edit,
            recovery: seat.recovery,
            epoch: self.epoch,
            rev: self.rev,
            seq,
            peers,
            catchup,
        };
        let peer = (!reloading).then(|| {
            ToClient::Peer(Peer {
                id: client,
                person: seat.viewer.id.clone(),
                name: seat.viewer.name.clone(),
                place: Value::Null,
            })
        });
        let catchup = |message: ToClient| Effect::Send {
            to: vec![pipe],
            frame: contract::encode_message(&message).into(),
            catchup: true,
        };
        effects.push(catchup(joined));
        if self.waits {
            effects.push(catchup(self.waiting_to_save()));
        }
        if let Some(peer) = peer {
            effects.push(send_to(self.others(pipe), &peer));
        }
        effects
    }

    fn catchup(&self, epoch: u64, rev: Rev) -> Catchup {
        let missed = self
            .log_index(rev)
            .filter(|_| epoch != 0 && epoch == self.epoch && rev >= self.sealed_rev);
        missed.map_or_else(
            || Catchup::Snapshot {
                snapshot: F::snapshot(&self.model).0,
            },
            |at| Catchup::Missed {
                changes: self.log[at..].iter().map(changed_of).collect(),
            },
        )
    }

    fn log_index(&self, rev: Rev) -> Option<usize> {
        let at = usize::try_from(rev.checked_sub(self.first_rev)?).ok()?;
        (at <= self.log.len()).then_some(at)
    }

    fn peers(&self, pipe: PipeId) -> Vec<Peer> {
        self.seats
            .iter()
            .filter(|(other, _)| **other != pipe)
            .filter_map(|(_, seat)| {
                Some(Peer {
                    id: seat.client.clone()?,
                    person: seat.viewer.id.clone(),
                    name: seat.viewer.name.clone(),
                    place: seat.place.clone(),
                })
            })
            .collect()
    }

    fn others(&self, pipe: PipeId) -> Vec<PipeId> {
        self.joined_pipes().filter(|other| *other != pipe).collect()
    }

    fn joined_pipes(&self) -> impl Iterator<Item = PipeId> {
        self.seats
            .iter()
            .filter(|(_, seat)| seat.client.is_some())
            .map(|(pipe, _)| *pipe)
    }

    fn change(&mut self, pipe: PipeId, seq: Seq, base: Rev, body: Value) -> Vec<Effect> {
        let Some(seat) = self.seats.get(&pipe) else {
            return Vec::new();
        };
        let (Some(client), author) = (seat.client.clone(), seat.viewer.name.clone()) else {
            return Vec::new();
        };
        if !seat.viewer.can_edit {
            let detail = "This person can only read the file.".to_owned();
            return vec![refuse(pipe, seq, RefusedReason::Invalid, Some(detail))];
        }
        if seq <= self.seqs.get(&client).copied().unwrap_or(0) {
            return Vec::new();
        }
        // A retry across a redaction could restore a removed annotation. This
        // boundary survives a save and journal rotation while peers are connected.
        if base < self.sealed_rev {
            let detail = "The file was redacted. Read it again before editing.".to_owned();
            return vec![refuse(pipe, seq, RefusedReason::Invalid, Some(detail))];
        }
        let change = match serde_json::from_value::<F::Change>(body) {
            Ok(change) => change,
            Err(error) => {
                let detail = format!("The change is not valid: {error}.");
                return vec![refuse(pipe, seq, RefusedReason::Invalid, Some(detail))];
            }
        };
        if let Err(detail) = F::sendable(&self.model, &change) {
            return vec![refuse(pipe, seq, RefusedReason::Invalid, Some(detail))];
        }
        if base > self.rev {
            let detail = format!(
                "The file opened again since rev {base} and is at rev {} now. Read again.",
                self.rev
            );
            return vec![refuse(pipe, seq, RefusedReason::Invalid, Some(detail))];
        }
        let Some(at) = self.log_index(base) else {
            let detail = format!("The changes since rev {base} are gone. Read again.");
            return vec![refuse(pipe, seq, RefusedReason::Behind, Some(detail))];
        };
        match F::apply(&mut self.model, change, &self.log[at..], &mut self.assets) {
            Ok(change) => {
                self.seqs.insert(client.clone(), seq);
                self.ordered(change, author, client, seq, None)
            }
            Err(Refused::Behind(detail)) => {
                vec![refuse(pipe, seq, RefusedReason::Behind, Some(detail))]
            }
            Err(Refused::Invalid(detail)) => {
                vec![refuse(pipe, seq, RefusedReason::Invalid, Some(detail))]
            }
        }
    }

    fn ordered(
        &mut self,
        change: F::Change,
        author: String,
        client: String,
        seq: Seq,
        imported: Option<(Rev, &[u8])>,
    ) -> Vec<Effect> {
        self.rev += 1;
        if F::seals(&change) {
            self.sealed_rev = self.rev;
        }
        F::map_places(self.seats.values_mut().map(|seat| &mut seat.place), &change);
        let corrections: Vec<_> = self
            .seats
            .iter()
            .filter_map(|(&pipe, seat)| {
                F::retarget(&seat.place, &change).map(|place| (pipe, place))
            })
            .collect();
        let ordered = Ordered {
            rev: self.rev,
            author,
            client,
            seq,
            change,
        };
        let changed = changed_of(&ordered);
        let mut record = serde_json::to_vec(&changed).unwrap_or_default();
        if let Some((saved, bytes)) = imported {
            // The ordered change uses live positions. Keep the writer's actual
            // copy in the journal, never in the change sent to readers.
            record.push(b'\n');
            record.extend_from_slice(&saved.to_be_bytes());
            record.extend_from_slice(bytes);
        }
        self.log.push(ordered);
        let mut effects = vec![
            Effect::Append(record),
            send_to(self.joined_pipes().collect(), &ToClient::Changed(changed)),
            Effect::Unsaved,
        ];
        for (pipe, place) in corrections {
            effects.extend(self.place(pipe, self.rev, place));
        }
        effects
    }

    fn place(&mut self, pipe: PipeId, rev: Rev, mut body: Value) -> Vec<Effect> {
        let Some(at) = self.log_index(rev) else {
            return Vec::new();
        };
        for ordered in &self.log[at..] {
            F::map_places(std::iter::once(&mut body), &ordered.change);
            if let Some(moved) = F::retarget(&body, &ordered.change) {
                body = moved;
            }
        }
        let Some(seat) = self.seats.get_mut(&pipe) else {
            return Vec::new();
        };
        if seat.place == body {
            return Vec::new();
        }
        seat.place.clone_from(&body);
        let Some(id) = seat.client.clone() else {
            return Vec::new();
        };
        let peer = ToClient::Peer(Peer {
            id,
            person: seat.viewer.id.clone(),
            name: seat.viewer.name.clone(),
            place: body,
        });
        vec![send_to(self.others(pipe), &peer)]
    }

    fn people(&self, pipe: PipeId, id: u64) -> Vec<Effect> {
        let people = self
            .seats
            .iter()
            .filter(|(other, seat)| **other != pipe && seat.client.is_some())
            .map(|(_, seat)| {
                json!({
                    "name": seat.viewer.name,
                    "place": F::describe_place(&self.model, &seat.place),
                })
            })
            .collect();
        let answer = ToClient::Answer {
            id,
            rev: self.rev,
            body: Value::Array(people),
        };
        vec![send_to(vec![pipe], &answer)]
    }

    fn query(&mut self, pipe: PipeId, id: u64, body: Value) -> Vec<Effect> {
        let Ok(query) = serde_json::from_value::<F::Query>(body) else {
            return vec![Effect::Drop { pipe }];
        };
        let mut effects = Vec::new();
        if let Some(seat) = self.seats.get(&pipe)
            && seat
                .client
                .as_deref()
                .is_some_and(|id| id.starts_with("agent-"))
        {
            let place = F::query_place(&self.model, &query).unwrap_or_default();
            effects = self.place(pipe, self.rev, place);
        }
        let answer = ToClient::Answer {
            id,
            rev: self.rev,
            body: F::query(&self.model, query).0,
        };
        effects.push(send_to(vec![pipe], &answer));
        effects
    }

    fn left(&mut self, pipe: PipeId) -> Vec<Effect> {
        let Some(id) = self.seats.remove(&pipe).and_then(|seat| seat.client) else {
            return Vec::new();
        };
        vec![send_to(
            self.joined_pipes().collect(),
            &ToClient::Left { id },
        )]
    }

    fn file_changed(&mut self, file: &[u8], writer: &str) -> Vec<Effect> {
        let mut assets = self.assets.clone();
        let Ok(mut new) = F::read(file, &mut assets) else {
            return Vec::new();
        };
        let Some((saved, changes)) = self.nearest_changes(&mut new) else {
            return Vec::new();
        };
        if changes.is_empty() {
            // Replacing the disk with an older save leaves no edit to broadcast,
            // but that copy no longer contains the current revision.
            if self.saved_rev == self.rev && saved < self.rev {
                self.saved_rev = saved;
                return vec![Effect::FileTaken, Effect::Unsaved];
            }
            return vec![Effect::FileTaken];
        }
        let mut staged = (changes.len() > 1).then(|| self.model.clone());
        let model = staged.as_mut().unwrap_or(&mut self.model);
        let Ok(accepted) = changes
            .into_iter()
            .map(|change| F::apply(model, change, &[], &mut assets))
            .collect::<Result<Vec<_>, _>>()
        else {
            return Vec::new();
        };
        if let Some(model) = staged {
            self.model = model;
        }
        let mut effects = vec![Effect::FileTaken];
        let last = accepted.len() - 1;
        for (index, change) in accepted.into_iter().enumerate() {
            effects.extend(self.ordered(
                change,
                writer.to_owned(),
                format!("file:{writer}"),
                0,
                (index == last).then_some((saved, file)),
            ));
        }
        self.assets = assets;
        self.external = Some(External { saved, model: new });
        effects
    }

    fn nearest_changes(&mut self, new: &mut F::Model) -> Option<(Rev, Vec<F::Change>)> {
        let mut assets = self.assets.clone();
        let mut state = F::read(&self.original, &mut assets).ok()?;
        F::match_ids(&mut state, &self.original_ids);
        let mut applied = self.first_rev;
        let mut distance = usize::MAX;
        let mut nearest = None;
        let mut log = self.log.iter();
        for &saved in &self.saved_states {
            while applied < saved {
                let ordered = log.next()?;
                F::apply(&mut state, ordered.change.clone(), &[], &mut assets).ok()?;
                applied = ordered.rev;
            }
            let since = log.as_slice();
            let has_local = since.iter().any(|ordered| !ordered.from_file());
            let base = if !has_local {
                &self.model
            } else if let Some(ext) = self.external.as_mut().filter(|ext| ext.saved == saved) {
                F::match_ids(&mut ext.model, &F::file_ids(&state));
                &ext.model
            } else {
                &state
            };
            F::match_ids(new, &F::file_ids(base));
            let changes = F::compare(base, new);
            let cost = F::distance(&changes);
            if cost > distance {
                continue;
            }
            // Saved revisions are oldest first. A conflict in the closest
            // version must not make us apply a diff from a less likely base.
            nearest = (!has_local || F::can_merge(base, &self.model, new, &changes, since))
                .then_some((saved, changes));
            distance = cost;
        }
        nearest
    }

    pub fn save(&mut self, file: &[u8]) -> Vec<Effect> {
        if self.rev == self.saved_rev {
            return Vec::new();
        }
        match F::write(&self.model, file, &self.assets) {
            Ok(file) => vec![Effect::Write {
                rev: self.rev,
                file,
            }],
            Err(_) => self.save_waits(),
        }
    }

    fn remember_save(&mut self, rev: Rev) {
        self.saved_rev = rev;
        if self.saved_states.last() != Some(&rev) {
            self.saved_states.push(rev);
        }
        if self.saved_states.len() > MOST_SAVED_STATES {
            self.saved_states.remove(1);
        }
    }

    fn saved(&mut self, rev: Rev) -> Vec<Effect> {
        self.remember_save(rev);
        self.waits = false;
        let saved = ToClient::Saved { rev, waits: false };
        vec![send_to(self.joined_pipes().collect(), &saved)]
    }

    fn save_waits(&mut self) -> Vec<Effect> {
        if self.waits {
            return Vec::new();
        }
        self.waits = true;
        vec![send_to(
            self.joined_pipes().collect(),
            &self.waiting_to_save(),
        )]
    }

    fn waiting_to_save(&self) -> ToClient {
        ToClient::Saved {
            rev: self.saved_rev,
            waits: true,
        }
    }

    fn rebased(&mut self, file: Vec<u8>, epoch: u64) -> Vec<Effect> {
        if let Some(hash) = F::base_asset(&self.model) {
            self.assets.retain_only(&hash);
        }
        self.original = file;
        self.original_ids = self.file_ids();
        self.external = None;
        self.first_rev = self.rev;
        self.log.clear();
        self.saved_states = vec![self.rev];
        self.saved_rev = self.rev;
        self.epoch = epoch;
        Vec::new()
    }
}

fn send_to(to: Vec<PipeId>, message: &ToClient) -> Effect {
    Effect::Send {
        to,
        frame: contract::encode_message(message).into(),
        catchup: false,
    }
}

fn refuse(pipe: PipeId, seq: Seq, reason: RefusedReason, detail: Option<String>) -> Effect {
    send_to(
        vec![pipe],
        &ToClient::Refused {
            seq,
            reason,
            detail,
        },
    )
}

fn changed_of<C: serde::Serialize>(ordered: &Ordered<C>) -> Changed {
    Changed {
        rev: ordered.rev,
        author: ordered.author.clone(),
        client: ordered.client.clone(),
        seq: ordered.seq,
        body: serde_json::to_value(&ordered.change).unwrap_or_default(),
    }
}
