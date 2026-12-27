//! What leaves a long chat.

use std::ops::Range;

use super::{Chat, ChatBody, ChatItem, ChatNote, News, ToolDetail, ToolKind, ToolState};
use crate::text::Text;

/// The room of a chat, for words and steps together. Words can take all of it but the last steps.
const MOST_ITEMS: usize = 8192;
/// Steps are rarely read again, and they are most of what a phone loads when it opens a chat.
const MOST_STEPS: usize = 1024;
const RECENT_STEPS: usize = 40;
/// Keep separate budgets for conversation text and step previews. Charge previews only to their own budget.
const MOST_BYTES: usize = 8 * 1024 * 1024;
/// So many leave together, because every row behind one that leaves moves and goes to each viewer
/// again.
const AT_ONCE: usize = 128;
const FEWEST_STEPS: usize = RECENT_STEPS + AT_ONCE;

/// What leaves first among the steps.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Rank {
    Step,
    Preview,
    Highlight,
}

fn size(text: &Text) -> usize {
    text.to_string().len()
}

impl ChatBody {
    fn step(&self) -> Option<Rank> {
        Some(match self {
            Self::Reasoning { live: false, .. } => Rank::Step,
            Self::Reasoning { .. } | Self::CanvasFile { .. } => Rank::Highlight,
            Self::Tool { tool } => match &tool.detail {
                Some(ToolDetail::Plan { .. }) => return None,
                Some(ToolDetail::Agent { children, .. })
                    if children.iter().any(|child| child.state != ToolState::Done) =>
                {
                    Rank::Highlight
                }
                _ if tool.state != ToolState::Done || tool.kind == ToolKind::Question => {
                    Rank::Highlight
                }
                _ if !tool.pictures.is_empty() => Rank::Preview,
                _ => Rank::Step,
            },
            _ => return None,
        })
    }

    fn preview_bytes(&self) -> usize {
        match self {
            Self::Person { text, .. }
            | Self::Text { text, .. }
            | Self::Reasoning { text, .. }
            | Self::Pictures { text, .. }
            | Self::Note {
                note: ChatNote::Recap { text } | ChatNote::Failed { text, .. },
            } => text.len(),
            Self::Sources { sources } => sources.iter().map(|s| s.label.len() + s.url.len()).sum(),
            Self::Tool { tool } => match &tool.detail {
                Some(ToolDetail::Command {
                    command, output, ..
                }) => command.len() + output.len(),
                Some(ToolDetail::Plan { text } | ToolDetail::Output { text }) => text.len(),
                Some(ToolDetail::Mcp {
                    input,
                    output,
                    error,
                    ..
                }) => input.len() + output.len() + error.len(),
                Some(ToolDetail::Change { files }) => files
                    .iter()
                    .map(|file| {
                        file.path.len()
                            + file.lines.iter().map(|line| line.text.len()).sum::<usize>()
                    })
                    .sum(),
                Some(ToolDetail::Agent { said, children, .. }) => {
                    said.len() + children.iter().map(|child| child.text.len()).sum::<usize>()
                }
                Some(ToolDetail::Question { questions, answers }) => {
                    let choices = questions.iter().map(|q| {
                        q.question.len()
                            + q.options
                                .iter()
                                .map(|option| size(&option.label) + option.description.len())
                                .sum::<usize>()
                    });
                    choices.chain(answers.iter().map(size)).sum()
                }
                None => 0,
            },
            _ => 0,
        }
    }

    // A completed tool can keep its identity, target, outcome and changed paths
    // without holding the full output. Leave running commands intact.
    fn release_preview(&mut self) -> usize {
        let Self::Tool { tool } = self else { return 0 };
        if tool.state != ToolState::Done {
            return 0;
        }
        match &mut tool.detail {
            Some(ToolDetail::Command { output, .. } | ToolDetail::Output { text: output }) => {
                std::mem::take(output).len()
            }
            Some(ToolDetail::Change { files }) => files
                .iter_mut()
                .map(|file| {
                    std::mem::take(&mut file.lines)
                        .into_iter()
                        .map(|line| line.text.len())
                        .sum::<usize>()
                })
                .sum(),
            Some(ToolDetail::Mcp { input, output, .. }) => {
                std::mem::take(input).len() + std::mem::take(output).len()
            }
            _ => 0,
        }
    }
}

