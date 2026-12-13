use std::collections::{BTreeMap, HashMap, VecDeque};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    Answer, Assets, CONTRACT, Catchup, Changed, ClosedReason, Document, Effect, Format, Frame,
    Guide, Input, Ordered, PipeId, Refused, RefusedReason, Restored, Rev, Seq, Snapshot, ToClient,
    ToDocument, Unreadable, Unwritable, Viewer, contract,
};

struct Sheet;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Model {
    cells: BTreeMap<String, String>,
    lines: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Change {
    Set { key: String, value: String },
    Insert { at: usize, line: String },
    Seal,
    Merged { key: String, value: String },
}

impl Format for Sheet {
    type Model = Model;
    type Change = Change;
    type Query = String;

    fn read(file: &[u8], _assets: &mut Assets) -> Result<Model, Unreadable> {
        serde_json::from_slice(file).map_err(|error| Unreadable(error.to_string()))
    }

    fn snapshot(model: &Model) -> Snapshot {
        Snapshot(json!(model))
    }

    fn sendable(change: &Change) -> Result<(), String> {
        match change {
            Change::Merged { .. } => Err("only the server merges".to_owned()),
            _ => Ok(()),
        }
    }

    fn apply(
        model: &mut Model,
        change: Change,
        since: &[Ordered<Change>],
        _assets: &mut Assets,
    ) -> Result<Change, Refused> {
        match &change {
            Change::Set { key, value } | Change::Merged { key, value } => {
                model.cells.insert(key.clone(), value.clone());
            }
            Change::Insert { at, line } => {
                let moved = since
                    .iter()
                    .any(|ordered| matches!(ordered.change, Change::Insert { .. }));
                if moved {
                    return Err(Refused::Behind("lines moved".to_owned()));
                }
                if *at > model.lines.len() {
                    return Err(Refused::Invalid("no such line".to_owned()));
                }
                model.lines.insert(*at, line.clone());
            }
            Change::Seal => {}
        }
        Ok(change)
    }

    fn compare(from: &Model, to: &Model) -> Vec<Change> {
        let cells = to
            .cells
            .iter()
            .filter(|(key, value)| from.cells.get(*key) != Some(value))
            .map(|(key, value)| Change::Set {
                key: key.clone(),
                value: value.clone(),
            });
        let lines = to
            .lines
            .iter()
            .enumerate()
            .filter(|(_, line)| !from.lines.contains(line))
            .map(|(at, line)| Change::Insert {
                at: at.min(from.lines.len()),
                line: line.clone(),
            });
        cells.chain(lines).collect()
    }

    fn write(model: &Model, _file: &[u8], _assets: &Assets) -> Result<Vec<u8>, Unwritable> {
        serde_json::to_vec(model).map_err(|error| Unwritable(error.to_string()))
    }

    fn query_place(_model: &Model, query: &String) -> Option<Value> {
        (!query.is_empty()).then(|| json!({"cell": query}))
    }

    fn query(model: &Model, query: String) -> Answer {
        Answer(json!(model.cells.get(&query)))
    }

    fn guide() -> Guide {
        Guide {
            format: "sheet".to_owned(),
            ops: Vec::new(),
        }
    }

    fn retarget(place: &Value, change: &Change) -> Option<Value> {
        (matches!(change, Change::Seal) && place.get("cell").is_some()).then_some(Value::Null)
    }

