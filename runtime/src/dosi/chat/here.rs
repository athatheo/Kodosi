//! What only a computer that runs Dosi does with the conversation.

use super::Chat;
use crate::{
    dosi::{
        DosiBody, DosiItem, DosiQueued, DosiRecord,
        conversation::{self, Asked, Conversation},
        shared::Shared,
    },
    text::Text,
};

impl Chat {
    pub(in crate::dosi) fn computer(&self) -> String {
        self.shared
            .as_ref()
            .map_or_default(|shared| shared.account.computer.clone())
    }

    pub(in crate::dosi) fn device(&self) -> &str {
        &self.device
    }

    pub(in crate::dosi) const fn conversation_mut(&mut self) -> Option<&mut Conversation> {
        self.conversation.as_mut()
    }

    pub(in crate::dosi) fn current(&mut self) -> &mut Conversation {
        match self.conversation {
            Some(ref mut current) => current,
            None => self.begin(),
        }
    }

    /// The server gets a rest after something failed.
    pub(in crate::dosi) fn server_rests(&mut self) -> bool {
        self.shared.as_mut().is_some_and(Shared::rests)
    }

    pub(in crate::dosi) fn pause(&mut self) {
        if let Some(shared) = &mut self.shared {
            shared.pause();
        }
    }

    /// The oldest pending request for this computer and its associated data. Skip requests from
    /// removed devices.
    pub(in crate::dosi) fn asked_here(&self) -> Option<(DosiQueued, Option<String>)> {
        let (item, ask) = self.asks().find(|(_, ask)| {
            ask.state == Asked::Waiting
                && ask.computer.device == self.device
                && self.current_device(&ask.from)
        })?;
        let DosiBody::Person {
            text, attachments, ..
        } = &item.body
        else {
            return None;
        };
        let request = DosiQueued {
            id: item.turn.clone(),
            text: text.clone(),
            from_note: None,
            attachments: attachments.clone(),
            voice: ask.voice,
        };
        Some((request, ask.context.clone()))
    }

    /// Tells the other devices that a turn runs here, or that it is over.
    pub(in crate::dosi) fn append_turn(&mut self, turn: &str, open: bool) {
        if let Some(conversation) = &self.conversation {
            self.append(DosiRecord::Turn {
                conversation: conversation.id.clone(),
                turn: turn.to_owned(),
                open,
                computer: self.computer(),
                at: crate::clock::now_signed_ms(),
            });
        }
    }

    pub(in crate::dosi) fn close_own_questions(&mut self) {
        if !self.ready() {
            return;
        }
        let Some(conversation) = self.conversation.as_mut() else {
            return;
        };
        for item in conversation.close_questions(true) {
            self.out.item(&item);
            self.write(item);
        }
    }

    /// Messages that waited here come back to the person.
    pub(in crate::dosi) fn fail_queued(
        &mut self,
        queued: impl Iterator<Item = DosiQueued>,
        reason: &Text,
    ) {
        let mut failures = Vec::new();
        for message in queued {
            let item = DosiItem {
                at: conversation::time_of(&message.id).unwrap_or_else(crate::clock::now_signed_ms),
                id: message.id.clone(),
                turn: message.id,
                body: DosiBody::Person {
                    text: message.text,
                    from_note: None,
                    attachments: message.attachments,
                },
                computer: None,
            };
            let notice = DosiItem::failure(&item.turn, reason);
            self.current();
            if let Some(current) = &mut self.conversation {
                let failed = self.out.give_back(current, item, notice);
                failures.extend(message.voice.is_none().then_some(failed));
            }
        }
        if let Some(shared) = &mut self.shared {
            shared.outbox.fail(&[], failures);
        }
    }
}
