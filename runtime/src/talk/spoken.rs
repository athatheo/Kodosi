use super::ear::{self, Piece};
use crate::prose::{self, Body, Run};

const FIRST_CLAUSE: usize = 40;
const LIST_MARK_DIGITS: usize = 3;
const SHORT_FORMS: [&str; 22] = [
    "mr.", "mrs.", "ms.", "dr.", "st.", "jr.", "sr.", "inc.", "ltd.", "co.", "ph.d.", "m.d.",
    "u.s.", "u.k.", "u.s.a.", "etc.", "vs.", "i.e.", "e.g.", "a.m.", "p.m.", "fig.",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Line {
    pub(super) written: String,
    pub(super) said: String,
}

#[derive(Debug, Default)]
pub(super) struct Spoken {
    fences: Fences,
    tables: Tables,
    sentences: Sentences,
    said_any: bool,
}

impl Spoken {
    pub(super) fn new(multilingual: bool) -> Self {
        Self {
            sentences: Sentences {
                multilingual,
                ..Sentences::default()
            },
            ..Self::default()
        }
    }

    pub(super) fn feed(&mut self, more: &str) -> Vec<Line> {
        let visible = self.tables.feed(&self.fences.feed(more));
        if visible.is_empty() {
            return Vec::new();
        }
        let mut sentences = self.sentences.feed(&visible);
        if sentences.is_empty() && !self.said_any {
            sentences.extend(self.sentences.first_clause(if self.sentences.multilingual {
                16
            } else {
                FIRST_CLAUSE
            }));
        }
        self.lines(&sentences)
    }

    pub(super) fn settle(&mut self) -> Vec<Line> {
        let sentences = self.sentences.settle();
        self.lines(&sentences)
    }

    pub(super) fn end(&mut self) -> Vec<Line> {
        let tail = self.tables.feed(&self.fences.end());
        let mut sentences = self.sentences.feed(&tail);
        let rest = self.tables.end();
        sentences.extend(self.sentences.feed(&rest));
        sentences.extend(self.sentences.end());
        self.fences = Fences::default();
        self.tables = Tables::default();
        self.lines(&sentences)
    }

    fn lines(&mut self, sentences: &[Sentence]) -> Vec<Line> {
        let lines: Vec<Line> = sentences
            .iter()
            .filter_map(|sentence| line(sentence, self.sentences.multilingual))
            .collect();
        self.said_any |= !lines.is_empty();
        lines
    }
}

fn line(sentence: &Sentence, multilingual: bool) -> Option<Line> {
    let runs: Vec<Run> = if sentence.starts_line {
        let mut runs = Vec::new();
        for block in prose::blocks(&sentence.text, None, &[]) {
            if let Body::Text { runs: words } | Body::Heading { runs: words, .. } = block.body {
                if !runs.is_empty() {
                    runs.push(Run {
                        text: " ".to_owned(),
                        ..Run::default()
                    });
                }
                runs.extend(words);
            }
        }
        runs
    } else {
        prose::inline(&sentence.text, &[])
    };
    let written = runs
        .iter()
        .map(|run| run.text.as_str())
        .collect::<String>()
        .split_whitespace()
        .map(|word| word.replace(char::is_control, ""))
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let pieces: Vec<Piece<'_>> = runs
        .iter()
        .map(|run| Piece {
            text: &run.text,
            code: run.code,
        })
        .collect();
    let said = if multilingual {
        written.clone()
    } else {
        ear::say(&pieces)
    };
    said.chars()
        .any(char::is_alphanumeric)
        .then_some(Line { written, said })
}

#[derive(Debug, Default)]
struct Fences {
    inside: bool,
    backticks: usize,
}

impl Fences {
    fn feed(&mut self, more: &str) -> String {
        let mut visible = String::with_capacity(more.len());
        for sign in more.chars() {
            if sign == '`' {
                self.backticks += 1;
                if self.backticks == 3 {
                    self.inside = !self.inside;
                    self.backticks = 0;
                }
                continue;
            }
            self.keep_backticks(&mut visible);
            if !self.inside {
                visible.push(sign);
            }
        }
        visible
    }

    fn end(&mut self) -> String {
        let mut visible = String::new();
        self.keep_backticks(&mut visible);
        visible
    }

    fn keep_backticks(&mut self, visible: &mut String) {
        if !self.inside {
            visible.extend(std::iter::repeat_n('`', self.backticks));
        }
        self.backticks = 0;
    }
}

#[derive(Debug)]
struct Tables {
    line_start: bool,
    indent: String,
    inside: bool,
}

impl Default for Tables {
    fn default() -> Self {
        Self {
            line_start: true,
            indent: String::new(),
            inside: false,
        }
    }
}

impl Tables {
    fn feed(&mut self, more: &str) -> String {
        let mut visible = String::with_capacity(more.len());
        for sign in more.chars() {
            if sign == '\n' {
                if !self.inside {
                    visible.push_str(&self.indent);
                }
                self.indent.clear();
                visible.push('\n');
                self.line_start = true;
                self.inside = false;
                continue;
            }
            if self.line_start {
                if sign == ' ' || sign == '\t' {
                    self.indent.push(sign);
                    continue;
                }
                self.line_start = false;
                if sign == '|' {
                    self.inside = true;
                    self.indent.clear();
                    continue;
                }
                visible.push_str(&self.indent);
                self.indent.clear();
            }
            if !self.inside {
                visible.push(sign);
            }
        }
        visible
    }

    fn end(&mut self) -> String {
        let indent = std::mem::take(&mut self.indent);
        if self.inside { String::new() } else { indent }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Sentence {
    text: String,
    starts_line: bool,
}

#[derive(Debug)]
struct Sentences {
    waiting: String,
    starts_line: bool,
    multilingual: bool,
}

impl Default for Sentences {
    fn default() -> Self {
        Self {
            waiting: String::new(),
            starts_line: true,
            multilingual: false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Boundary {
    Here,
    None,
    Undecided,
}

impl Sentences {
    fn feed(&mut self, text: &str) -> Vec<Sentence> {
        self.waiting.push_str(text);
        self.release(false)
    }

    fn settle(&mut self) -> Vec<Sentence> {
        self.release(true)
    }

    fn end(&mut self) -> Vec<Sentence> {
        let rest = std::mem::take(&mut self.waiting);
        let starts_line = self.starts_line || begins_with_line_break(rest.chars());
        self.starts_line = true;
        let text = rest.trim();
        if text.is_empty() {
            Vec::new()
        } else {
            vec![Sentence {
                text: text.to_owned(),
                starts_line,
            }]
        }
    }

    fn first_clause(&mut self, shortest: usize) -> Option<Sentence> {
        let signs: Vec<char> = self.waiting.chars().collect();
        let at = (shortest..signs.len().saturating_sub(1)).find(|&at| {
            (self.multilingual && signs[at] == '，')
                || signs[at] == ','
                    && signs[at + 1].is_whitespace()
                    && !at
                        .checked_sub(1)
                        .and_then(|before| signs.get(before))
                        .is_some_and(char::is_ascii_digit)
        })?;
        let text: String = signs[..=at].iter().collect();
        let starts_line = self.starts_line || begins_with_line_break(text.chars());
        self.starts_line = false;
        let rest: String = signs[at + 1..].iter().collect();
        rest.trim_start().clone_into(&mut self.waiting);
        Some(Sentence {
            text: text.trim().to_owned(),
            starts_line,
        })
    }

    fn release(&mut self, paused: bool) -> Vec<Sentence> {
        let signs: Vec<char> = self.waiting.chars().collect();
        let mut sentences = Vec::new();
        let (mut start, mut at) = (0, 0);
        while at < signs.len() {
            let sign = signs[at];
            if sign == '\n' && signs[start..at].iter().any(|sign| sign.is_alphanumeric()) {
                let text: String = signs[start..at].iter().collect();
                sentences.push(Sentence {
                    text: text.trim().to_owned(),
                    starts_line: self.starts_line
                        || begins_with_line_break(signs[start..at].iter().copied()),
                });
                self.starts_line = true;
                at += 1;
                while signs.get(at).is_some_and(|sign| sign.is_whitespace()) {
                    at += 1;
                }
                start = at;
                continue;
            }
            let closes_here = self.multilingual
                && matches!(sign, '。' | '！' | '？' | '\u{037e}' | '؟' | '।' | '॥');
            if !closes_here && !matches!(sign, '.' | '!' | '?' | ';') {
                at += 1;
                continue;
            }
            let mut end = at;
            while signs.get(end + 1).is_some_and(|sign| closes(*sign)) {
                end += 1;
            }
            match if closes_here {
                Boundary::Here
            } else {
                boundary_after(signs.get(end + 1..).unwrap_or_default(), self.multilingual)
            } {
                Boundary::Undecided if !paused => break,
                Boundary::None => {
                    at += 1;
                    continue;
                }
                Boundary::Undecided | Boundary::Here => {}
            }
            let segment: String = signs[start..=at].iter().collect();
            if sign == '.'
                && (ends_with_short_form(&segment.to_lowercase()) || is_list_mark(segment.trim()))
            {
                at += 1;
                continue;
            }
            let text: String = signs[start..=end].iter().collect();
            sentences.push(Sentence {
                text: text.trim().to_owned(),
                starts_line: self.starts_line
                    || begins_with_line_break(signs[start..=end].iter().copied()),
            });
            at = end + 1;
            self.starts_line = false;
            while signs.get(at).is_some_and(|sign| sign.is_whitespace()) {
                self.starts_line |= signs[at] == '\n';
                at += 1;
            }
            start = at;
        }
        self.waiting = signs[start..].iter().collect();
        sentences
    }
}

fn boundary_after(rest: &[char], multilingual: bool) -> Boundary {
    let Some(first) = rest.first() else {
        return Boundary::Undecided;
    };
    if !first.is_whitespace() {
        return Boundary::None;
    }
    let mut at = 0;
    while let Some(sign) = rest.get(at) {
        if *sign == '\n' {
            return Boundary::Here;
        }
        if !sign.is_whitespace() {
            break;
        }
        at += 1;
    }
    while rest
        .get(at)
        .is_some_and(|sign| matches!(sign, '*' | '_' | '`' | '[' | '('))
    {
        at += 1;
    }
    let Some(next) = rest.get(at) else {
        return Boundary::Undecided;
    };
    if next.is_uppercase()
        || (multilingual && next.is_alphabetic() && !next.is_lowercase())
        || matches!(next, '"' | '\'' | '\u{201c}' | '\u{2018}')
    {
        return Boundary::Here;
    }
    if !next.is_ascii_digit() {
        return Boundary::None;
    }
    let digits = rest[at..]
        .iter()
        .take_while(|sign| sign.is_ascii_digit())
        .count();
    match (rest.get(at + digits), rest.get(at + digits + 1)) {
        (None, _) | (Some('.'), None) => Boundary::Undecided,
        (Some('.'), Some(after)) if after.is_whitespace() && digits <= LIST_MARK_DIGITS => {
            Boundary::Here
        }
        _ => Boundary::None,
    }
}

fn begins_with_line_break(mut signs: impl Iterator<Item = char>) -> bool {
    signs
        .by_ref()
        .take_while(|sign| sign.is_whitespace())
        .any(|sign| sign == '\n')
}

fn ends_with_short_form(segment: &str) -> bool {
    SHORT_FORMS.iter().any(|short| {
        segment.strip_suffix(short).is_some_and(|before| {
            before
                .chars()
                .next_back()
                .is_none_or(|sign| !sign.is_alphanumeric())
        })
    })
}

const fn closes(sign: char) -> bool {
    matches!(
        sign,
        '*' | '_' | '`' | '"' | '\'' | ')' | ']' | '\u{201d}' | '\u{2019}'
    )
}

fn is_list_mark(segment: &str) -> bool {
    segment.strip_suffix('.').is_some_and(|digits| {
        (1..=LIST_MARK_DIGITS).contains(&digits.len())
            && digits.chars().all(|sign| sign.is_ascii_digit())
    })
}
