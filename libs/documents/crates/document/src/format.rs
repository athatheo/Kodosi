use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use sha2::{Digest as _, Sha256};

use crate::contract::{HASH_BYTES, Hash, Rev, Seq};

pub fn short_hash(text: &str) -> String {
    crate::contract::hex(&Sha256::digest(text.as_bytes())[..HASH_BYTES / 4])
}

#[derive(Debug, Clone, Default)]
pub struct Assets {
    held: HashMap<Hash, Arc<[u8]>>,
}

impl Assets {
    pub fn put(&mut self, bytes: &[u8]) -> Hash {
        let hash: Hash = Sha256::digest(bytes).into();
        self.held.entry(hash).or_insert_with(|| Arc::from(bytes));
        hash
    }

    pub fn retain_only(&mut self, hash: &Hash) {
        self.held.retain(|key, _| key == hash);
    }

    pub fn get(&self, hash: &Hash) -> Option<&Arc<[u8]>> {
        self.held.get(hash)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ordered<C> {
    pub rev: Rev,
    pub author: String,
    pub client: String,
    pub seq: Seq,
    pub change: C,
}

impl<C> Ordered<C> {
    pub fn from_file(&self) -> bool {
        self.seq == 0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot(pub Value);

/// Editor identities for parts that the file addresses by number.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileIds {
    pub last_number: u32,
    pub aliases: BTreeMap<u32, String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer(pub Value);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    #[error("Someone changed this first: {0}")]
    Behind(String),
    #[error("The change is not valid: {0}")]
    Invalid(String),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("The file cannot be read: {0}")]
pub struct Unreadable(pub String);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("The file cannot be written: {0}")]
pub struct Unwritable(pub String);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuideOp {
    pub name: String,
    pub does: String,
    pub fields: Vec<GuideField>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuideField {
    pub name: String,
    pub kind: String,
    pub required: bool,
    pub does: String,
}

#[must_use]
pub fn guide_op(name: &str, does: &str, fields: Vec<GuideField>) -> GuideOp {
    GuideOp {
        name: name.to_owned(),
        does: does.to_owned(),
        fields,
    }
}

#[must_use]
pub fn guide_field(name: &str, kind: &str, required: bool, does: &str) -> GuideField {
    GuideField {
        name: name.to_owned(),
        kind: kind.to_owned(),
        required,
        does: does.to_owned(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Guide {
    pub format: String,
    pub ops: Vec<GuideOp>,
}

pub trait Format: 'static {
    type Model: Clone + Send;
    type Change: Serialize + DeserializeOwned + Clone + Send + 'static;
    type Query: DeserializeOwned;

    fn opens(_file: &[u8]) -> Result<(), Unreadable> {
        Ok(())
    }

    fn read(file: &[u8], assets: &mut Assets) -> Result<Self::Model, Unreadable>;

    fn snapshot(model: &Self::Model) -> Snapshot;

    /// Check a new submission against the current file. File imports and journal
    /// replay go straight to apply, so existing content survives stricter edit rules.
    fn sendable(_model: &Self::Model, _change: &Self::Change) -> Result<(), String> {
        Ok(())
    }

    fn apply(
        model: &mut Self::Model,
        change: Self::Change,
        since: &[Ordered<Self::Change>],
        assets: &mut Assets,
    ) -> Result<Self::Change, Refused>;

    fn compare(from: &Self::Model, to: &Self::Model) -> Vec<Self::Change>;

    fn can_merge(
        _base: &Self::Model,
        _live: &Self::Model,
        _outside: &Self::Model,
        _changes: &[Self::Change],
        _since: &[Ordered<Self::Change>],
    ) -> bool {
        true
    }

    fn file_ids(_model: &Self::Model) -> FileIds {
        FileIds::default()
    }

    fn match_ids(_file: &mut Self::Model, _ids: &FileIds) {}

    fn base_asset(_model: &Self::Model) -> Option<Hash> {
        None
    }

    fn distance(changes: &[Self::Change]) -> usize {
        changes.len()
    }

    fn write(model: &Self::Model, file: &[u8], assets: &Assets) -> Result<Vec<u8>, Unwritable>;

    fn query_place(_model: &Self::Model, _query: &Self::Query) -> Option<Value> {
        None
    }

    fn query(model: &Self::Model, query: Self::Query) -> Answer;

    fn guide() -> Guide;

    /// A sealing change such as a redaction saves at once, so no journal keeps what it removed.
    fn seals(_change: &Self::Change) -> bool {
        false
    }

    fn map_places<'a>(_places: impl Iterator<Item = &'a mut Value>, _change: &Self::Change) {}

    fn retarget(_place: &Value, _change: &Self::Change) -> Option<Value> {
        None
    }

    fn retarget_group(place: &Value, changes: &[Self::Change]) -> Option<Value> {
        changes.iter().fold(None, |moved, inner| {
            Self::retarget(moved.as_ref().unwrap_or(place), inner).or(moved)
        })
    }

    fn describe_place(_model: &Self::Model, place: &Value) -> Value {
        place.clone()
    }
}