    fn seals(change: &Change) -> bool {
        matches!(change, Change::Seal)
    }
}

fn file_of(model: &Model) -> Vec<u8> {
    serde_json::to_vec(model).unwrap()
}

fn viewer(name: &str) -> Viewer {
    Viewer {
        id: name.to_owned(),
        name: name.to_owned(),
        can_edit: true,
    }
}

fn opened() -> Document<Sheet> {
    Document::open(file_of(&Model::default()), 1, HashMap::new()).unwrap()
}

fn frame(message: &ToDocument) -> Vec<u8> {
    contract::encode_message(message)
}

fn join_frame(client: &str, epoch: u64, rev: Rev) -> Vec<u8> {
    join_frame_of(client, epoch, rev, true)
}

fn join_frame_of(client: &str, epoch: u64, rev: Rev, fresh: bool) -> Vec<u8> {
    frame(&ToDocument::Join {
        contract: CONTRACT,
        client: client.to_owned(),
        epoch,
        rev,
        fresh,
    })
}

fn change_frame(seq: Seq, base: Rev, change: &Change) -> Vec<u8> {
    frame(&ToDocument::Change {
        seq,
        base,
        body: json!(change),
    })
}

fn set(key: &str, value: &str) -> Change {
    Change::Set {
        key: key.to_owned(),
        value: value.to_owned(),
    }
}

fn message_to(document: &mut Document<Sheet>, pipe: PipeId, frame: Vec<u8>) -> Vec<Effect> {
    document.step(Input::Message { pipe, frame })
}

fn connect(document: &mut Document<Sheet>, pipe: PipeId, name: &str) -> Vec<Effect> {
    document.step(Input::Connected {
        recovery: false,
        pipe,
        viewer: viewer(name),
    });
    message_to(document, pipe, join_frame(name, 0, 0))
}

fn messages_for(pipe: PipeId, effects: &[Effect]) -> Vec<ToClient> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Send { to, frame, .. } if to.contains(&pipe) => {
                match contract::decode::<ToClient>(frame) {
                    Ok(Frame::Message(message)) => Some(message),
                    _ => None,
                }
            }
            _ => None,
        })
        .collect()
}

#[test]
fn joining_during_a_delayed_save_reports_it_only_to_the_new_viewer() {
    let mut document = opened();
    connect(&mut document, 1, "a");
    message_to(&mut document, 1, change_frame(1, 0, &set("k", "v")));
    document.step(Input::SaveWaits);
    let joined = connect(&mut document, 2, "b");
    assert!(matches!(
        &messages_for(2, &joined)[..],
        [
            ToClient::Joined { rev: 1, .. },
            ToClient::Saved {
                rev: 0,
                waits: true
            }
        ]
    ));
    assert!(matches!(&messages_for(1, &joined)[..], [ToClient::Peer(_)]));
    assert!(document.step(Input::SaveWaits).is_empty());
    document.step(Input::Saved { rev: 1 });
    let again = connect(&mut document, 3, "c");
    assert!(matches!(
        &messages_for(3, &again)[..],
        [ToClient::Joined { .. }]
    ));
}

#[test]
fn only_a_targeted_agent_read_moves_its_own_place_and_repeated_reads_are_quiet() {
    let mut document = opened();
    connect(&mut document, 1, "agent-3");
    connect(&mut document, 2, "person");
    let query = |key: &str| {
        frame(&ToDocument::Query {
            id: 7,
            body: json!(key),
        })
    };
    let effects = message_to(&mut document, 1, query("A1"));
    assert!(
        matches!(&messages_for(2, &effects)[..], [ToClient::Peer(peer)]
        if peer.id == "agent-3" && peer.place == json!({"cell": "A1"}))
    );
    assert!(matches!(
        &messages_for(1, &effects)[..],
        [ToClient::Answer { id: 7, .. }]
    ));
    let again = message_to(&mut document, 1, query("A1"));
    assert!(messages_for(2, &again).is_empty());
    let human = message_to(&mut document, 2, query("B2"));
    assert!(messages_for(1, &human).is_empty());
    let broad = message_to(&mut document, 1, query(""));
    assert!(matches!(&messages_for(2, &broad)[..], [ToClient::Peer(peer)] if peer.place.is_null()));
}

