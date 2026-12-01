use std::collections::{HashMap, VecDeque};
use std::time::Duration;

use tokio::time::Instant;
use uuid::Uuid;

use crate::agents::AgentSettings;
use crate::terminal::{ProgramState, ProgramStatus};

pub(super) const SPACING: Duration = Duration::from_millis(1500);

#[derive(Debug, Default)]
pub(super) struct AgentChanges {
    waiting: HashMap<Uuid, VecDeque<(String, AgentSettings)>>,
    typing: HashMap<Uuid, AgentSettings>,
    typed: HashMap<Uuid, Instant>,
}

impl AgentChanges {
    /// Moves queued effort-only changes after a new model change, since switching models resets
    /// effort, and drops queued changes of the context window, which belongs to the earlier model.
    pub(super) fn add(&mut self, id: Uuid, lines: Vec<(String, AgentSettings)>) {
        let waiting = self.waiting.entry(id).or_default();
        for (line, part) in lines {
            waiting.retain(|(_, earlier)| {
                let replaced =
                    overlaps(earlier, &part) || (part.model.is_some() && earlier.context.is_some());
                !replaced
            });
            let efforts = if part.model.is_some() {
                let (efforts, rest): (VecDeque<_>, VecDeque<_>) = waiting
                    .drain(..)
                    .partition(|(_, earlier)| earlier.effort.is_some() && earlier.model.is_none());
                *waiting = rest;
                efforts
            } else {
                VecDeque::new()
            };
            waiting.push_back((line, part));
            waiting.extend(efforts);
        }
    }

    pub(super) fn forget(&mut self, id: Uuid) {
        self.waiting.remove(&id);
        self.typing.remove(&id);
        self.typed.remove(&id);
    }

    pub(super) fn pending(&self, id: Uuid) -> Option<AgentSettings> {
        let parts = self.typing.get(&id).into_iter().chain(
            self.waiting
                .get(&id)
                .into_iter()
                .flatten()
                .map(|(_, part)| part),
        );
        let change = parts.fold(AgentSettings::default(), |change, part| AgentSettings {
            model: part.model.clone().or(change.model),
            effort: part.effort.clone().or(change.effort),
            context: part.context.clone().or(change.context),
            permissions: part.permissions.or(change.permissions),
            output: part.output.or(change.output),
            fast: part.fast.or(change.fast),
        });
        (!change.is_empty()).then_some(change)
    }

    pub(super) fn due(&self, now: Instant) -> Vec<Uuid> {
        self.waiting
            .iter()
            .filter(|(id, lines)| {
                !lines.is_empty()
                    && !self.typing.contains_key(*id)
                    && self
                        .typed
                        .get(*id)
                        .is_none_or(|at| now.duration_since(*at) >= SPACING)
            })
            .map(|(id, _)| *id)
            .collect()
    }

    pub(super) fn take(&mut self, id: Uuid) -> Option<(String, AgentSettings)> {
        let next = self.waiting.get_mut(&id)?.pop_front();
        if let Some((_, part)) = &next {
            self.typing.insert(id, part.clone());
        }
        next
    }

    pub(super) fn typed(
        &mut self,
        id: Uuid,
        line: (String, AgentSettings),
        done: bool,
        now: Instant,
    ) {
        if self.typing.remove(&id).is_none() {
            return;
        }
        self.typed.insert(id, now);
        if done {
            if self.waiting.get(&id).is_some_and(VecDeque::is_empty) {
                self.waiting.remove(&id);
            }
        } else if let Some(waiting) = self.waiting.get_mut(&id) {
            if !waiting.iter().any(|(_, later)| overlaps(later, &line.1)) {
                waiting.push_front(line);
            }
        } else {
            self.waiting.insert(id, VecDeque::from([line]));
        }
    }
}

pub(super) fn takes_commands(program: Option<&str>, status: Option<&ProgramStatus>) -> bool {
    program.is_some_and(crate::agents::is_agent_name)
        && status.is_some_and(|status| {
            matches!(
                status.state,
                ProgramState::Idle | ProgramState::Done | ProgramState::Error
            )
        })
}

fn overlaps(earlier: &AgentSettings, later: &AgentSettings) -> bool {
    (earlier.model.is_some() && later.model.is_some())
        || (earlier.effort.is_some() && later.effort.is_some())
        || (earlier.context.is_some() && later.context.is_some())
        || (earlier.permissions.is_some() && later.permissions.is_some())
        || (earlier.output.is_some() && later.output.is_some())
        || (earlier.fast.is_some() && later.fast.is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_model_drops_the_context_window_that_waits_for_the_earlier_one() {
        let change =
            |model: Option<&str>, effort: Option<&str>, context: Option<&str>| AgentSettings {
                model: model.map(str::to_owned),
                effort: effort.map(str::to_owned),
                context: context.map(str::to_owned),
                ..AgentSettings::default()
            };
        let id = Uuid::now_v7();
        let mut changes = AgentChanges::default();
        changes.add(
            id,
            vec![
                (
                    "/model --context=long_context".to_owned(),
                    change(None, None, Some("long_context")),
                ),
                (
                    "/model --effort=high".to_owned(),
                    change(None, Some("high"), None),
                ),
            ],
        );
        changes.add(
            id,
            vec![("/model gpt-6".to_owned(), change(Some("gpt-6"), None, None))],
        );
        assert_eq!(
            changes.pending(id),
            Some(change(Some("gpt-6"), Some("high"), None)),
            "the effort follows the new model, and the window of the earlier one goes"
        );
        assert_eq!(
            changes.take(id).map(|(line, _)| line).as_deref(),
            Some("/model gpt-6")
        );
    }
}
