use std::collections::{BTreeSet, HashMap};

use uuid::Uuid;

use crate::dosi::{DosiBody, DosiItem, DosiTone, DosiToolStatus};
use crate::speech::Emotion;

const OPTIONS_SAID: usize = 6;
const FAILED: &str = "That did not work. The chat says why.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Reply {
    Text {
        turn: String,
        message: String,
        more: String,
        emotion: Option<Emotion>,
        whole: bool,
    },
    Step {
        turn: String,
        id: String,
        line: String,
    },
    StepEnded {
        id: String,
    },
    Question {
        turn: String,
        text: String,
    },
    Stopped {
        turn: String,
    },
    Ended {
        turn: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Asked {
    pub(super) item: String,
    pub(super) options: Vec<String>,
    turn: String,
}

#[derive(Debug, Default, Clone, Copy)]
struct Fed {
    bytes: usize,
    whole: bool,
}

#[derive(Debug)]
pub(super) struct Answers {
    since: String,
    texts: HashMap<String, Fed>,
    told: BTreeSet<String>,
    turns: BTreeSet<String>,
    ended: BTreeSet<String>,
    asked: Option<Asked>,
}

impl Default for Answers {
    fn default() -> Self {
        Self {
            since: Uuid::now_v7().to_string(),
            texts: HashMap::new(),
            told: BTreeSet::new(),
            turns: BTreeSet::new(),
            ended: BTreeSet::new(),
            asked: None,
        }
    }
}

impl Answers {
    pub(super) fn expect(&mut self, turn: &str) {
        self.turns.insert(turn.to_owned());
    }

    pub(super) const fn asked(&self) -> Option<&Asked> {
        self.asked.as_ref()
    }

    pub(super) fn item(&mut self, item: &DosiItem) -> Vec<Reply> {
        if item.turn.as_str() < self.since.as_str() || self.ended.contains(&item.turn) {
            return Vec::new();
        }
        let turn = || item.turn.clone();
        let mut replies = Vec::new();
        match &item.body {
            DosiBody::Text {
                text,
                live,
                emotion,
            } => {
                let fed = self.texts.entry(item.id.clone()).or_default();
                if fed.bytes == 0 && text.trim().is_empty() {
                    return replies;
                }
                let more = text.get(fed.bytes..).unwrap_or_default();
                if !fed.whole && (!more.is_empty() || !*live) {
                    fed.bytes = fed.bytes.max(text.len());
                    fed.whole = !live;
                    replies.push(Reply::Text {
                        turn: turn(),
                        message: item.id.clone(),
                        more: more.to_owned(),
                        emotion: *emotion,
                        whole: !live,
                    });
                }
            }
            DosiBody::Tool { status, .. } => {
                let first = self.told.insert(item.id.clone());
                if *status != DosiToolStatus::Running {
                    if !first {
                        replies.push(Reply::StepEnded {
                            id: item.id.clone(),
                        });
                    }
                    return replies;
                }
                if first && let Some(line) = item.body.doing() {
                    replies.push(Reply::Step {
                        turn: turn(),
                        id: item.id.clone(),
                        line,
                    });
                }
            }
            DosiBody::Question {
                question,
                options,
                answer: None,
                ..
            } => {
                if self.told.insert(item.id.clone()) {
                    self.asked = Some(Asked {
                        item: item.id.clone(),
                        options: options.clone(),
                        turn: turn(),
                    });
                    replies.push(Reply::Question {
                        turn: turn(),
                        text: question_aloud(question, options),
                    });
                }
            }
            DosiBody::Question {
                answer: Some(_), ..
            } => {
                if self
                    .asked
                    .as_ref()
                    .is_some_and(|asked| asked.item == item.id)
                {
                    self.asked = None;
                }
            }
            DosiBody::Notice { tone, .. } => {
                let reply = match tone {
                    DosiTone::Stopped => Some(Reply::Stopped { turn: turn() }),
                    DosiTone::Failed | DosiTone::SignIn => Some(Reply::Text {
                        turn: turn(),
                        message: item.id.clone(),
                        more: FAILED.to_owned(),
                        emotion: None,
                        whole: true,
                    }),
                    DosiTone::Fresh => None,
                };
                if let Some(reply) = reply
                    && self.told.insert(item.id.clone())
                {
                    replies.push(reply);
                }
            }
            DosiBody::Person { .. } | DosiBody::Reasoning { .. } => {
                return replies;
            }
        }
        if !replies.is_empty() {
            self.turns.insert(item.turn.clone());
        }
        replies
    }

    pub(super) fn settle(&mut self, unfinished: impl Fn(&str) -> bool) -> Vec<Reply> {
        let ended: Vec<String> = self
            .turns
            .iter()
            .filter(|turn| !unfinished(turn))
            .cloned()
            .collect();
        for turn in &ended {
            self.turns.remove(turn);
            self.ended.insert(turn.clone());
            if self.asked.as_ref().is_some_and(|asked| asked.turn == *turn) {
                self.asked = None;
            }
        }
        ended
            .into_iter()
            .map(|turn| Reply::Ended { turn })
            .collect()
    }
}

fn question_aloud(question: &str, options: &[String]) -> String {
    let options = &options[..options.len().min(OPTIONS_SAID)];
    let choices = match options {
        [] => return question.to_owned(),
        [only] => only.clone(),
        [first @ .., last] => format!("{}, or {last}", first.join(", ")),
    };
    let question = question.trim_end();
    let ends = question.ends_with(['.', '?', '!', ':']);
    format!("{question}{} {choices}.", if ends { "" } else { "." })
}

pub(super) fn chosen<'a>(words: &str, options: &'a [String]) -> Option<&'a str> {
    let said = super::judge::words(words);
    let mut named = options.iter().filter(|option| {
        let option = super::judge::words(option);
        !option.is_empty()
            && said
                .windows(option.len())
                .any(|window| window == option.as_slice())
    });
    let first = named.next()?;
    named.next().is_none().then_some(first.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dosi::DosiAction;

    #[test]
    fn a_replayed_search_cannot_restart_the_announcement_or_read_the_query_aloud() {
        for result in [DosiToolStatus::Done, DosiToolStatus::Failed] {
            let mut answers = Answers::default();
            let turn = Uuid::now_v7().to_string();
            let search = |status| DosiItem {
                id: "search".into(),
                turn: turn.clone(),
                at: 0,
                body: DosiBody::Tool {
                    action: DosiAction::Search,
                    target: None,
                    text: Some("private query".into()),
                    status,
                    output: None,
                },
                computer: None,
            };
            let running = search(DosiToolStatus::Running);
            assert!(matches!(&answers.item(&running)[..],
                [Reply::Step { line, .. }] if !line.contains("private query")));
            assert!(answers.item(&running).is_empty());
            assert!(matches!(
                &answers.item(&search(result))[..],
                [Reply::StepEnded { .. }]
            ));
            assert!(answers.item(&running).is_empty());
            assert!(
                answers
                    .settle(|_| false)
                    .iter()
                    .any(|r| matches!(r, Reply::Ended { .. }))
            );
        }
    }
}
