use std::{collections::HashMap, sync::Arc};

use document::short_hash;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The attributes of a node, a mark or a shape that name a piece.
const NAMES: [&str; 4] = ["props", "end", "raw", "source"];

/// The XML of the file that the editor carries along without understanding it, each piece by the hash of
/// its text. A piece that is not here cannot be written, so no edit may name one. Copies of a document
/// share them until one of the copies gets another piece.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pieces(Arc<HashMap<String, String>>);

impl Pieces {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn keep(&mut self, xml: &str) -> String {
        let key = short_hash(xml);
        self.insert(&key, xml);
        key
    }

    pub fn take_in(&mut self, others: &Self) {
        for (key, xml) in others.0.iter() {
            self.insert(key, xml);
        }
    }

    fn insert(&mut self, key: &str, xml: &str) {
        if !self.holds(key) {
            Arc::make_mut(&mut self.0).insert(key.to_owned(), xml.to_owned());
        }
    }

    pub fn holds(&self, key: &str) -> bool {
        self.0.contains_key(key)
    }

    pub fn xml(&self, key: &str) -> Result<&str, String> {
        self.0
            .get(key)
            .map(String::as_str)
            .ok_or_else(|| format!("the piece {key} is missing"))
    }

    /// Whether something that stands for a piece can be written.
    pub fn check(&self, owner: &str, key: Option<&Value>) -> Result<(), String> {
        match key.and_then(Value::as_str) {
            Some(key) if self.holds(key) => Ok(()),
            Some(key) => Err(format!("The {owner} refers to missing XML fragment {key}.")),
            None => Err(format!(
                "The {owner} needs the piece of the file that it stands for."
            )),
        }
    }

    /// Whether something that can go without a piece can be written.
    pub fn check_if_named(&self, owner: &str, key: Option<&Value>) -> Result<(), String> {
        match key {
            None | Some(Value::Null) => Ok(()),
            key => self.check(owner, key),
        }
    }

    /// The pieces that this names, for a document that does not have them yet.
    #[must_use]
    pub fn named_in(&self, json: &Value) -> Self {
        let mut named = Self::default();
        self.collect(json, &mut named);
        named
    }

    fn collect(&self, json: &Value, named: &mut Self) {
        match json {
            Value::Object(fields) => {
                for (name, value) in fields {
                    if let Some(key) = value.as_str()
                        && NAMES.contains(&name.as_str())
                        && let Some(xml) = self.0.get(key)
                    {
                        named.insert(key, xml);
                    }
                    self.collect(value, named);
                }
            }
            Value::Array(values) => values.iter().for_each(|value| self.collect(value, named)),
            _ => {}
        }
    }
}