#[test]
fn a_seal_survives_save_delays_replay_and_stale_edits_after_rebase() {
    let mut document = opened();
    connect(&mut document, 1, "ana");
    connect(&mut document, 2, "ben");
    let effects = message_to(&mut document, 1, change_frame(1, 0, &Change::Seal));
    let records: Vec<_> = effects
        .into_iter()
        .filter_map(|e| match e {
            Effect::Append(record) => Some(record),
            _ => None,
        })
        .collect();
    let file = file_of(&Model::default());
    let restored = Document::<Sheet>::restore(
        file.clone(),
        Restored {
            first_rev: 0,
            epoch: 1,
            seqs: HashMap::new(),
            saved: vec![],
        },
        &records,
    )
    .unwrap();
    assert!(restored.needs_seal());
    document.step(Input::Connected {
        recovery: false,
        pipe: 3,
        viewer: viewer("late"),
    });
    let joined = message_to(&mut document, 3, join_frame("late", 1, 0));
    assert!(matches!(
        messages_for(3, &joined).as_slice(),
        [ToClient::Joined {
            catchup: Catchup::Snapshot { .. },
            ..
        }]
    ));
    document.step(Input::SaveWaits);
    let stale = change_frame(1, 0, &set("a1", "stale"));
    for rebased in [false, true] {
        if rebased {
            document.step(Input::Saved { rev: 1 });
            document.step(Input::Rebased {
                file: file.clone(),
                epoch: 2,
            });
        }
        assert_eq!(document.needs_seal(), !rebased);
        let effects = message_to(&mut document, 2, stale.clone());
        assert!(matches!(
            messages_for(2, &effects).as_slice(),
            [ToClient::Refused {
                reason: RefusedReason::Invalid,
                ..
            }]
        ));
    }
    message_to(&mut document, 2, change_frame(1, 1, &set("a1", "fresh")));
    assert_eq!(document.rev(), 2);
}

#[test]
fn a_client_reloads_on_the_same_pipe_without_becoming_its_own_peer() {
    let mut document = opened();
    connect(&mut document, 1, "ana");
    connect(&mut document, 2, "ben");
    let effects = message_to(&mut document, 1, join_frame_of("ana", 0, 0, false));
    assert!(messages_for(2, &effects).is_empty());
    assert!(
        matches!(messages_for(1,&effects).as_slice(), [ToClient::Joined{peers,..}] if peers.len()==1 && peers[0].id=="ben")
    );
    message_to(&mut document, 1, change_frame(1, 0, &set("a1", "next")));
    assert_eq!(document.rev(), 1);
    assert!(matches!(
        message_to(&mut document, 1, join_frame("ben", 0, 0)).as_slice(),
        [Effect::Drop { pipe: 1 }]
    ));
}

#[test]
fn a_batch_sent_twice_applies_once() {
    let mut document = opened();
    connect(&mut document, 1, "ana");
    let change = change_frame(1, 0, &set("a1", "x"));
    message_to(&mut document, 1, change.clone());
    assert_eq!(message_to(&mut document, 1, change), Vec::new());
    assert_eq!(document.rev(), 1);
}

#[test]
fn a_change_on_old_positions_is_refused_and_a_key_is_not() {
    let mut document = opened();
    connect(&mut document, 1, "ana");
    connect(&mut document, 2, "ben");
    let first = Change::Insert {
        at: 0,
        line: "one".to_owned(),
    };
    message_to(&mut document, 1, change_frame(1, 0, &first));
    let late = Change::Insert {
        at: 0,
        line: "two".to_owned(),
    };
    let effects = message_to(&mut document, 2, change_frame(1, 0, &late));
    assert!(matches!(
        messages_for(2, &effects).as_slice(),
        [ToClient::Refused {
            seq: 1,
            reason: RefusedReason::Behind,
            ..
        }]
    ));
    assert_eq!(document.rev(), 1);
    let again = message_to(&mut document, 2, change_frame(1, 1, &late));
    assert!(matches!(
        messages_for(2, &again).as_slice(),
        [ToClient::Changed(_)]
    ));
    let key = message_to(&mut document, 1, change_frame(2, 0, &set("a1", "x")));
    assert!(matches!(
        messages_for(1, &key).as_slice(),
        [ToClient::Changed(Changed { rev: 3, .. })]
    ));
}