/// An item with the sources that belong to it. They stay or leave together.
struct Group {
    places: Range<usize>,
    step: Option<Rank>,
    bytes: usize,
}

fn groups(items: &[ChatItem]) -> Vec<Group> {
    let mut end = 0;
    items
        .chunk_by(|_, item| matches!(item.body, ChatBody::Sources { .. }))
        .map(|group| {
            let start = end;
            end += group.len();
            Group {
                places: start..end,
                step: group[0].body.step(),
                bytes: group.iter().map(|item| item.body.preview_bytes()).sum(),
            }
        })
        .collect()
}

#[derive(Default)]
struct Usage {
    count: usize,
    bytes: usize,
}

impl Usage {
    fn of(groups: &[Group], steps: bool) -> Self {
        let mut usage = Self::default();
        for group in groups.iter().filter(|group| group.step.is_some() == steps) {
            usage.count += 1;
            usage.bytes += group.bytes;
        }
        usage
    }

    fn over(&self, most: usize) -> bool {
        self.count > most || self.bytes > MOST_BYTES
    }

    /// How many stay when there is room for so many.
    const fn stay(&self, most: usize) -> usize {
        if self.count > most {
            most - AT_ONCE
        } else {
            most
        }
    }

    fn drop(&mut self, group: Group, gone: &mut Vec<usize>) {
        self.count -= 1;
        self.bytes -= group.bytes;
        gone.extend(group.places);
    }
}

impl Chat {
    /// Steps leave first, the oldest ones first. A word leaves only when words alone fill the chat.
    pub(in crate::chat::host) fn trim(&mut self) {
        let groups = groups(&self.items);
        let mut steps = Usage::of(&groups, true);
        let mut dialogue = Usage::of(&groups, false);
        let mut gone = Vec::new();
        // Words leave with everything before them, also with the steps.
        let mut groups = groups.into_iter();
        let most = dialogue.stay(MOST_ITEMS - FEWEST_STEPS);
        while dialogue.over(most)
            && let Some(group) = groups.next()
        {
            self.dialogue_full = true;
            let usage = match group.step {
                Some(_) => &mut steps,
                None => &mut dialogue,
            };
            usage.drop(group, &mut gone);
        }
        let most = steps.stay((MOST_ITEMS - dialogue.count).clamp(FEWEST_STEPS, MOST_STEPS));
        if steps.over(most) {
            let mut rest = groups
                .filter(|group| group.step.is_some())
                .collect::<Vec<_>>();
            let recent = rest.len().saturating_sub(RECENT_STEPS);
            rest[..recent].sort_by_key(|group| group.step);
            rest[recent..].sort_by_key(|group| group.step);
            // A count limit requires whole rows. For a byte limit, discard optional
            // payloads first. Keep reads whose removal would free no bytes.
            for group in rest.drain(..steps.count.saturating_sub(most)) {
                steps.drop(group, &mut gone);
            }
            for group in &mut rest {
                if !steps.over(most) {
                    break;
                }
                let item = &mut self.items[group.places.start];
                let freed = item.body.release_preview();
                if freed > 0 {
                    steps.bytes -= freed;
                    group.bytes -= freed;
                    let id = item.id.clone();
                    self.changed(&id);
                }
            }
            for group in rest {
                if steps.over(most) && group.bytes > 0 {
                    steps.drop(group, &mut gone);
                }
            }
        }
        gone.sort_unstable();
        self.drop_items(&gone);
    }

    /// Removes the items at these places, which are in order.
    pub(super) fn drop_items(&mut self, places: &[usize]) {
        for (start, _) in &mut self.gaps {
            *start -= places.partition_point(|place| *place < *start);
        }
        let mut index = 0;
        let mut places = places.iter().peekable();
        self.items.retain(|item| {
            let goes = places.next_if(|place| **place == index).is_some();
            index += 1;
            if goes && !matches!(self.news.remove(&item.id), Some(News::New)) {
                self.gone.push(item.id.clone());
            }
            !goes
        });
    }
}
