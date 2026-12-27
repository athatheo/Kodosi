//! What the task of a session learns about the program in front, and what it tells its host and
//! its viewers. Both keep the one record of the session right.

use std::path::PathBuf;

use ghostty_vt::ContextSignal;

use super::task::Task;
use crate::{
    agents::{Agent, SessionFace},
    network::PublishedFrame,
    terminal::{SessionView, status::ProgramStatusRecords, title::titles_look_same},
};

impl Task {
    pub(super) fn at_prompt(&self, program: Option<&str>) -> bool {
        program.is_none() && self.pty.foreground_is_child()
    }

    pub(super) fn live_program(&self) -> Option<String> {
        self.program
            .named(&self.pty, self.pty.foreground_process_group())
    }

    pub(super) fn tell_status(&mut self) {
        let status = self.program.status();
        self.record.tell(|record| &mut record.status, status);
    }

    pub(super) fn tell_context(&mut self) {
        let context = self.program.context();
        self.record.tell(|record| &mut record.context, context);
    }

    /// Takes over what the program of this process group says about itself.
    pub(super) fn hear_status(
        &mut self,
        group: Option<u32>,
        hear: impl FnOnce(&mut ProgramStatusRecords),
    ) {
        self.check_reporter(group);
        self.program.hear(group, hear);
        self.tell_status();
        if self.program.works_again() {
            self.record.set_stopped(false);
        }
    }

    pub(super) fn hear_context(&mut self, group: Option<u32>, signal: ContextSignal) {
        self.program.hear_context(group, signal);
        self.tell_context();
    }

    /// The program cleared its screen, and starts to tell about itself from the beginning.
    pub(super) fn hear_reset(&mut self) {
        self.typing.forget_message();
        self.program.starts_over();
        self.tell_status();
    }

    /// Lets go of what a program said that is not in front any more.
    fn check_reporter(&mut self, group: Option<u32>) {
        if self.program.loses_reporter(group) {
            self.typing.change_hands();
            self.record.set_stopped(false);
        }
    }

    /// Offers to let a stopped agent go on, until it works again or somebody uses the session.
    pub(super) fn offer_continue(&mut self) {
        self.program.stopped();
        self.record.set_stopped(true);
    }

    pub(super) fn observe_directory(&mut self) {
        if let Some(path) = self.pty.working_directory()
            && self.program.moved_to(&path)
        {
            self.set_working_directory(path);
        }
    }

    /// Ask the system for the folder and program in front.
    pub(super) fn observe_foreground(&mut self) {
        self.observe_directory();
        let group = self.pty.foreground_process_group();
        self.check_reporter(group);
        self.see_program(group);
        if self.pty.foreground_is_child()
            && let Some(shell) = group
        {
            self.program.shell_in_front(shell);
        }
    }

    /// An agent may ask something on its screen while it says that it rests.
    pub(super) async fn see_question(&mut self) {
        if !self.screen.has_news() {
            return;
        }
        let agent = self.record.read().program.as_deref().and_then(Agent::named);
        let question = match agent.filter(|_| self.program.says_it_rests()) {
            Some(agent) => self.shown_question(agent).await,
            None => None,
        };
        self.program.asks_on_screen(question);
        self.tell_status();
    }

    pub(super) fn see_program(&mut self, group: Option<u32>) {
        let program = self.program.named(&self.pty, group);
        let prompt = self.at_prompt(program.as_deref());
        let before = self.record.runs(program);
        if before.as_deref().is_some_and(crate::agents::is_agent_name) {
            self.typing.change_hands();
        }
        self.record.set_prompt(prompt);
    }

    pub(super) fn set_working_directory(&mut self, path: PathBuf) {
        if self.record.moved_to(&path) {
            self.beside.canvas.moved_to(path);
        }
    }

    fn connected_users(&self) -> Vec<String> {
        self.viewers
            .users()
            .chain(
                self.viewers
                    .owner()
                    .filter(|_| self.screen.views().has_active()),
            )
            .cloned()
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .take(crate::limits::TERMINAL_VIEWERS_MOST)
            .collect()
    }

    pub(super) fn tell_presence(&mut self) {
        self.viewers.prune();
        let users = self.connected_users();
        self.record
            .tell(|record| &mut record.connected_users, users);
    }

    pub(super) async fn follow_look(&mut self) {
        let look = *self.host_look.borrow();
        if look == self.record.read().look {
            return;
        }
        match self
            .screen
            .ask(move |terminal| terminal.change_look(look))
            .await
        {
            Ok(report) => {
                self.record.tell(|record| &mut record.look, look);
                self.typing.reply(report);
            }
            Err(error) => {
                tracing::debug!(id = %self.id, %error, "the terminal takes its new look at a later upkeep");
            }
        }
    }

    pub(super) fn face(&self) -> Option<SessionFace> {
        let face = self.linked.agent.borrow().as_ref()?.face;
        Some(if face == SessionFace::Chat && self.program.signs_in() {
            SessionFace::Terminal
        } else {
            face
        })
    }

    fn tell_chat(&mut self) {
        let face = self.face();
        self.record.tell(|record| &mut record.face, face);
        let (helpers, runs) = self
            .linked
            .agent
            .borrow()
            .as_ref()
            .map_or((0, None), |agent| (agent.helpers, agent.runs.clone()));
        self.record.tell(|record| &mut record.helpers, helpers);
        if self.linked.runs != runs {
            if let Some(runs) = &runs {
                self.record.ran(runs);
            }
            self.linked.runs = runs;
        }
    }

    fn tell_canvas(&mut self) {
        if std::mem::take(&mut self.beside.due) {
            let canvas = self.beside.canvas.current().map(Box::new);
            self.record.tell(|record| &mut record.canvas, canvas);
        }
    }

    /// Brings the record up to date, and the viewers with it.
    pub(super) fn report(&mut self) {
        self.tell_presence();
        self.tell_status();
        self.tell_context();
        self.tell_canvas();
        self.tell_chat();
        let changes = *self.beside.window.borrow();
        self.record
            .tell(|record| &mut record.window_changes, changes);
        let available = self.beside.screen.borrow().is_available();
        self.record
            .tell(|record| &mut record.screen_available, available);
        let title = self.program.title();
        if !titles_look_same(
            title.map(String::as_str),
            self.record.read().title.as_deref(),
        ) {
            self.record.tell(|record| &mut record.title, title.cloned());
        }
        self.publish();
    }

    /// Sends the record to the viewers when it changed, with the program that is in front now.
    fn publish(&mut self) {
        if self.record.has_news() {
            self.see_program(self.pty.foreground_process_group());
            let record = self.record.take_news();
            self.screen.publish(PublishedFrame::Metadata(record));
        }
    }

    /// Sends a new face or canvas view at once. Everything else waits for the next upkeep.
    pub(super) fn publish_view(&mut self) {
        let view = SessionView::new(self.face(), Some(&self.beside.state.borrow()));
        if view != self.record.read().view() {
            self.tell_canvas();
            self.tell_chat();
            self.publish();
        }
    }
}
