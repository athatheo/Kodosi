use std::collections::{BTreeSet, HashMap};

use uuid::Uuid;

use crate::dosi::{DosiBody, DosiItem, DosiTone, DosiToolStatus};

const OPTIONS_SAID: usize = 6;
const FAILED: &str = "That did not work. The chat says why.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Reply {
    Text {
        turn: String,
        message: String,
        more: String,
        whole: bool,
    },
    Step {
        turn: String,
        line: String,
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

/// A device that reads Dosi's records again gets each item again.
#[derive(Debug)]
pub(super) struct Answers {
    /// A turn's ID starts with the time of its start.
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
            DosiBody::Text { text, live } => {
                let fed = self.texts.entry(item.id.clone()).or_default();
                let more = text.get(fed.bytes..).unwrap_or_default();
                if !fed.whole && (!more.is_empty() || !*live) {
                    fed.bytes = fed.bytes.max(text.len());
                    fed.whole = !live;
                    replies.push(Reply::Text {
                        turn: turn(),
                        message: item.id.clone(),
                        more: more.to_owned(),
                        whole: !live,
                    });
                }
            }
            DosiBody::Tool {
                status: DosiToolStatus::Running,
                ..
            } => {
                if self.told.insert(item.id.clone())
                    && let Some(line) = item.body.doing()
                {
                    replies.push(Reply::Step { turn: turn(), line });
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
            DosiBody::Person { .. } | DosiBody::Reasoning { .. } | DosiBody::Tool { .. } => {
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
    use crate::dosi::{DosiAction, DosiTarget, DosiTargetKind};

    fn item(id: &str, turn: &str, body: DosiBody) -> DosiItem {
        DosiItem {
            id: id.to_owned(),
            turn: turn.to_owned(),
            at: 1,
            body,
            computer: None,
        }
    }

    fn text(id: &str, turn: &str, text: &str, live: bool) -> DosiItem {
        item(
            id,
            turn,
            DosiBody::Text {
                text: text.to_owned(),
                live,
            },
        )
    }

    fn later() -> String {
        Uuid::now_v7().to_string()
    }

    #[test]
    fn the_voice_gets_each_word_of_a_text_once_and_learns_when_the_text_is_whole() {
        let before = later();
        let mut answers = Answers::default();
        let turn = later();
        assert_eq!(
            answers.item(&text("old", &before, "An old answer.", false)),
            []
        );
        assert_eq!(
            answers.item(&text("a", &turn, "Two need", true)),
            [Reply::Text {
                turn: turn.clone(),
                message: "a".to_owned(),
                more: "Two need".to_owned(),
                whole: false,
            }]
        );
        assert_eq!(answers.item(&text("a", &turn, "Two need", true)), []);
        assert_eq!(
            answers.item(&text("a", &turn, "Two need you.", false)),
            [Reply::Text {
                turn: turn.clone(),
                message: "a".to_owned(),
                more: " you.".to_owned(),
                whole: true,
            }]
        );
        assert_eq!(answers.item(&text("a", &turn, "Two need you.", false)), []);
        assert_eq!(answers.settle(|_| true), []);
        assert_eq!(
            answers.settle(|_| false),
            [Reply::Ended { turn: turn.clone() }]
        );
        assert_eq!(answers.settle(|_| false), []);
        assert_eq!(
            answers.item(&text("b", &turn, "A late copy.", false)),
            [],
            "the turn ended"
        );
    }

    #[test]
    fn a_turn_that_the_talk_asked_for_ends_also_when_it_says_nothing() {
        let mut answers = Answers::default();
        let turn = later();
        answers.expect(&turn);
        assert_eq!(answers.settle(|waits| waits == turn), []);
        assert_eq!(answers.settle(|_| false), [Reply::Ended { turn }]);
    }

    #[test]
    fn the_line_of_a_step_names_no_path_no_address_and_no_command() {
        let doing = |action, kind, value: &str| {
            DosiBody::Tool {
                action,
                target: Some(DosiTarget {
                    kind,
                    value: value.to_owned(),
                }),
                text: None,
                status: DosiToolStatus::Running,
                output: None,
            }
            .doing()
            .unwrap()
        };
        let file = "/Users/ana/.kodosi/dosi/notes/people.md";
        for (action, kind, value, line) in [
            (
                DosiAction::Read,
                DosiTargetKind::File,
                file,
                "Reading a file.",
            ),
            (
                DosiAction::Edit,
                DosiTargetKind::File,
                file,
                "Changing a file.",
            ),
            (
                DosiAction::Fetch,
                DosiTargetKind::Url,
                "https://example.test/a?b=1",
                "Reading a web page.",
            ),
            (
                DosiAction::Run,
                DosiTargetKind::Command,
                "git -C ~/Repos/api status",
                "Running a command.",
            ),
            (
                DosiAction::Look,
                DosiTargetKind::Agent,
                "",
                "Looking at your agents.",
            ),
            (DosiAction::Read, DosiTargetKind::Terminal, "", "Reading."),
            (
                DosiAction::Start,
                DosiTargetKind::Agent,
                "codex",
                "Starting the agent codex.",
            ),
        ] {
            assert_eq!(doing(action, kind, value), line);
        }
    }

    #[test]
    fn a_step_says_what_dosi_does_and_a_question_says_its_options() {
        let mut answers = Answers::default();
        let turn = later();
        let step = item(
            "s",
            &turn,
            DosiBody::Tool {
                action: DosiAction::Read,
                target: Some(DosiTarget {
                    kind: DosiTargetKind::Terminal,
                    value: "api".to_owned(),
                }),
                text: None,
                status: DosiToolStatus::Running,
                output: None,
            },
        );
        assert_eq!(
            answers.item(&step),
            [Reply::Step {
                turn: turn.clone(),
                line: "Reading the session api.".to_owned(),
            }]
        );
        assert_eq!(answers.item(&step), []);
        let question = |answer: Option<Vec<String>>| {
            item(
                "q",
                &turn,
                DosiBody::Question {
                    question: "Which session".to_owned(),
                    options: vec!["api".to_owned(), "web".to_owned(), "both".to_owned()],
                    keys: Vec::new(),
                    multiple: false,
                    terminal: None,
                    answer,
                },
            )
        };
        assert_eq!(
            answers.item(&question(None)),
            [Reply::Question {
                turn: turn.clone(),
                text: "Which session. api, web, or both.".to_owned(),
            }]
        );
        let asked = answers.asked().unwrap();
        assert_eq!(chosen("the web one please", &asked.options), Some("web"));
        assert_eq!(chosen("api and web", &asked.options), None);
        assert_eq!(chosen("neither", &asked.options), None);
        answers.item(&question(Some(vec!["web".to_owned()])));
        assert_eq!(answers.asked(), None);
    }
}
