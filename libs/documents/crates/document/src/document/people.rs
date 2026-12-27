use serde_json::{Value, json};

use super::{Document, send_to};
use crate::{
    contract::{
        self, Catchup, Changed, ClosedReason, Frame, Hash, Peer, RefusedReason, Rev, Seq, ToClient,
        ToDocument,
    },
    format::{Format, Ordered, Query, Refused},
    live::{Effect, PipeId},
};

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
        read: ordered.read,
    }
}

impl<F: Format> Document<F> {
    pub(super) fn message(&mut self, pipe: PipeId, frame: &[u8]) -> Vec<Effect> {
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
            ToDocument::Settle { mine } if joined => self.settle(pipe, mine),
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
                snapshot: F::snapshot(&self.model),
            },
            |at| Catchup::Missed {
                changes: self.log[at..].iter().map(changed_of).collect(),
            },
        )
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
                self.ordered(change, author, client, seq, None, None)
            }
            Err(Refused::Behind(detail)) => {
                vec![refuse(pipe, seq, RefusedReason::Behind, Some(detail))]
            }
            Err(Refused::Invalid(detail)) => {
                vec![refuse(pipe, seq, RefusedReason::Invalid, Some(detail))]
            }
        }
    }

    fn settle(&self, pipe: PipeId, mine: bool) -> Vec<Effect> {
        let seat = self.seats.get(&pipe);
        if self.asks && seat.is_some_and(|seat| seat.viewer.can_edit) {
            return vec![Effect::Settle { mine }];
        }
        Vec::new()
    }

    pub(super) fn ordered(
        &mut self,
        change: F::Change,
        author: String,
        client: String,
        seq: Seq,
        read: Option<Rev>,
        imported: Option<&[u8]>,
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
            read,
            change,
        };
        let changed = changed_of(&ordered);
        let mut record = serde_json::to_vec(&changed).unwrap_or_default();
        if let (Some(saved), Some(bytes)) = (read, imported) {
            // The ordered change uses live positions. Keep the writer's actual copy
            // in the journal. Exclude it from changes sent to readers.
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
        let Ok(query) = serde_json::from_value::<Query<F::Part>>(body) else {
            return vec![Effect::Drop { pipe }];
        };
        let (place, body) = match &query {
            Query::Read(part) => (
                F::place_of(&self.model, part),
                F::read_out(&self.model, part),
            ),
            Query::Check => (None, F::check(&self.model)),
        };
        let mut effects = Vec::new();
        if let Some(seat) = self.seats.get(&pipe)
            && seat
                .client
                .as_deref()
                .is_some_and(|id| id.starts_with("agent-"))
        {
            effects = self.place(pipe, self.rev, place.unwrap_or_default());
        }
        let rev = self.rev;
        effects.push(send_to(vec![pipe], &ToClient::Answer { id, rev, body }));
        effects
    }

    pub(super) fn left(&mut self, pipe: PipeId) -> Vec<Effect> {
        let Some(id) = self.seats.remove(&pipe).and_then(|seat| seat.client) else {
            return Vec::new();
        };
        vec![send_to(
            self.joined_pipes().collect(),
            &ToClient::Left { id },
        )]
    }
}