#[test]
fn another_contract_number_cannot_join_and_learns_which_side_to_update() {
    let mut document = opened();
    for (pipe, contract, reason) in [
        (1, CONTRACT - 1, ClosedReason::ClientOutdated),
        (2, CONTRACT + 1, ClosedReason::HostOutdated),
    ] {
        document.step(Input::Connected {
            recovery: false,
            pipe,
            viewer: viewer("ana"),
        });
        let effects = message_to(
            &mut document,
            pipe,
            frame(&ToDocument::Join {
                contract,
                client: "ana".to_owned(),
                epoch: 0,
                rev: 0,
                fresh: true,
            }),
        );
        assert_eq!(messages_for(pipe, &effects), [ToClient::Closed { reason }]);
        assert!(effects.contains(&Effect::Drop { pipe }));
    }
}

#[test]
fn reopening_keeps_the_same_merge_history_for_a_late_external_write() {
    let mut world = World::new(1);
    connect(&mut world.document, 1, "ana");
    let mut old = Vec::new();
    for rev in 1..=40 {
        let change = change_frame(rev, rev - 1, &set("a1", &rev.to_string()));
        let effects = message_to(&mut world.document, 1, change);
        world.run_effects(effects);
        world.save();
        if rev == 1 {
            old.clone_from(&world.disk);
        }
    }
    let external = Input::FileChanged {
        file: old,
        writer: "script".to_owned(),
    };
    let mut reopened = Document::<Sheet>::restore(
        world.original,
        Restored {
            epoch: 1,
            first_rev: 0,
            seqs: HashMap::new(),
            saved: world.saved,
        },
        &world.records,
    )
    .unwrap();
    world.document.step(external.clone());
    reopened.step(external);
    assert_eq!(world.document.model().cells["a1"], "1");
    assert_eq!(reopened.model(), world.document.model());
}

#[test]
fn restoring_a_rebased_document_rejects_gaps_and_impossible_save_markers() {
    let record = |rev| {
        serde_json::to_vec(&Changed {
            rev,
            author: "Ana".to_owned(),
            client: "view".to_owned(),
            seq: rev,
            body: serde_json::to_value(set("a1", "edited")).unwrap(),
        })
        .unwrap()
    };
    let recover = |revisions: &[Rev], saved| {
        Document::<Sheet>::restore(
            file_of(&Model::default()),
            Restored {
                epoch: 2,
                first_rev: 7,
                seqs: HashMap::new(),
                saved,
            },
            &revisions.iter().copied().map(record).collect::<Vec<_>>(),
        )
    };
    let good = recover(&[8, 9], vec![8]).unwrap();
    assert_eq!(good.model().cells["a1"], "edited");
    assert_eq!((good.rev(), good.saved_rev()), (9, 8));
    assert!(recover(&[9], vec![]).is_err());
    assert!(recover(&[8, 8], vec![]).is_err());
    assert!(recover(&[8], vec![9]).is_err());
    assert!(recover(&[8, 9], vec![9, 8]).is_err());
}

#[test]
fn a_late_write_keeps_the_edits_made_while_the_program_worked() {
    let mut document = opened();
    connect(&mut document, 1, "ana");
    message_to(&mut document, 1, change_frame(1, 0, &set("a1", "first")));
    let saved = document.model().clone();
    document.step(Input::Saved { rev: 1 });
    message_to(&mut document, 1, change_frame(2, 1, &set("a2", "second")));
    message_to(&mut document, 1, change_frame(3, 2, &set("a3", "third")));
    let mut written = saved;
    written.cells.insert("b1".to_owned(), "script".to_owned());
    let effects = document.step(Input::FileChanged {
        file: file_of(&written),
        writer: "script".to_owned(),
    });
    let model = document.model();
    assert_eq!(model.cells["a2"], "second");
    assert_eq!(model.cells["a3"], "third");
    assert_eq!(model.cells["b1"], "script");
    assert!(matches!(
        messages_for(1, &effects).as_slice(),
        [ToClient::Changed(Changed { author, .. })] if author == "script"
    ));
}

struct Packet {
    pipe: PipeId,
    frame: Vec<u8>,
}

struct View {
    client: String,
    pipe: Option<PipeId>,
    model: Model,
    epoch: u64,
    rev: Rev,
    next_seq: Seq,
    pending: Option<(Seq, Change)>,
    queued: VecDeque<Change>,
    inbox: VecDeque<Vec<u8>>,
    last_moved: Rev,
}

