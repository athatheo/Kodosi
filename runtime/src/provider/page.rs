//! A page of a list of conversations: as many as fit in the bytes that the caller takes, and the
//! cursor where the next page starts.

use super::{ConversationListPage, ConversationRef, Provider, storage};

/// The longest cursor: the provider's name, a colon and the ID of a conversation.
const MOST_CURSOR_BYTES: usize = 128;

pub(super) struct Page {
    items: Vec<ConversationRef>,
    bytes: usize,
    budget: usize,
}

impl Page {
    pub(super) const fn new(budget: usize) -> Self {
        Self {
            items: Vec::new(),
            bytes: 0,
            budget,
        }
    }

    pub(super) const fn len(&self) -> usize {
        self.items.len()
    }

    /// Adds `item` while the page has room for it, and says whether it did. An item that no page
    /// has room for is an error.
    pub(super) fn add(&mut self, item: ConversationRef) -> Result<bool, String> {
        let size = serde_json::to_vec(&item)
            .map_err(|error| error.to_string())?
            .len();
        if self.bytes.saturating_add(size) > self.budget {
            return if self.items.is_empty() {
                Err("Conversation metadata exceeds maxBytes".to_owned())
            } else {
                Ok(false)
            };
        }
        self.bytes += size;
        self.items.push(item);
        Ok(true)
    }

    /// The page, which the next one follows after the conversation `last` when more come.
    pub(super) fn end(self, provider: Provider, last: Option<&str>) -> ConversationListPage {
        ConversationListPage {
            items: self.items,
            next_cursor: last.map(|id| format!("{}:{id}", provider.executable())),
            has_more: last.is_some(),
        }
    }
}

/// The ID of the conversation after which a page starts, from the cursor of the page before.
pub(super) fn after(cursor: Option<&str>, provider: Provider) -> Result<Option<&str>, String> {
    let Some(cursor) = cursor else {
        return Ok(None);
    };
    if cursor.len() > MOST_CURSOR_BYTES {
        return Err("Conversation cursor exceeds its limit".to_owned());
    }
    let id = cursor
        .strip_prefix(provider.executable())
        .and_then(|rest| rest.strip_prefix(':'))
        .ok_or_else(|| "Cursor belongs to a different provider".to_owned())?;
    match provider {
        Provider::Claude => {
            storage::conversation_id(id)?;
        }
        Provider::Copilot if !is_copilot_id(id) => {
            return Err("Invalid conversation cursor".to_owned());
        }
        Provider::Copilot => {}
    }
    Ok(Some(id))
}

/// Copilot's index can hold an ID that is no UUID, which a page skips but goes on after.
pub(super) fn is_copilot_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() < MOST_CURSOR_BYTES - Provider::Copilot.executable().len()
        && !id.chars().any(char::is_control)
}
