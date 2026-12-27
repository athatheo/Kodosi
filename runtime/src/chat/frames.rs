//! What travels between the host of a session and the people who look at its chat.

use serde::{Deserialize, Serialize};

use super::{
    facts::{ChatCommand, ChatFacts, ChatNow, ChatPeer, ChatSetting, ChatState},
    items::{ChatBody, ChatItem, ChatPerson, ChatQueued, TurnEnd},
    questions::{ChatAnswer, ChatAsk},
    steps::{ChatHelper, ChatTask},
};

pub type ChatFrame = Frame<Box<ChatSnapshot>, ChatUpdate>;

/// The delivery pipe reads facts without building another copy of a conversation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
#[specta(inline)]
pub enum Frame<Snapshot, Update> {
    Snapshot(Snapshot),
    Update(Update),
    AnswerRejected(String),
    #[serde(rename_all = "camelCase")]
    Sent {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        refusal: Option<crate::text::Text>,
    },
    /// What the agent said to a message whose sender asked for it, or why nothing came.
    Answered {
        id: String,
        text: String,
        /// The files that it showed on the canvas for that, by their keys there.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        shown: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        failure: Option<crate::text::Text>,
    },
    Picture(PicturePart),
    /// The unsent message this device keeps for the conversation named by the next frame. The draft
    /// belongs to this device alone.
    Draft {
        key: String,
        draft: crate::chat::ChatDraft,
    },
}

impl ChatFrame {
    /// The host names only visitors, so words of a person without a name are the owner's. Says whether there are
    /// some.
    pub(crate) fn sign(&mut self, owner: &ChatPerson) -> bool {
        fn sender(item: &mut ChatItem) -> Option<&mut Option<ChatPerson>> {
            match &mut item.body {
                ChatBody::Person {
                    by, relay: None, ..
                } => Some(by),
                _ => None,
            }
        }
        let mut senders = Vec::new();
        match self {
            Self::Snapshot(chat) => {
                senders.extend(chat.items.iter_mut().filter_map(sender));
                senders.extend(chat.queued.iter_mut().map(|queued| &mut queued.by));
            }
            Self::Update(update) => {
                for change in &mut update.changes {
                    match change {
                        ChatChange::Insert { items, .. } => {
                            senders.extend(items.iter_mut().filter_map(sender));
                        }
                        ChatChange::Item { item } => senders.extend(sender(item)),
                        ChatChange::Queued { queued } => {
                            senders.extend(queued.iter_mut().map(|queued| &mut queued.by));
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        senders.retain(|by| by.is_none());
        let unsigned = !senders.is_empty();
        for by in senders {
            *by = Some(owner.clone());
        }
        unsigned
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct PicturePart {
    pub name: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub small: bool,
    pub offset: u64,
    pub total: u64,
    pub data: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatSnapshot {
    pub destination: String,
    pub revision: u64,
    pub state: ChatState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub now: Option<ChatNow>,
    pub facts: ChatFacts,
    pub items: Vec<ChatItem>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<ChatLine>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asks: Vec<ChatAsk>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub queued: Vec<ChatQueued>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tasks: Vec<ChatTask>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub helpers: Vec<ChatHelper>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commands: Vec<ChatCommand>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub settings: Vec<ChatSetting>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub peers: Vec<ChatPeer>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChatUpdate {
    pub revision: u64,
    pub changes: Vec<ChatChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline: Option<ChatOutline>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "change", rename_all = "camelCase")]
pub enum ChatChange {
    Insert {
        index: u32,
        items: Vec<ChatItem>,
    },
    Item {
        item: ChatItem,
    },
    Text {
        id: String,
        text: String,
    },
    ToolText {
        id: String,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        clip: Option<ChatClip>,
    },
    Remove {
        id: String,
    },
    Asks {
        asks: Vec<ChatAsk>,
    },
    Queued {
        queued: Vec<ChatQueued>,
    },
    Tasks {
        tasks: Vec<ChatTask>,
    },
    Helpers {
        helpers: Vec<ChatHelper>,
    },
    Commands {
        commands: Vec<ChatCommand>,
    },
    Settings {
        settings: Vec<ChatSetting>,
    },
    Peers {
        peers: Vec<ChatPeer>,
    },
    Facts {
        facts: Box<ChatFacts>,
    },
    State {
        state: ChatState,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        now: Option<ChatNow>,
    },
    Reset {
        destination: String,
    },
}

/// Replace the row suffix starting at `from` after applying this revision's item changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ChatOutline {
    pub from: u32,
    pub rows: Vec<ChatLine>,
}

/// Positions refer to items in the same revision. The first item supplies the stable row ID.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ChatLine {
    pub item: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rest: Vec<ChatSpan>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub live: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work: Option<ChatTrail>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<ChatEnd>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ChatSpan {
    pub start: u32,
    pub end: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ChatEnd {
    pub how: TurnEnd,
    pub ms: u64,
    pub separate: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ChatTrail {
    pub steps: u32,
    pub decisions: u32,
    pub helpers: u32,
    pub failed: u32,
    pub asking: bool,
    pub ms: u64,
    /// Half-open ranges in this trail, not in the whole conversation.
    pub batches: Vec<ChatSpan>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ChatClip {
    pub head: u32,
    pub tail: u32,
    pub separator: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "do", rename_all = "camelCase", deny_unknown_fields)]
pub enum ChatRequest {
    Send {
        destination: String,
        id: String,
        text: String,
        #[serde(rename = "promptFor", default, skip_serializing_if = "Option::is_none")]
        prompt_for: Option<crate::agents::Agent>,
        /// Its sender waits for the answer, so it gets a turn of its own.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        waits: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        literal: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pictures: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<ChatSentFile>,
    },
    /// Tells the sender of this message what the agent said to it, once its turn is over.
    AwaitAnswer {
        id: String,
    },
    HandOff {
        destination: String,
        terminal: String,
    },
    /// Takes back a message that the agent does not have, by its name in the chat.
    Unqueue {
        id: String,
    },
    /// Its sender needs no answer to this message any more, and hears so. If the agent does not have it, it goes
    /// nowhere, also when it comes later. A turn that is about nothing else stops.
    LetGo {
        id: String,
    },
    Answer {
        ask: String,
        answer: ChatAnswer,
    },
    Stop {
        destination: String,
        revision: u64,
    },
    Settings {
        destination: String,
    },
    Set {
        destination: String,
        key: String,
        value: String,
    },
    Picture {
        name: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        small: bool,
        #[serde(default)]
        offset: u64,
    },
}

impl ChatRequest {
    pub(crate) fn message_frame(
        destination: String,
        id: String,
        text: String,
        prompt_for: Option<crate::agents::Agent>,
        waits: bool,
        literal: bool,
        attached: &crate::files::Attached,
    ) -> Vec<u8> {
        use base64::Engine as _;
        let base64 = |bytes: &[u8]| crate::pipe::BASE64.encode(bytes);
        let message = Self::Send {
            destination,
            id,
            text,
            prompt_for,
            waits,
            literal,
            pictures: attached
                .pictures
                .iter()
                .map(|picture| base64(&picture.bytes))
                .collect(),
            files: attached
                .files
                .iter()
                .map(|file| ChatSentFile {
                    name: file.name.clone(),
                    data: base64(&file.bytes),
                })
                .collect(),
        };
        serde_json::to_vec(&message).unwrap_or_default()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChatSentFile {
    pub name: String,
    pub data: String,
}