impl View {
    fn new(client: &str) -> Self {
        Self {
            client: client.to_owned(),
            pipe: None,
            model: Model::default(),
            epoch: 0,
            rev: 0,
            next_seq: 1,
            pending: None,
            queued: VecDeque::new(),
            inbox: VecDeque::new(),
            last_moved: 0,
        }
    }

    fn applied(&mut self, changed: &Changed) {
        let change: Change = serde_json::from_value(changed.body.clone()).unwrap();
        match change {
            Change::Set { key, value } | Change::Merged { key, value } => {
                self.model.cells.insert(key, value);
            }
            Change::Insert { at, line } => {
                self.model.lines.insert(at, line);
                self.last_moved = changed.rev;
            }
            Change::Seal => {}
        }
        self.rev = changed.rev;
    }

    fn take_pending(&mut self, seq: Seq) {
        if self.pending.as_ref().is_some_and(|(mine, _)| *mine <= seq) {
            self.pending = None;
        }
    }

    fn next_frame(&mut self) -> Option<Vec<u8>> {
        if self.pending.is_none() {
            let change = self.queued.pop_front()?;
            self.pending = Some((self.next_seq, change));
            self.next_seq += 1;
            return Some(change_frame(
                self.next_seq - 1,
                self.rev,
                &self.pending.as_ref()?.1,
            ));
        }
        None
    }

    fn resend(&mut self) -> Option<Vec<u8>> {
        let rev = self.rev;
        let lines = self.model.lines.len();
        let (seq, change) = self.pending.as_mut()?;
        if let Change::Insert { at, .. } = change {
            *at = (*at).min(lines);
        }
        Some(change_frame(*seq, rev, change))
    }

    fn receive(&mut self, frame: &[u8]) -> Vec<Vec<u8>> {
        let Ok(Frame::Message(message)) = contract::decode::<ToClient>(frame) else {
            return Vec::new();
        };
        match message {
            ToClient::Joined {
                epoch,
                rev,
                seq,
                catchup,
                ..
            } => {
                self.epoch = epoch;
                match catchup {
                    Catchup::Snapshot { snapshot } => {
                        self.model = serde_json::from_value(snapshot).unwrap();
                        self.rev = rev;
                    }
                    Catchup::Missed { changes } => {
                        for changed in &changes {
                            self.applied(changed);
                        }
                    }
                }
                self.take_pending(seq.unwrap_or(0));
                self.resend()
                    .or_else(|| self.next_frame())
                    .into_iter()
                    .collect()
            }
            ToClient::Changed(changed) => {
                self.applied(&changed);
                if changed.client == self.client {
                    self.take_pending(changed.seq);
                }
                self.next_frame().into_iter().collect()
            }
            ToClient::Refused { reason, .. } => {
                assert_eq!(reason, RefusedReason::Behind);
                self.resend().into_iter().collect()
            }
            _ => Vec::new(),
        }
    }
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, limit: u64) -> u64 {
        self.next() % limit
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }
}

struct World {
    document: Document<Sheet>,
    original: Vec<u8>,
    records: Vec<Vec<u8>>,
    saved: Vec<Rev>,
    disk: Vec<u8>,
    views: Vec<View>,
    links: HashMap<PipeId, usize>,
    to_server: VecDeque<Packet>,
    next_pipe: PipeId,
    answered: Vec<Changed>,
    random: Random,
}

