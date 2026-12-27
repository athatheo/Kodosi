//! What the agent writes in a turn, as items of the conversation.

use std::{collections::HashMap, time::Instant};

use super::expression::Cues;
use crate::{
    deeds::{Deed, DeedTarget},
    dosi::{
        DosiBody, DosiItem, DosiTarget, DosiToolStatus, DosiVoice,
        conversation::{Conversation, MAX_TEXT_BYTES, append_clipped, clip},
        live,
        receipt::{Receipt, Shown, on_canvas},
    },
};

const MAX_OUTPUT_BYTES: usize = 4 * 1024;

/// The pieces that the agent still writes, by the names that it gives them.
pub(in crate::dosi) struct Writing {
    turn: String,
    voice: Option<DosiVoice>,
    /// A withdrawn name remains here without a block so even a late first delta is ignored.
    blocks: HashMap<String, Option<Block>>,
    tools: HashMap<String, String>,
}

/// A text or a thought.
struct Block {
    item: String,
    clipped: bool,
    visible: bool,
    /// When its first piece came.
    began: Option<Instant>,
    /// Words for this voice can hold cues, which nobody reads.
    cues: Option<Cues>,
}

impl Block {
    fn append(&mut self, body: &mut DosiBody, more: &str, done: bool) {
        self.clipped = match (body, &mut self.cues) {
            (DosiBody::Text { text, emotion, .. }, Some(cues)) => {
                cues.append(text, emotion, more, !done)
            }
            (DosiBody::Text { text, .. } | DosiBody::Reasoning { text, .. }, _) => {
                append_clipped(text, more, MAX_TEXT_BYTES)
            }
            _ => return,
        };
    }
}

const fn empty(thought: bool) -> DosiBody {
    if thought {
        DosiBody::Reasoning {
            text: String::new(),
            live: true,
            seconds: None,
        }
    } else {
        DosiBody::Text {
            text: String::new(),
            live: true,
            emotion: None,
        }
    }
}

fn step(receipt: Receipt, status: DosiToolStatus) -> DosiBody {
    DosiBody::Tool {
        action: receipt.action,
        target: receipt.target,
        text: receipt.text,
        status,
        output: None,
        words: None,
    }
}

impl Writing {
    pub(in crate::dosi) fn new(turn: String, voice: Option<DosiVoice>) -> Self {
        Self {
            turn,
            voice,
            blocks: HashMap::new(),
            tools: HashMap::new(),
        }
    }

    pub(in crate::dosi) fn turn(&self) -> &str {
        &self.turn
    }

    pub(in crate::dosi) fn push(&self, chat: &mut Conversation, body: DosiBody) -> DosiItem {
        chat.push(self.turn.clone(), body)
    }

    /// Returns the ID and whether these are the first visible words, after stripping voice cues.
    pub(in crate::dosi) fn words(
        &mut self,
        chat: &mut Conversation,
        name: &str,
        words: &str,
        thought: bool,
        done: bool,
    ) -> Option<(&str, bool)> {
        if !self.blocks.contains_key(name) {
            self.blocks.insert(
                name.to_owned(),
                Some(Block {
                    item: chat.push(self.turn.clone(), empty(thought)).id,
                    clipped: false,
                    visible: false,
                    began: (!done).then(Instant::now),
                    cues: (self.voice == Some(DosiVoice::Soniox)).then(Cues::default),
                }),
            );
        }
        let block = self.blocks.get_mut(name)?.as_mut()?;
        let body = &mut chat.item_mut(&block.item)?.body;
        if !live::unfinished(body) || (block.clipped && !done) {
            return None;
        }
        if done && !words.is_empty() {
            *body = empty(thought);
            block.clipped = false;
            block.cues = block.cues.as_ref().map(|_| Cues::default());
        }
        block.append(body, words, done);
        let blank = match body {
            DosiBody::Text { text, live, .. } => {
                *live = !done;
                text.trim().is_empty()
            }
            DosiBody::Reasoning {
                text,
                live,
                seconds,
            } => {
                *live = !done;
                let took = block.began.filter(|_| done).map(|began| began.elapsed());
                *seconds = took.map(|took| u32::try_from(took.as_secs()).unwrap_or(u32::MAX));
                !done && text.trim().is_empty()
            }
            _ => return None,
        };
        if blank {
            if done {
                chat.remove(&block.item);
            }
            return None;
        }
        let first = !block.visible;
        block.visible = true;
        Some((&block.item, first))
    }

    pub(in crate::dosi) fn retract(
        &mut self,
        chat: &mut Conversation,
        name: &str,
    ) -> Option<String> {
        let block = self.blocks.insert(name.to_owned(), None)??;
        if let Some(item) = chat.item(&block.item) {
            if !live::unfinished(&item.body) {
                return None;
            }
            chat.remove(&block.item);
        }
        block.visible.then_some(block.item)
    }

    pub(in crate::dosi) fn tool_start(
        &mut self,
        chat: &mut Conversation,
        id: String,
        shown: Shown,
    ) -> Option<DosiItem> {
        let Shown::Receipt(receipt) = shown else {
            self.tools.remove(&id);
            return None;
        };
        let item = self.push(chat, step(receipt, DosiToolStatus::Running));
        self.tools.insert(id, item.id.clone());
        Some(item)
    }

    /// The canvas shows this file for the agent. It goes with the step that runs to show it, or else it is a step
    /// of its own.
    pub(in crate::dosi) fn showed(
        &self,
        chat: &mut Conversation,
        key: String,
        name: &str,
    ) -> Option<DosiItem> {
        let shown = on_canvas(DeedTarget::File, name, &key);
        for id in self.tools.values() {
            if let Some(item) = chat.item_mut(id)
                && let DosiBody::Tool {
                    action: Deed::Show,
                    target:
                        Some(
                            target @ DosiTarget {
                                kind: DeedTarget::File,
                                canvas: None,
                                ..
                            },
                        ),
                    ..
                } = &mut item.body
            {
                target.canvas = shown.target.and_then(|shown| shown.canvas);
                return None;
            }
        }
        Some(self.push(chat, step(shown, DosiToolStatus::Done)))
    }

    pub(in crate::dosi) fn tool_end(
        &mut self,
        chat: &mut Conversation,
        id: &str,
        failed: bool,
        told: &str,
    ) -> Option<DosiItem> {
        let item = chat.item_mut(&self.tools.remove(id)?)?;
        if let DosiBody::Tool { status, output, .. } = &mut item.body {
            *status = if failed {
                DosiToolStatus::Failed
            } else {
                DosiToolStatus::Done
            };
            let told = told.trim();
            *output = (!told.is_empty()).then(|| clip(told, MAX_OUTPUT_BYTES));
        }
        Some(item.clone())
    }

    /// Newest first. The status needs only the latest item.
    pub(super) fn unfinished<'a>(
        &'a self,
        chat: &'a Conversation,
    ) -> impl Iterator<Item = &'a DosiItem> {
        chat.written_here(&self.turn)
            .rev()
            .filter(|item| live::unfinished(&item.body))
            .take(live::MAX_LIVE_ITEMS)
    }

    /// Ends what the agent left open, and returns it.
    pub(in crate::dosi) fn settle(
        mut self,
        chat: &mut Conversation,
        interrupted: bool,
    ) -> Vec<DosiItem> {
        // An agent that stops need not say that a text is over.
        for block in self.blocks.values_mut().flatten() {
            if let Some(item) = chat.item_mut(&block.item)
                && live::unfinished(&item.body)
            {
                block.append(&mut item.body, "", true);
            }
        }
        chat.settle(&self.turn, interrupted)
    }
}
