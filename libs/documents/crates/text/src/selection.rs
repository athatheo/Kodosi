use serde_json::{Value, json};

use crate::{Node, Schema, Step};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Selection {
    pub from: usize,
    pub to: usize,
}

impl Selection {
    pub fn read(place: &Value) -> Option<Self> {
        let position = |key: &str| usize::try_from(place.get(key)?.as_u64()?).ok();
        Some(Self {
            from: position("from")?,
            to: position("to")?,
        })
    }

    #[must_use]
    pub fn within(self, doc: &Node) -> Self {
        let size = doc.content().size();
        let from = self.from.min(size);
        Self {
            from,
            to: self.to.clamp(from, size),
        }
    }

    pub fn text(self, doc: &Node) -> String {
        doc.slice(self.from, self.to).map_or_else(
            |_| String::new(),
            |slice| {
                slice
                    .content
                    .children()
                    .iter()
                    .map(Node::text_content)
                    .collect::<Vec<_>>()
                    .join("\n")
            },
        )
    }

    pub fn map<'a>(places: impl Iterator<Item = &'a mut Value>, schema: &Schema, steps: &[Value]) {
        // Decode each step once, even when several people are reading the file.
        let mut selections: Vec<_> = places
            .filter_map(|place| Self::read(place).map(|selection| (place, selection)))
            .collect();
        if selections.is_empty() {
            return;
        }
        for json in steps {
            let Ok(step) = Step::from_json(schema, json) else {
                return;
            };
            let map = step.map();
            for (_, selection) in &mut selections {
                selection.from = map.map(selection.from, 1);
                selection.to = map.map(selection.to, 1);
            }
        }
        for (place, Self { from, to }) in selections {
            place["from"] = json!(from);
            place["to"] = json!(to.max(from));
        }
    }
}