impl World {
    fn new(seed: u64) -> Self {
        let file = file_of(&Model::default());
        Self {
            document: Document::open(file.clone(), 1, HashMap::new()).unwrap(),
            original: file.clone(),
            records: Vec::new(),
            saved: Vec::new(),
            disk: file,
            views: ["ana", "ben", "cem"].map(View::new).into(),
            links: HashMap::new(),
            to_server: VecDeque::new(),
            next_pipe: 1,
            answered: Vec::new(),
            random: Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1),
        }
    }

    fn run_effects(&mut self, effects: Vec<Effect>) {
        for effect in effects {
            match effect {
                Effect::Send { to, frame, .. } => {
                    for pipe in to {
                        if let Some(view) = self.links.get(&pipe) {
                            self.views[*view].inbox.push_back(frame.to_vec());
                        }
                    }
                }
                Effect::Drop { pipe } => self.cut(pipe),
                Effect::Append(record) => {
                    self.answered.push(serde_json::from_slice(&record).unwrap());
                    self.records.push(record);
                }
                Effect::Write { rev, file } => {
                    self.disk = file;
                    self.saved.push(rev);
                    let effects = self.document.step(Input::Saved { rev });
                    self.run_effects(effects);
                }
                Effect::Unsaved | Effect::FileTaken => {}
            }
        }
    }

    fn cut(&mut self, pipe: PipeId) {
        if let Some(view) = self.links.remove(&pipe) {
            self.views[view].pipe = None;
            self.views[view].inbox.clear();
        }
        self.to_server.retain(|packet| packet.pipe != pipe);
    }

    fn connect(&mut self, view: usize) {
        let pipe = self.next_pipe;
        self.next_pipe += 1;
        self.links.insert(pipe, view);
        self.views[view].pipe = Some(pipe);
        let client = self.views[view].client.clone();
        let effects = self.document.step(Input::Connected {
            recovery: false,
            pipe,
            viewer: viewer(&client),
        });
        self.run_effects(effects);
        let join = join_frame(&client, self.views[view].epoch, self.views[view].rev);
        self.to_server.push_back(Packet { pipe, frame: join });
    }

    fn lose_link(&mut self, view: usize) {
        if let Some(pipe) = self.views[view].pipe {
            self.cut(pipe);
            let effects = self.document.step(Input::Left { pipe });
            self.run_effects(effects);
        }
    }

    fn deliver_to_server(&mut self) {
        if let Some(packet) = self.to_server.pop_front() {
            let effects = self.document.step(Input::Message {
                pipe: packet.pipe,
                frame: packet.frame,
            });
            self.run_effects(effects);
        }
    }

    fn deliver_to_view(&mut self, view: usize) {
        let Some(frame) = self.views[view].inbox.pop_front() else {
            return;
        };
        let Some(pipe) = self.views[view].pipe else {
            return;
        };
        for frame in self.views[view].receive(&frame) {
            self.to_server.push_back(Packet { pipe, frame });
        }
    }

    fn edit(&mut self, view: usize) {
        let key = self.random.below(5);
        let value = self.random.next();
        let change = if self.random.chance(30) {
            Change::Insert {
                at: 0,
                line: format!("{value}"),
            }
        } else {
            set(&format!("k{key}"), &format!("{value}"))
        };
        let target = &mut self.views[view];
        target.queued.push_back(change);
        if target.pipe.is_some()
            && let Some(frame) = target.next_frame()
            && let Some(pipe) = target.pipe
        {
            self.to_server.push_back(Packet { pipe, frame });
        }
    }

    fn save(&mut self) {
        let effects = self.document.step(Input::Save {
            file: self.disk.clone(),
        });
        self.run_effects(effects);
    }

    fn restart(&mut self) {
        for view in 0..self.views.len() {
            if let Some(pipe) = self.views[view].pipe {
                self.cut(pipe);
            }
        }
        self.to_server.clear();
        let seqs = self
            .answered
            .iter()
            .filter(|changed| changed.seq > 0)
            .map(|changed| (changed.client.clone(), changed.seq))
            .collect();
        self.document = Document::restore(
            self.original.clone(),
            Restored {
                epoch: 1,
                first_rev: 0,
                seqs,
                saved: self.saved.clone(),
            },
            &self.records,
        )
        .unwrap();
    }

    fn outside_write(&mut self) {
        let mut model: Model = serde_json::from_slice(&self.disk).unwrap();
        model
            .cells
            .insert(format!("out{}", self.random.below(3)), "outside".to_owned());
        self.disk = file_of(&model);
        let effects = self.document.step(Input::FileChanged {
            file: self.disk.clone(),
            writer: "script".to_owned(),
        });
        self.run_effects(effects);
    }

    fn settle(&mut self) {
        for view in 0..self.views.len() {
            if self.views[view].pipe.is_none() {
                self.connect(view);
            }
        }
        for _ in 0..100_000 {
            let quiet = self.to_server.is_empty()
                && self.views.iter().all(|view| {
                    view.inbox.is_empty() && view.pending.is_none() && view.queued.is_empty()
                });
            if quiet {
                return;
            }
            self.deliver_to_server();
            for view in 0..self.views.len() {
                self.deliver_to_view(view);
            }
        }
        panic!("the views did not settle");
    }

    fn step(&mut self) {
        let view = usize::try_from(self.random.below(3)).unwrap();
        match self.random.below(100) {
            0..=29 => self.edit(view),
            30..=54 => self.deliver_to_server(),
            55..=84 => self.deliver_to_view(view),
            85..=89 => self.lose_link(view),
            90..=94 => {
                if self.views[view].pipe.is_none() {
                    self.connect(view);
                }
            }
            95..=96 => self.save(),
            97 => self.restart(),
            _ => self.outside_write(),
        }
    }
}

