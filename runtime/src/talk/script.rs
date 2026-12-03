use std::collections::VecDeque;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Heard {
    pub(crate) heard: String,
    pub(crate) cut_off: Option<String>,
}

#[derive(Debug, Default, Clone)]
pub(super) struct Script {
    lines: Vec<Line>,
}

#[derive(Debug, Clone)]
struct Line {
    id: u64,
    written: String,
    said: String,
    played: bool,
}

impl Script {
    pub(super) fn add(&mut self, id: u64, written: &str, said: &str) {
        self.lines.push(Line {
            id,
            written: written.trim().to_owned(),
            said: said.trim().to_owned(),
            played: false,
        });
    }

    pub(super) fn again(&mut self) -> VecDeque<(u64, String)> {
        for line in &mut self.lines {
            line.played = false;
        }
        self.lines
            .iter()
            .map(|line| (line.id, line.said.clone()))
            .collect()
    }

    pub(super) fn played(&mut self, id: u64) {
        if let Some(line) = self.lines.iter_mut().find(|line| line.id == id) {
            line.played = true;
        }
    }

    pub(super) fn remove(&mut self, id: u64) -> bool {
        let before = self.lines.len();
        self.lines.retain(|line| line.id != id);
        self.lines.len() < before
    }

    pub(super) fn holds(&self, id: u64) -> bool {
        self.lines.iter().any(|line| line.id == id)
    }

    pub(super) fn written(&self, id: u64) -> Option<&str> {
        self.line(id).map(|line| line.written.as_str())
    }

    pub(super) fn said(&self, id: u64) -> Option<&str> {
        self.line(id).map(|line| line.said.as_str())
    }

    fn line(&self, id: u64) -> Option<&Line> {
        self.lines.iter().find(|line| line.id == id)
    }

    pub(super) const fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    pub(super) fn heard(&self) -> Heard {
        let played = self.lines.iter().take_while(|line| line.played).count();
        Heard {
            heard: self.lines[..played]
                .iter()
                .map(|line| line.written.as_str())
                .collect::<Vec<_>>()
                .join(" "),
            cut_off: self.lines.get(played).map(|line| line.written.clone()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_person_heard_the_played_sentences_and_was_cut_in_the_next_one() {
        let mut script = Script::default();
        script.add(1, "Two wait.", "Two wait.");
        script.add(2, "It took 3.6 s.", "It took three point six seconds.");
        script.add(3, "One is done.", "One is done.");
        script.played(1);
        assert_eq!(
            script.heard(),
            Heard {
                heard: "Two wait.".to_owned(),
                cut_off: Some("It took 3.6 s.".to_owned()),
            }
        );
        assert!(script.remove(2));
        assert!(!script.remove(2));
        script.played(3);
        assert_eq!(script.heard().cut_off, None);
        assert_eq!(script.heard().heard, "Two wait. One is done.");
    }
}
