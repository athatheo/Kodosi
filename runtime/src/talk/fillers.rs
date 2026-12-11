use super::News;

const THINKING: [&str; 3] = ["Let me think.", "Let me see.", "One moment."];

pub(super) const NOT_SENT: &str = "Sorry, that did not reach your computer.";

pub(super) const UNREACHED: [&str; 2] = [
    "I can't reach your computer. I keep trying.",
    "I still can't reach your computer.",
];

pub(super) const IN_THE_CHAT: &str = "The answer is in the chat.";

pub(super) const FAREWELL: &str = "Goodbye.";

pub(super) fn session(name: &str, news: News) -> String {
    match news {
        News::Waits => format!("The session {name} waits for you."),
        News::Done => format!("The session {name} is done."),
        News::Failed => format!("The session {name} failed."),
    }
}

#[derive(Debug, Default)]
pub(super) struct Fillers {
    next: usize,
}

impl Fillers {
    pub(super) const fn take(&mut self) -> &'static str {
        let line = THINKING[self.next % THINKING.len()];
        self.next = self.next.wrapping_add(1);
        line
    }
}