#[test]
fn every_view_ends_equal_and_no_answered_change_is_lost() {
    for seed in 1..=40 {
        let mut world = World::new(seed);
        for view in 0..3 {
            world.connect(view);
        }
        for _ in 0..200 {
            world.step();
        }
        world.settle();
        let server = world.document.model().clone();
        for view in &world.views {
            assert_eq!(view.model, server, "seed {seed}, view {}", view.client);
            assert_eq!(view.rev, world.document.rev(), "seed {seed}");
        }
        let mut replayed = Model::default();
        for changed in &world.answered {
            let change = serde_json::from_value(changed.body.clone()).unwrap();
            Sheet::apply(&mut replayed, change, &[], &mut Assets::default()).unwrap();
        }
        assert_eq!(replayed, server, "seed {seed}");
        let revs: Vec<Rev> = world.answered.iter().map(|changed| changed.rev).collect();
        assert_eq!(
            revs,
            (1..=world.document.rev()).collect::<Vec<_>>(),
            "seed {seed}"
        );
    }
}

#[test]
fn a_restart_before_or_after_delivery_never_loses_or_duplicates_a_pending_edit() {
    for seed in 1..=12 {
        for delivered in [false, true] {
            for saved in [false, true] {
                let mut world = World::new(seed);
                world.connect(0);
                world.deliver_to_server();
                world.deliver_to_view(0);
                world.edit(0);
                let seq = world.views[0].pending.as_ref().unwrap().0;
                if delivered {
                    world.deliver_to_server();
                }
                if saved {
                    world.save();
                }
                let rev = world.document.rev();
                world.restart();
                assert_eq!(world.document.rev(), rev);
                world.connect(0);
                world.settle();
                assert_eq!(world.document.rev(), 1);
                assert_eq!(world.answered.len(), 1);
                assert_eq!(world.views[0].next_seq, seq + 1);
                assert_eq!(&world.views[0].model, world.document.model());
            }
        }
    }
}

#[test]
fn removing_a_target_updates_peers_and_a_delayed_cursor_cannot_restore_it() {
    let mut document = opened();
    connect(&mut document, 1, "ana");
    connect(&mut document, 2, "ben");
    let place = frame(&ToDocument::Place {
        rev: 0,
        body: json!({"cell":"B3"}),
    });
    message_to(&mut document, 1, place.clone());
    let effects = message_to(&mut document, 2, change_frame(1, 0, &Change::Seal));
    assert!(matches!(messages_for(2, &effects).as_slice(),
        [ToClient::Changed(_), ToClient::Peer(peer)] if peer.id == "ana" && peer.place.is_null()));
    assert!(message_to(&mut document, 1, place).is_empty());
    let joined = connect(&mut document, 3, "cam");
    assert!(matches!(messages_for(3, &joined).as_slice(),
        [ToClient::Joined { peers, .. }] if peers.iter().all(|p| p.place.is_null())));
}
