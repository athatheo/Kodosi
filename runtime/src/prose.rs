//! The blocks of an agent's words, and the runs of a person's words, for every app.
//!
//! An agent writes Markdown, and each app draws it with its own text and layout. What the words
//! are (a heading, an item of a list, a table, the path of a file) is the same in every app, so it
//! is read here. The blocks come in the order that an app draws them, from top to bottom. A list or
//! a quote is not a block of its own: each block says which lists and how many quotes it is in.
//!
//! People write to people, so their words read as Markdown within lines only, and with the people
//! and sessions that they mention.

use std::borrow::Cow;
use std::collections::HashSet;
use std::ops::{Range, RangeInclusive};
use std::path::Path;

use percent_encoding::percent_decode_str;
use pulldown_cmark::{Alignment, CodeBlockKind, Event, LinkType, Options, Parser, Tag, TagEnd};
use serde::Serialize;

/// Smart punctuation, math and the like stay off, because they change flags, prices and paths.
const MARKDOWN: Options = Options::ENABLE_TABLES
    .union(Options::ENABLE_STRIKETHROUGH)
    .union(Options::ENABLE_TASKLISTS);

/// Markdown nests lists and quotes without end, and the words come from anyone, so a block is in
/// no more of them than this, which keeps the work of every app in step with the length of the
/// words.
const DEEPEST: usize = 8;

/// An app draws each block and each cell of a table, so the words give it no more of them than
/// this. The words after them come as plain words in one last block.
const MOST_BLOCKS: usize = 400;

/// The runs of one text of an agent, the last of which holds the words of the rest without their
/// styles.
const MOST_RUNS: usize = 256;

/// The characters of one text of an agent, after which it ends with "…". Code stays whole, as a
/// person copies it, and the length of an agent's words bounds it.
const MOST_CHARACTERS: usize = 16 * 1024;

/// A link or a path longer than this is words: no one follows it, and each run of its words would
/// carry a copy of it.
const MOST_TARGET: usize = 2 * 1024;

/// The bytes of the links and paths that the runs of one answer carry, after which its words lead
/// nowhere.
const MOST_TARGETS: usize = 64 * 1024;

/// The bytes of the links that the runs of a person's words carry for each byte of the words, if
/// that is more than `MOST_TARGETS`. Each run of the words of a link carries a copy of it, so this
/// leaves room for every link of any words, and bounds the copies of a link whose words break into
/// many runs.
const PERSON_TARGETS: usize = 4;

/// Markdown gives each row of a table a cell for each column of its head, so a table of many
/// columns and short rows makes far more cells than words. Words whose tables could make more cells
/// than this read without tables.
const MOST_TABLE_CELLS: usize = 4 * 1024;

/// Signs of space that Markdown reads as the space before a word, as at the start of a line, but
/// never as the indent of a block. One that a person's words do not hold starts each of their lines,
/// so that no line starts a heading, a list, a quote, a table or code.
const LINE_STARTS: [char; 16] = [
    '\u{a0}', '\u{1680}', '\u{2000}', '\u{2001}', '\u{2002}', '\u{2003}', '\u{2004}', '\u{2005}',
    '\u{2006}', '\u{2007}', '\u{2008}', '\u{2009}', '\u{200a}', '\u{202f}', '\u{205f}', '\u{3000}',
];

/// Private signs that stand in for each mention and for `&` in a person's words while Markdown reads
/// them, so that no sign of Markdown in a name changes the name and no character reference turns
/// into another sign. The two planes hold more of them than the characters of words as long as any
/// place sends.
const STAND_INS: [RangeInclusive<char>; 2] =
    ['\u{f0000}'..='\u{ffffd}', '\u{100000}'..='\u{10fffd}'];

/// The signs that Markdown reads within a line of a person's words, which strike words with `~`,
/// and NUL, which it reads as U+FFFD. A line without them is the same words after Markdown, so it
/// reads without a parser.
const MARKS: [char; 12] = ['\\', '`', '*', '_', '~', '[', ']', '!', '<', '&', '|', '\0'];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Block {
    #[serde(flatten)]
    pub body: Body,
    /// The lists that the block is in, from the outer one, and at most `DEEPEST`: a block deeper
    /// in lists is in its innermost list at the last place. Each is the length of the longest
    /// number of the list, so that its numbers line up, and 0 for a list of bullets.
    pub lists: Vec<usize>,
    /// The number of quotes that the block is in, at most `DEEPEST`.
    pub quote: usize,
    /// The sign of an item of a list, on the first block of the item.
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    pub mark: Option<Mark>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Body {
    Text {
        runs: Vec<Run>,
    },
    Heading {
        level: u8,
        runs: Vec<Run>,
    },
    Code {
        language: String,
        text: String,
    },
    /// Each row has a cell for each side.
    Table {
        sides: Vec<Side>,
        header: Vec<Vec<Run>>,
        rows: Vec<Vec<Vec<Run>>>,
    },
    Rule,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "mark")]
pub enum Mark {
    Bullet,
    Number { number: u64 },
    Done,
    Todo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Side {
    Start,
    Center,
    End,
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "each one is a style that Markdown gives to words, and words can have several"
)]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    pub text: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub strong: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub emphasis: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub code: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub struck: bool,
    /// The web or mail address that the words lead to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    /// The file that the words name, from the root or from the person's home (`~/`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// The place of the name that the words mention with `@` in the names that the person can
    /// mention.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mention: Option<usize>,
}

/// Reads the words of an agent, also while the agent still writes them.
///
/// `folder` is the folder of the agent's session, from which a path in the words names a file.
/// `shown` are the paths of the files that the session's canvas shows: the name of one of them in
/// the words leads to it.
pub fn blocks(text: &str, folder: Option<&str>, shown: &[&str]) -> Vec<Block> {
    let text = newlines(text);
    let mut reader = Reader {
        writer: Writer::Agent {
            folder,
            shown: shown
                .iter()
                .filter_map(|path| {
                    let name = path.rsplit(['/', '\\']).next()?;
                    has_extension(name).then_some((name, *path))
                })
                .collect(),
        },
        room: MOST_TARGETS,
        ..Reader::default()
    };
    let markdown = if tables_fit(&text) {
        MARKDOWN
    } else {
        MARKDOWN.difference(Options::ENABLE_TABLES)
    };
    for event in Parser::new_ext(&text, markdown) {
        reader.read(event);
    }
    let Reader {
        mut blocks,
        widths,
        rest,
        ..
    } = reader;
    for list in blocks.iter_mut().flat_map(|block| &mut block.lists) {
        *list = widths[*list];
    }
    if let Some(rest) = rest.filter(|rest| !rest.words.is_empty()) {
        blocks.push(Block {
            body: Body::Text {
                runs: vec![Run {
                    text: rest.words,
                    ..Run::default()
                }],
            },
            lists: Vec::new(),
            quote: 0,
            mark: None,
        });
    }
    blocks
}

/// Reads the words of a person, who writes to people.
///
/// Each line of the words reads on its own as Markdown (strong, emphasis, code, struck words and
/// links), so that nothing in one line joins the next, and every space, line and character
/// reference stays as written. Web addresses lead to the web, and the words never name a file. The
/// signs that would start a heading, a list, a quote, a table, code or HTML stay words. `names` are
/// the names of the people and sessions that the person can mention with `@`, and a run that
/// mentions one says its place in `names`.
///
/// The place that the words come from bounds their length, so they read whole, and each of their
/// links and mentions leads where it says.
pub fn inline(text: &str, names: &[&str]) -> Vec<Run> {
    let text = newlines(text);
    let taken: HashSet<char> = text
        .chars()
        .filter(|sign| is_stand_in(*sign) || LINE_STARTS.contains(sign))
        .collect();
    let mut stand_ins = STAND_INS
        .into_iter()
        .flatten()
        .filter(|sign| !taken.contains(sign));
    let ampersand = stand_ins.next();
    let line_start = LINE_STARTS.into_iter().find(|sign| !taken.contains(sign));
    let keep = |said: &mut String, words: &str| match ampersand {
        Some(ampersand) => said.extend(
            words
                .chars()
                .map(|sign| if sign == '&' { ampersand } else { sign }),
        ),
        None => said.push_str(words),
    };
    let mut addresses = addresses(&text).into_iter().peekable();
    let mut said = String::with_capacity(text.len());
    let mut mentions = Vec::new();
    let mut from = 0;
    for (range, name) in crate::names::mentions(&text, names) {
        while addresses
            .next_if(|address| address.end <= range.start)
            .is_some()
        {}
        // A web address holds the mentions in it as its words, and a mention the `@` in its name.
        let in_address = addresses
            .peek()
            .is_some_and(|address| address.contains(&range.start));
        let written = &text[range.clone()];
        if in_address || range.start < from || written.contains('\n') {
            continue;
        }
        let Some(stand_in) = stand_ins.next() else {
            break;
        };
        keep(&mut said, &text[from..range.start]);
        said.push(stand_in);
        mentions.push(Mention {
            stand_in,
            name,
            written: written.to_owned(),
        });
        from = range.end;
    }
    keep(&mut said, &text[from..]);
    let mut reader = Reader {
        writer: Writer::Person {
            line_start,
            ampersand,
            mentions,
        },
        room: MOST_TARGETS.max(PERSON_TARGETS * text.len()),
        ..Reader::default()
    };
    let mut markdown = String::new();
    for (at, line) in said.split('\n').enumerate() {
        if at > 0 {
            reader.say("\n", false);
        }
        let words = line.trim_end_matches([' ', '\t']);
        match (line_start, ampersand) {
            (Some(line_start), Some(_)) if words.contains(MARKS) => {
                markdown.clear();
                markdown.push(line_start);
                markdown.push_str(words);
                for event in Parser::new_ext(&markdown, Options::ENABLE_STRIKETHROUGH) {
                    if !matches!(
                        event,
                        Event::Start(Tag::Paragraph) | Event::End(TagEnd::Paragraph)
                    ) {
                        reader.read(event);
                    }
                }
            }
            // A line without the signs of Markdown is words. So are words that hold every sign that
            // could start their lines, or that could stand in for `&`, which are hostile.
            _ => reader.say(words, false),
        }
        // Markdown drops the spaces at the end of a line.
        reader.say(&line[words.len()..], false);
    }
    reader.flush();
    reader
        .blocks
        .into_iter()
        .flat_map(|block| match block.body {
            Body::Text { runs } => runs,
            _ => Vec::new(),
        })
        .collect()
}

fn is_stand_in(sign: char) -> bool {
    STAND_INS.iter().any(|plane| plane.contains(&sign))
}

/// Who wrote the words, which decides what the reader reads in them.
enum Writer<'a> {
    /// An agent writes Markdown of every kind, and names the files of its session: from `folder`,
    /// and by the names of the files that the session's canvas shows.
    Agent {
        folder: Option<&'a str>,
        /// The name and the path of each file that the canvas shows. A name without the extension
        /// of a file is no sign of a file, so it is not here.
        shown: Vec<(&'a str, &'a str)>,
    },
    /// A person writes Markdown within lines, and mentions people and sessions. `line_start` starts
    /// each line of the words for Markdown, and `ampersand` stands in for each `&`, so that
    /// Markdown reads no character reference; words for which either is `None` read as words.
    Person {
        line_start: Option<char>,
        ampersand: Option<char>,
        /// In the order of their stand-ins.
        mentions: Vec<Mention>,
    },
}

impl Default for Writer<'_> {
    fn default() -> Self {
        Self::Agent {
            folder: None,
            shown: Vec::new(),
        }
    }
}

struct Mention {
    stand_in: char,
    /// The place of the name in the names that the person can mention.
    name: usize,
    written: String,
}

impl Writer<'_> {
    /// The words without the signs that a person's words hold only while Markdown reads them: the
    /// sign that starts each line, and the sign that stands in for `&`.
    fn unmarked<'t>(&self, text: &'t str) -> Cow<'t, str> {
        let Self::Person {
            line_start,
            ampersand,
            ..
        } = self
        else {
            return Cow::Borrowed(text);
        };
        if !text.contains(|sign| Some(sign) == *line_start || Some(sign) == *ampersand) {
            return Cow::Borrowed(text);
        }
        Cow::Owned(
            text.chars()
                .filter(|sign| Some(*sign) != *line_start)
                .map(|sign| if Some(sign) == *ampersand { '&' } else { sign })
                .collect(),
        )
    }

    fn mention(&self, sign: char) -> Option<&Mention> {
        let Self::Person { mentions, .. } = self else {
            return None;
        };
        if !is_stand_in(sign) {
            return None;
        }
        let at = mentions
            .binary_search_by_key(&sign, |mention| mention.stand_in)
            .ok()?;
        mentions.get(at)
    }

    fn holds_mentions(&self, text: &str) -> bool {
        matches!(self, Self::Person { mentions, .. } if !mentions.is_empty())
            && text.chars().any(|sign| self.mention(sign).is_some())
    }

    /// The words with each mention and each `&` in them as the person wrote it.
    fn written<'t>(&self, text: &'t str) -> Cow<'t, str> {
        let text = self.unmarked(text);
        if !self.holds_mentions(&text) {
            return text;
        }
        let mut written = String::with_capacity(text.len());
        for sign in text.chars() {
            match self.mention(sign) {
                Some(mention) => written.push_str(&mention.written),
                None => written.push(sign),
            }
        }
        Cow::Owned(written)
    }

    /// Splits the words of a run at each mention, which an app draws apart from the words around
    /// it. A link holds its mentions as words.
    fn mentioned(&self, mut run: Run) -> Vec<Run> {
        if !self.holds_mentions(&run.text) {
            return vec![run];
        }
        if run.link.is_some() || run.file.is_some() {
            run.text = self.written(&run.text).into_owned();
            return vec![run];
        }
        let text = std::mem::take(&mut run.text);
        let mut runs = Vec::new();
        let mut words = String::new();
        for sign in text.chars() {
            let Some(mention) = self.mention(sign) else {
                words.push(sign);
                continue;
            };
            if !words.is_empty() {
                runs.push(Run {
                    text: std::mem::take(&mut words),
                    ..run.clone()
                });
            }
            runs.push(Run {
                text: mention.written.clone(),
                mention: Some(mention.name),
                ..run.clone()
            });
        }
        if !words.is_empty() {
            runs.push(Run { text: words, ..run });
        }
        runs
    }
}

#[derive(Default)]
struct Reader<'a> {
    writer: Writer<'a>,
    blocks: Vec<Block>,
    quote: usize,
    lists: Vec<List>,
    /// The length of the longest number of each list, in the order that the lists start. Until
    /// the words end, each of a block's `lists` is the place of its list here.
    widths: Vec<usize>,
    /// The sign of the item that has no block yet.
    mark: Option<Mark>,
    runs: Vec<Run>,
    strong: usize,
    emphasis: usize,
    struck: usize,
    targets: Vec<Target>,
    code: Option<(String, String)>,
    table: Option<Table>,
    /// The blocks and the cells of tables so far, which `MOST_BLOCKS` bounds.
    drawn: usize,
    /// The bytes of links and paths that the runs can still carry, from `MOST_TARGETS`.
    room: usize,
    /// The words of the blocks that come after the last block that an app draws.
    rest: Option<Rest>,
}

#[derive(Default)]
struct Rest {
    words: String,
    characters: usize,
    full: bool,
}

impl Rest {
    fn add(&mut self, body: &Body) {
        if self.full {
            return;
        }
        let words = body.words();
        if words.trim().is_empty() {
            return;
        }
        let mut words = if self.words.is_empty() {
            words
        } else {
            format!("\n{words}")
        };
        self.full = cut(&mut words, MOST_CHARACTERS.saturating_sub(self.characters));
        self.characters += words.chars().count();
        self.words.push_str(&words);
    }
}

struct List {
    next: Option<u64>,
    /// The place of the list in `widths`.
    width: usize,
}

impl List {
    fn sign(&mut self, widths: &mut [usize]) -> Mark {
        let Some(number) = self.next else {
            return Mark::Bullet;
        };
        self.next = Some(number.saturating_add(1));
        let longest = &mut widths[self.width];
        *longest = (*longest).max(number.to_string().len());
        Mark::Number { number }
    }
}

#[derive(Default)]
struct Table {
    sides: Vec<Side>,
    header: Vec<Vec<Run>>,
    rows: Vec<Vec<Vec<Run>>>,
    row: Vec<Vec<Run>>,
}

#[derive(Clone, PartialEq, Eq)]
enum Target {
    Web(String),
    File(String),
    /// A link that no app opens from an agent's words, such as one that runs a program.
    Words,
}

impl Reader<'_> {
    fn read(&mut self, event: Event<'_>) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(text) => {
                if let Some((_, code)) = &mut self.code {
                    code.push_str(&text);
                } else {
                    self.say(&text, false);
                }
            }
            Event::Code(text) => self.say(&text, true),
            Event::SoftBreak | Event::HardBreak => self.say("\n", false),
            Event::Html(text) => self.say(&text, false),
            Event::InlineHtml(text) => {
                let tag: String = text.chars().filter(|sign| !sign.is_whitespace()).collect();
                let line = matches!(self.writer, Writer::Agent { .. })
                    && ["<br>", "<br/>"].contains(&tag.to_ascii_lowercase().as_str());
                self.say(if line { "\n" } else { &text }, false);
            }
            Event::Rule => {
                self.flush();
                self.put(Body::Rule);
            }
            Event::TaskListMarker(done) => {
                self.mark = Some(if done { Mark::Done } else { Mark::Todo });
            }
            Event::FootnoteReference(_) | Event::InlineMath(_) | Event::DisplayMath(_) => {}
        }
    }

    fn start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Emphasis => self.emphasis += 1,
            Tag::Strong => self.strong += 1,
            Tag::Strikethrough => self.struck += 1,
            Tag::Link {
                link_type,
                dest_url,
                ..
            } => {
                let target = if link_type == LinkType::Email {
                    Target::Web(format!("mailto:{dest_url}"))
                } else {
                    self.target(&dest_url)
                };
                self.targets.push(target.followed());
            }
            Tag::Image { dest_url, .. } => {
                let target = self.target(&dest_url);
                self.targets.push(target.followed());
            }
            Tag::TableCell => {}
            block => {
                self.flush();
                match block {
                    Tag::BlockQuote(_) => self.quote += 1,
                    Tag::CodeBlock(kind) => {
                        let language = match kind {
                            CodeBlockKind::Fenced(info) => info
                                .split([' ', ',', '{'])
                                .next()
                                .unwrap_or_default()
                                .to_lowercase(),
                            CodeBlockKind::Indented => String::new(),
                        };
                        self.code = Some((language, String::new()));
                    }
                    Tag::List(first) => {
                        if self.mark.is_some() {
                            self.put(Body::Text { runs: Vec::new() });
                        }
                        self.lists.push(List {
                            next: first,
                            width: self.widths.len(),
                        });
                        self.widths.push(0);
                    }
                    Tag::Item => {
                        self.mark = self
                            .lists
                            .last_mut()
                            .map(|list| list.sign(&mut self.widths));
                    }
                    Tag::Table(sides) => {
                        self.table = Some(Table {
                            sides: sides
                                .into_iter()
                                .map(|side| match side {
                                    Alignment::None | Alignment::Left => Side::Start,
                                    Alignment::Center => Side::Center,
                                    Alignment::Right => Side::End,
                                })
                                .collect(),
                            ..Table::default()
                        });
                    }
                    _ => {}
                }
            }
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Emphasis => self.emphasis = self.emphasis.saturating_sub(1),
            TagEnd::Strong => self.strong = self.strong.saturating_sub(1),
            TagEnd::Strikethrough => self.struck = self.struck.saturating_sub(1),
            TagEnd::Link | TagEnd::Image => {
                self.targets.pop();
            }
            TagEnd::Heading(level) => {
                let runs = self.said();
                self.put(Body::Heading {
                    level: level as u8,
                    runs,
                });
            }
            TagEnd::HtmlBlock => {
                if let Some(last) = self.runs.last_mut() {
                    last.text.truncate(last.text.trim_end_matches('\n').len());
                }
                self.flush();
            }
            TagEnd::CodeBlock => {
                if let Some((language, mut text)) = self.code.take() {
                    if text.ends_with('\n') {
                        text.pop();
                    }
                    self.put(Body::Code { language, text });
                }
            }
            TagEnd::BlockQuote(_) => {
                self.flush();
                self.quote = self.quote.saturating_sub(1);
            }
            TagEnd::Item => {
                self.flush();
                if self.mark.is_some() {
                    self.put(Body::Text { runs: Vec::new() });
                }
            }
            TagEnd::List(_) => {
                self.flush();
                self.lists.pop();
            }
            TagEnd::TableCell => {
                let cell = self.said();
                if let Some(table) = &mut self.table {
                    table.row.push(cell);
                }
            }
            TagEnd::TableHead => {
                if let Some(table) = &mut self.table {
                    table.header = std::mem::take(&mut table.row);
                }
            }
            TagEnd::TableRow => {
                if let Some(table) = &mut self.table {
                    let row = std::mem::take(&mut table.row);
                    table.rows.push(row);
                }
            }
            TagEnd::Table => {
                if let Some(table) = self.table.take() {
                    self.put(Body::Table {
                        sides: table.sides,
                        header: table.header,
                        rows: table.rows,
                    });
                }
            }
            _ => self.flush(),
        }
    }

    /// Each new run of the words of a link carries a copy of its target, while the answer has room
    /// for it.
    fn say(&mut self, text: &str, code: bool) {
        let text = self.writer.unmarked(text);
        if text.is_empty() {
            return;
        }
        let looks = (self.strong > 0, self.emphasis > 0, code, self.struck > 0);
        let (link, file) = match self.targets.last() {
            Some(Target::Web(address)) => (Some(address.as_str()), None),
            Some(Target::File(path)) => (None, Some(path.as_str())),
            Some(Target::Words) | None => (None, None),
        };
        if let Some(last) = self.runs.last_mut()
            && (last.strong, last.emphasis, last.code, last.struck) == looks
            && last.link.as_deref() == link
            && last.file.as_deref() == file
        {
            last.text.push_str(&text);
            return;
        }
        let bytes = link.or(file).map_or(0, str::len);
        let leads = bytes <= self.room;
        if leads {
            self.room -= bytes;
        }
        let (strong, emphasis, code, struck) = looks;
        self.runs.push(Run {
            text: text.into_owned(),
            strong,
            emphasis,
            code,
            struck,
            link: link.filter(|_| leads).map(str::to_owned),
            file: file.filter(|_| leads).map(str::to_owned),
            mention: None,
        });
    }

    /// The words since the last block, with the addresses, paths and mentions in them found. A
    /// person's words come whole.
    fn said(&mut self) -> Vec<Run> {
        let writer = &self.writer;
        let room = &mut self.room;
        let runs = std::mem::take(&mut self.runs)
            .into_iter()
            .flat_map(|run| found(run, writer, room))
            .flat_map(|run| writer.mentioned(run))
            .collect();
        match writer {
            Writer::Agent { .. } => held(runs),
            Writer::Person { .. } => runs,
        }
    }

    /// An item of a list that has no blank lines holds its words with no paragraph around them.
    fn flush(&mut self) {
        if !self.runs.is_empty() {
            let runs = self.said();
            self.put(Body::Text { runs });
        }
    }

    fn put(&mut self, body: Body) {
        let mark = self.mark.take();
        let drawn = match &body {
            Body::Table { header, rows, .. } => {
                header.len() + rows.iter().map(Vec::len).sum::<usize>()
            }
            _ => 1,
        }
        .max(1);
        if self.rest.is_some() || self.drawn + drawn >= MOST_BLOCKS {
            self.rest.get_or_insert_with(Rest::default).add(&body);
            return;
        }
        self.drawn += drawn;
        let lists = self
            .lists
            .split_last()
            .map_or_else(Vec::new, |(innermost, outer)| {
                outer
                    .iter()
                    .take(DEEPEST - 1)
                    .chain([innermost])
                    .map(|list| list.width)
                    .collect()
            });
        self.blocks.push(Block {
            body,
            lists,
            quote: self.quote.min(DEEPEST),
            mark,
        });
    }

    fn target(&self, address: &str) -> Target {
        let address = self.writer.written(address);
        if ["http://", "https://", "mailto:"]
            .iter()
            .any(|start| starts_as(&address, start))
        {
            return Target::Web(address.into_owned());
        }
        let Writer::Agent { folder, .. } = self.writer else {
            return Target::Words;
        };
        let local = "file://";
        let path = if starts_as(&address, local) {
            &address[local.len()..]
        } else {
            &address
        };
        let path = without_line(path.split_once('#').map_or(path, |(path, _)| path));
        let named = path
            .split_once(':')
            .is_some_and(|(scheme, _)| scheme.len() > 1 && scheme.chars().all(is_scheme));
        if named {
            return Target::Words;
        }
        let path = percent_decode_str(path).decode_utf8_lossy();
        file(&path, folder, true).map_or(Target::Words, Target::File)
    }
}

fn starts_as(text: &str, start: &str) -> bool {
    text.as_bytes()
        .get(..start.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(start.as_bytes()))
}

fn is_scheme(sign: char) -> bool {
    sign.is_ascii_alphanumeric() || "+.-".contains(sign)
}

impl Body {
    /// The words of the block without their styles, a row of a table in each line.
    fn words(&self) -> String {
        let line = |runs: &[Run]| runs.iter().map(|run| run.text.as_str()).collect::<String>();
        match self {
            Self::Text { runs } | Self::Heading { runs, .. } => line(runs),
            Self::Code { text, .. } => text.clone(),
            Self::Table { header, rows, .. } => std::iter::once(header)
                .chain(rows)
                .map(|row| {
                    row.iter()
                        .map(|cell| line(cell))
                        .collect::<Vec<_>>()
                        .join(" | ")
                })
                .collect::<Vec<_>>()
                .join("\n"),
            Self::Rule => String::new(),
        }
    }
}

/// One text holds at most `MOST_RUNS` runs and `MOST_CHARACTERS` characters.
fn held(mut runs: Vec<Run>) -> Vec<Run> {
    if runs.len() > MOST_RUNS {
        let text = runs.drain(MOST_RUNS - 1..).map(|run| run.text).collect();
        runs.push(Run {
            text,
            ..Run::default()
        });
    }
    let mut left = MOST_CHARACTERS;
    let mut kept = runs.len();
    for (at, run) in runs.iter_mut().enumerate() {
        if cut(&mut run.text, left) {
            kept = at + 1;
            break;
        }
        left -= run.text.chars().count();
    }
    runs.truncate(kept);
    runs
}

/// Ends the words after `most` characters with "…", and says whether it did.
fn cut(words: &mut String, most: usize) -> bool {
    let Some((end, _)) = words.char_indices().nth(most) else {
        return false;
    };
    words.truncate(end);
    words.push('…');
    true
}

impl Target {
    fn bytes(&self) -> usize {
        match self {
            Self::Web(target) | Self::File(target) => target.len(),
            Self::Words => 0,
        }
    }

    /// The target while it is short enough to follow, and words otherwise.
    fn followed(self) -> Self {
        if self.bytes() > MOST_TARGET {
            Self::Words
        } else {
            self
        }
    }

    /// The target of found words while the answer has room for it, and words otherwise.
    fn spent(self, room: &mut usize) -> Self {
        let target = self.followed();
        if target.bytes() > *room {
            return Self::Words;
        }
        *room -= target.bytes();
        target
    }
}

/// Splits the words of a run at each web address and each file that they name.
fn found(mut run: Run, writer: &Writer<'_>, room: &mut usize) -> Vec<Run> {
    if run.link.is_some() || run.file.is_some() {
        return vec![run];
    }
    let text = std::mem::take(&mut run.text);
    let part = |range: Range<usize>| Run {
        text: text[range].to_owned(),
        ..run.clone()
    };
    let mut runs = Vec::new();
    let mut from = 0;
    for (range, target) in targets(&text, run.code, writer, room) {
        if range.start > from {
            runs.push(part(from..range.start));
        }
        from = range.end;
        let mut found = part(range);
        match target {
            Target::Web(address) => found.link = Some(address),
            Target::File(path) => found.file = Some(path),
            Target::Words => {}
        }
        runs.push(found);
    }
    if from < text.len() || runs.is_empty() {
        runs.push(part(from..text.len()));
    }
    runs
}

fn targets(
    text: &str,
    code: bool,
    writer: &Writer<'_>,
    room: &mut usize,
) -> Vec<(Range<usize>, Target)> {
    let session = match writer {
        Writer::Agent { folder, shown } => Some((*folder, shown.as_slice())),
        Writer::Person { .. } => None,
    };
    let mut targets = Vec::new();
    let mut before: Option<char> = None;
    let mut domain = None;
    let mut at = 0;
    while let Some(sign) = text[at..].chars().next() {
        let rest = &text[at..];
        let web = (!code)
            .then(|| address(text, at, before, &mut domain))
            .flatten()
            .map(|(length, scheme)| {
                let address = writer.written(&rest[..length]);
                (length, Target::Web(format!("{scheme}{address}")))
            });
        let starts = !before.is_some_and(|before| is_name(before) || "/:@".contains(before));
        let named = || {
            let (folder, _) = session?;
            let length = starts.then(|| path(rest)).flatten()?;
            let target = file(without_line(&rest[..length]), folder, false)?;
            Some((length, Target::File(target)))
        };
        let shown = || {
            let (_, shown) = session?;
            let (name, path) = shown
                .iter()
                .find(|(name, _)| starts && rest.strip_prefix(name).is_some_and(ends_name))?;
            Some((name.len(), Target::File((*path).to_owned())))
        };
        let length = match web.or_else(named).or_else(shown) {
            Some((length, target)) => {
                targets.push((at..at + length, target.spent(room)));
                length
            }
            None => sign.len_utf8(),
        };
        before = rest[..length].chars().next_back();
        at += length;
    }
    targets
}

/// Where the words hold web addresses, as the links of words that are not code find them.
fn addresses(text: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut before: Option<char> = None;
    let mut domain = None;
    let mut at = 0;
    while let Some(sign) = text[at..].chars().next() {
        let web = address(text, at, before, &mut domain).map(|(length, _)| length);
        if let Some(length) = web {
            found.push(at..at + length);
        }
        let length = web.unwrap_or_else(|| sign.len_utf8());
        before = text[at..at + length].chars().next_back();
        at += length;
    }
    found
}

/// The length of the web address that the words start with at `at`, after the sign `before`, and
/// the scheme that its target takes before it. An address starts with its scheme, or with `www.`
/// and a domain as GFM's extended autolinks read them, which lead to `http://`; a name of another
/// kind, such as that of a file, is no address. `domain` keeps the domain that the last `www.` read,
/// which each `www.` in it shares.
fn address(
    text: &str,
    at: usize,
    before: Option<char>,
    domain: &mut Option<Domain>,
) -> Option<(usize, &'static str)> {
    let rest = &text[at..];
    let (start, scheme) = match ["https://", "http://"]
        .into_iter()
        .find(|scheme| starts_as(rest, scheme))
    {
        Some(scheme) if !before.is_some_and(char::is_alphanumeric) => (scheme.len(), ""),
        Some(_) => return None,
        None => {
            let starts =
                before.is_none_or(|before| before.is_whitespace() || "*_~(".contains(before));
            if !starts || !rest.starts_with("www.") {
                return None;
            }
            let names = at + "www.".len();
            let read = match *domain {
                Some(read) if names < read.end => read,
                _ => *domain.insert(Domain::read(text, names)),
            };
            if !read.holds(names) {
                return None;
            }
            ("www.".len(), "http://")
        }
    };
    let mut end = rest
        .find(|sign: char| sign.is_whitespace() || "<>\"".contains(sign))
        .unwrap_or(rest.len());
    // The signs that end a sentence or close a bracket around the address are not a part of it.
    // Trimming never takes a `(`, so whether the address opens a bracket does not change.
    let opens = rest[..end].contains('(');
    while let Some(last) = rest[..end].chars().next_back() {
        let closes = last == ')' && !opens;
        if ".,;:!?'*_]".contains(last) || closes {
            end -= last.len_utf8();
        } else {
            break;
        }
    }
    (end > start).then_some((end, scheme))
}

/// The signs of a domain after a `www.`, as GFM reads them: names of letters, digits, `-` and `_`
/// between dots, with no `_` in the last two names. Each later `www.` among the signs ends where
/// they end and has the same last two names, so words that repeat `www.` read each sign once.
#[derive(Clone, Copy)]
struct Domain {
    /// Where the signs end.
    end: usize,
    /// Where the domain ends, before the dots that end a sentence after it.
    ends: usize,
    /// The last dot of the domain, after which its last name starts.
    dot: Option<usize>,
    /// Whether the name after `dot` holds no `_`.
    last_clean: bool,
    /// Whether the name before `dot` holds no `_`.
    before_clean: bool,
}

impl Domain {
    /// Reads the signs of a domain in `text` from `start`.
    fn read(text: &str, start: usize) -> Self {
        let rest = &text[start..];
        let end = start
            + rest
                .find(|sign: char| !(sign.is_alphanumeric() || "-_.".contains(sign)))
                .unwrap_or(rest.len());
        let names = text[start..end].trim_end_matches('.');
        let dot = names.rfind('.');
        let last = dot.map_or(names, |dot| &names[dot + 1..]);
        let before = dot.map_or("", |dot| {
            names[..dot].rsplit('.').next().unwrap_or_default()
        });
        Self {
            end,
            ends: start + names.len(),
            dot: dot.map(|dot| start + dot),
            last_clean: !last.contains('_'),
            before_clean: !before.contains('_'),
        }
    }

    /// Whether the signs from `start`, which follows the dot of a `www.` among them, are a domain.
    /// Its last name is that of the signs, and so is the name before it, unless the dot of the
    /// `www.` is their last dot.
    fn holds(&self, start: usize) -> bool {
        self.ends > start
            && self.last_clean
            && (self.dot.is_none_or(|dot| dot < start) || self.before_clean)
    }
}

fn is_name(sign: char) -> bool {
    sign.is_alphanumeric() || "_.-".contains(sign)
}

/// A name ends where the words after it are no part of a longer name. A dot that ends a sentence
/// is no part of a name.
fn ends_name(after: &str) -> bool {
    let mut signs = after.chars();
    match signs.next() {
        None => true,
        Some('.') => !signs.next().is_some_and(char::is_alphanumeric),
        Some(sign) => !is_name(sign) && sign != '/',
    }
}

/// The length of the path that the words start with, as Ghostty finds one: names with slashes
/// between them, and a line after a colon.
fn path(text: &str) -> Option<usize> {
    let home = text.starts_with("~/");
    let mut end = if home {
        2
    } else {
        usize::from(text.starts_with('/'))
    };
    let mut names = 0;
    loop {
        let rest = &text[end..];
        let name = rest.find(|sign| !is_name(sign)).unwrap_or(rest.len());
        if name == 0 {
            break;
        }
        end += name;
        names += 1;
        let next = text[end..]
            .strip_prefix('/')
            .and_then(|rest| rest.chars().next());
        if next.is_some_and(is_name) {
            end += 1;
        } else {
            break;
        }
    }
    // A dot that ends a sentence is not a part of the path.
    end = text[..end].trim_end_matches('.').len();
    if names < if home { 1 } else { 2 } || text[..end].ends_with('/') {
        return None;
    }
    for _ in 0..2 {
        let line = text[end..].strip_prefix(':').map_or(0, |rest| {
            rest.find(|sign: char| !sign.is_ascii_digit())
                .unwrap_or(rest.len())
        });
        if line == 0 {
            break;
        }
        end += 1 + line;
    }
    Some(end)
}

fn without_line(path: &str) -> &str {
    let mut path = path;
    for _ in 0..2 {
        match path.rsplit_once(':') {
            Some((start, line))
                if !line.is_empty() && line.chars().all(|sign| sign.is_ascii_digit()) =>
            {
                path = start;
            }
            _ => break,
        }
    }
    path
}

/// A path that the agent did not write as a link, and that does not start at a folder, must end
/// with the extension of a file, so that words such as "and/or" and numbers such as 3/4 stay words.
fn file(path: &str, folder: Option<&str>, written: bool) -> Option<String> {
    if path.is_empty() {
        return None;
    }
    let rooted = ["/", "~/", "./", "../"]
        .iter()
        .any(|start| path.starts_with(start));
    if !written && !rooted && !path.rsplit('/').next().is_some_and(has_extension) {
        return None;
    }
    if path.starts_with("~/") {
        return Some(path.to_owned());
    }
    let whole = if Path::new(path).has_root() {
        Path::new(path).to_owned()
    } else {
        Path::new(folder?).join(path)
    };
    Some(crate::links::normal(&whole).to_string_lossy().into_owned())
}

/// Markdown ends a line at `\r\n`, `\r` or `\n`, so the words end each line at `\n` alone, and the
/// scan for tables reads the lines that the parser reads.
fn newlines(text: &str) -> Cow<'_, str> {
    if text.contains('\r') {
        Cow::Owned(text.replace("\r\n", "\n").replace('\r', "\n"))
    } else {
        Cow::Borrowed(text)
    }
}

/// Whether the tables that the words could hold make no more than `MOST_TABLE_CELLS` cells: each
/// line under the head of a table, up to the next line of only spaces and tabs, could be a row.
fn tables_fit(text: &str) -> bool {
    let lines: Vec<&str> = text.lines().collect();
    let mut cells = 0;
    for (at, line) in lines.iter().enumerate() {
        let Some(columns) = head_columns(line) else {
            continue;
        };
        let rows = lines[at + 1..]
            .iter()
            .take((MOST_TABLE_CELLS - cells) / columns + 1)
            .take_while(|line| !line.chars().all(|sign| sign == ' ' || sign == '\t'))
            .count();
        cells += columns * (rows + 1);
        if cells > MOST_TABLE_CELLS {
            return false;
        }
    }
    true
}

/// The columns of a line that can stand under the head of a table, as `| :-- | --: |`.
fn head_columns(line: &str) -> Option<usize> {
    let line = line
        .trim_start_matches(['>', ' ', '\t'])
        .trim_end_matches([' ', '\t']);
    let marks = line.contains('|')
        && line.contains('-')
        && line.chars().all(|sign| "|-: \t".contains(sign));
    let inner = line.strip_prefix('|').unwrap_or(line);
    let inner = inner.strip_suffix('|').unwrap_or(inner);
    marks.then(|| inner.split('|').count())
}

fn has_extension(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, extension)| {
        extension.chars().all(|sign| sign.is_ascii_alphanumeric())
            && extension.chars().any(|sign| sign.is_ascii_alphabetic())
    })
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn read(text: &str) -> Value {
        serde_json::to_value(blocks(text, Some("/work"), &[])).unwrap_or_default()
    }

    fn words(text: &str) -> Value {
        json!({ "kind": "text", "lists": [], "quote": 0, "runs": [{ "text": text }] })
    }

    #[test]
    fn an_answer_reads_as_the_blocks_that_an_app_draws() {
        let text = "## Done\n\nIt **works** and `runs`.\nSecond line.\n\n---\n\n```Rust title\nfn a() {}\n```";
        assert_eq!(
            read(text),
            json!([
                { "kind": "heading", "level": 2, "lists": [], "quote": 0, "runs": [{ "text": "Done" }] },
                { "kind": "text", "lists": [], "quote": 0, "runs": [
                    { "text": "It " },
                    { "text": "works", "strong": true },
                    { "text": " and " },
                    { "text": "runs", "code": true },
                    { "text": ".\nSecond line." },
                ] },
                { "kind": "rule", "lists": [], "quote": 0 },
                { "kind": "code", "language": "rust", "text": "fn a() {}", "lists": [], "quote": 0 },
            ])
        );
    }

    #[test]
    fn each_block_of_a_list_says_its_lists_and_the_first_one_its_sign() {
        let text = "9. nine\n10. ten\n    - [x] sent\n    - [ ] read\n\n      more\n\n> - quoted";
        let item = |lists: Value, quote: usize, mark: Value, text: &str| {
            let mut block = json!({ "kind": "text", "lists": lists, "quote": quote, "runs": [{ "text": text }] });
            if let (Some(block), Some(mark)) = (block.as_object_mut(), mark.as_object()) {
                block.extend(mark.clone());
            }
            block
        };
        assert_eq!(
            read(text),
            json!([
                item(
                    json!([2]),
                    0,
                    json!({ "mark": "number", "number": 9 }),
                    "nine"
                ),
                item(
                    json!([2]),
                    0,
                    json!({ "mark": "number", "number": 10 }),
                    "ten"
                ),
                item(json!([2, 0]), 0, json!({ "mark": "done" }), "sent"),
                item(json!([2, 0]), 0, json!({ "mark": "todo" }), "read"),
                item(json!([2, 0]), 0, json!({}), "more"),
                item(json!([0]), 1, json!({ "mark": "bullet" }), "quoted"),
            ])
        );
    }

    #[test]
    fn a_table_keeps_its_sides_and_a_bar_inside_a_cell() {
        let text = "| Name | Count |\n| :-- | --: |\n| `a\\|b` | 2 |\n| only |";
        assert_eq!(
            read(text),
            json!([{
                "kind": "table", "lists": [], "quote": 0,
                "sides": ["start", "end"],
                "header": [[{ "text": "Name" }], [{ "text": "Count" }]],
                "rows": [[[{ "text": "a|b", "code": true }], [{ "text": "2" }]], [[{ "text": "only" }], []]],
            }])
        );
    }

    #[test]
    fn words_that_the_agent_still_writes_read_well() {
        assert_eq!(
            read("```sh\nls\n"),
            json!([{ "kind": "code", "language": "sh", "text": "ls", "lists": [], "quote": 0 }])
        );
        assert_eq!(read("| a | b |"), json!([words("| a | b |")]));
        assert_eq!(
            read("- "),
            json!([{ "kind": "text", "lists": [0], "quote": 0, "mark": "bullet", "runs": [] }])
        );
    }

    fn runs(text: &str) -> Value {
        read(text)[0]["runs"].take()
    }

    #[test]
    fn addresses_and_paths_in_the_words_are_links() {
        assert_eq!(
            runs(
                "See https://kodosi.com/a_b). And [docs](https://kodosi.com/docs) or <me@kodosi.com>."
            ),
            json!([
                { "text": "See " },
                { "text": "https://kodosi.com/a_b", "link": "https://kodosi.com/a_b" },
                { "text": "). And " },
                { "text": "docs", "link": "https://kodosi.com/docs" },
                { "text": " or " },
                { "text": "me@kodosi.com", "link": "mailto:me@kodosi.com" },
                { "text": "." },
            ])
        );
        assert_eq!(
            runs("Open src/main.rs:12:3, `../lib/a.rs` and ~/.zshrc."),
            json!([
                { "text": "Open " },
                { "text": "src/main.rs:12:3", "file": "/work/src/main.rs" },
                { "text": ", " },
                { "text": "../lib/a.rs", "code": true, "file": "/lib/a.rs" },
                { "text": " and " },
                { "text": "~/.zshrc", "file": "~/.zshrc" },
                { "text": "." },
            ])
        );
        assert_eq!(
            runs("[the file](docs/My%20notes.md#top) at /etc/hosts."),
            json!([
                { "text": "the file", "file": "/work/docs/My notes.md" },
                { "text": " at " },
                { "text": "/etc/hosts", "file": "/etc/hosts" },
                { "text": "." },
            ])
        );
        assert_eq!(
            runs("[main.rs:42](main.rs:42) [hosts](file:///etc/hosts)"),
            json!([
                { "text": "main.rs:42", "file": "/work/main.rs" },
                { "text": " " },
                { "text": "hosts", "file": "/etc/hosts" },
            ])
        );
    }

    #[test]
    fn the_name_of_a_file_on_the_canvas_leads_to_that_file() {
        let shown = ["/tmp/out/report.html", "/work/notes", "/work/docs/plan.md"];
        let read = |text: &str| {
            serde_json::to_value(blocks(text, None, &shown)).unwrap_or_default()[0]["runs"].take()
        };
        assert_eq!(
            read("See report.html. Then `plan.md`, not plan.md.bak, my-report.html or notes."),
            json!([
                { "text": "See " },
                { "text": "report.html", "file": "/tmp/out/report.html" },
                { "text": ". Then " },
                { "text": "plan.md", "code": true, "file": "/work/docs/plan.md" },
                { "text": ", not plan.md.bak, my-report.html or notes." },
            ])
        );
    }

    #[test]
    fn words_that_only_look_like_a_link_stay_words() {
        for text in [
            "and/or 3/4 v1.2/v1.3 km/h",
            "Type /help or /compact.",
            "name@host/path.txt",
            "`curl https://kodosi.com`",
        ] {
            let plain = runs(text);
            let linked = plain.as_array().is_some_and(|runs| {
                runs.iter()
                    .any(|run| run.get("link").is_some() || run.get("file").is_some())
            });
            assert!(!linked, "{text}: {plain}");
        }
        assert_eq!(
            runs("[run](javascript:alert(1))"),
            json!([{ "text": "run" }])
        );
        assert_eq!(
            serde_json::to_value(blocks("see src/main.rs", None, &[])).unwrap_or_default(),
            json!([words("see src/main.rs")])
        );
    }

    /// Tables whose short rows Markdown fills with a cell for each of their many columns: with lines
    /// that end at `\r`, at `\n`, and with a line of no-break spaces under each head.
    fn wide_tables() -> [String; 3] {
        let wide = format!(
            "{}|\n{}|\n{}",
            "|a".repeat(420),
            "|-".repeat(420),
            "x\n".repeat(630)
        );
        let tables = vec![wide; 16].join("\n");
        let spaced = format!(
            "{}|\n{}|\n\u{a0}\n{}",
            "|a".repeat(256),
            "|-".repeat(256),
            "x\n".repeat(1_100)
        );
        [
            tables.replace('\n', "\r"),
            tables,
            vec![spaced; 15].join("\n"),
        ]
    }

    #[test]
    fn tables_that_could_make_far_more_cells_than_words_read_as_words() {
        for text in wide_tables() {
            let read = blocks(&text, None, &[]);
            assert!(
                matches!(&read[0].body, Body::Text { runs } if runs[0].text.starts_with("|a|a|"))
            );
        }
        for table in ["| a |\n|---|\n| b |", "| a |\r|---|\r| b |"] {
            assert!(matches!(
                blocks(table, None, &[])[0].body,
                Body::Table { .. }
            ));
        }
    }

    #[test]
    fn hostile_words_read_at_once_into_no_more_than_an_app_can_draw() {
        let row = format!("{}|\n", "| a ".repeat(40));
        let key = format!("/{}/a.md", "k".repeat(1_000));
        let lists = format!("{}x", "- ".repeat(20_000));
        let code = format!("```\n{}```", "a\n".repeat(40_000));
        let mut shapes = vec![
            lists.clone(),
            format!("{}x", "> ".repeat(20_000)),
            "- a\n".repeat(20_000),
            format!("{row}{}|\n{}", "|---".repeat(40), row.repeat(1_000)),
            "*a* `b` ".repeat(10_000),
            code.clone(),
            format!(
                "[{}](https://kodosi.com/{})",
                "*a*b".repeat(250),
                "a".repeat(47_000)
            ),
            format!(
                "[{}](https://kodosi.com/{})",
                "*a*b".repeat(6_000),
                "a".repeat(2_000)
            ),
            format!(
                "{}\n\n[r]: https://kodosi.com/{}",
                format!("[{}][r] ", "*a*b".repeat(100)).repeat(3),
                "a".repeat(46_000)
            ),
            "a.md ".repeat(9_000),
            "_www.".repeat(13_000),
        ];
        shapes.extend(wide_tables());
        for text in &shapes {
            let started = std::time::Instant::now();
            let read = blocks(text, None, &[key.as_str()]);
            assert!(started.elapsed() < std::time::Duration::from_secs(1));
            let drawn: usize = read
                .iter()
                .map(|block| match &block.body {
                    Body::Table { header, rows, .. } => header.len() + rows.len() * header.len(),
                    _ => 1,
                })
                .sum();
            assert!(drawn <= MOST_BLOCKS, "{drawn}");
            let mut targets = 0;
            for block in &read {
                assert!(block.lists.len() <= DEEPEST && block.quote <= DEEPEST);
                let texts = match &block.body {
                    Body::Text { runs } | Body::Heading { runs, .. } => vec![runs.clone()],
                    Body::Table { header, rows, .. } => std::iter::once(header)
                        .chain(rows)
                        .flatten()
                        .cloned()
                        .collect(),
                    Body::Code { .. } | Body::Rule => Vec::new(),
                };
                for runs in texts {
                    let characters: usize = runs.iter().map(|run| run.text.chars().count()).sum();
                    assert!(runs.len() <= MOST_RUNS && characters <= MOST_CHARACTERS + 1);
                    for target in runs.iter().flat_map(|run| run.link.iter().chain(&run.file)) {
                        assert!(target.len() <= MOST_TARGET);
                        targets += target.len();
                    }
                }
            }
            assert!(targets <= MOST_TARGETS, "{targets}");
            let json = serde_json::to_vec(&read).unwrap_or_default().len();
            assert!(json <= 2 * text.len() + 2 * MOST_TARGETS, "{json}");
        }
        let code = blocks(&code, None, &[]);
        assert!(matches!(&code[0].body, Body::Code { text, .. } if text.len() == 79_999));
        let lists = blocks(&lists, None, &[]);
        assert!(lists.iter().any(|block| block.lists == vec![0; DEEPEST]));
        assert_eq!(
            lists.last().map(|block| &block.body),
            Some(&Body::Text {
                runs: vec![Run {
                    text: "x".to_owned(),
                    ..Run::default()
                }],
            })
        );

        let address = format!("https://kodosi.com/a{}", ")".repeat(40_000));
        assert_eq!(
            runs(&address)[0],
            json!({ "text": "https://kodosi.com/a", "link": "https://kodosi.com/a" })
        );
    }

    const NAMES: [&str; 6] = [
        "Leo Park",
        "leo",
        "Amber Wren",
        "Build",
        "Build 2",
        "fix *stars*",
    ];

    fn said(text: &str) -> Value {
        serde_json::to_value(inline(text, &NAMES)).unwrap_or_default()
    }

    #[test]
    fn a_persons_words_read_as_markdown_within_lines() {
        assert_eq!(
            said("It **works**, *soft* and `x*y*z` ~~gone~~"),
            json!([
                { "text": "It " },
                { "text": "works", "strong": true },
                { "text": ", " },
                { "text": "soft", "emphasis": true },
                { "text": " and " },
                { "text": "x*y*z", "code": true },
                { "text": " " },
                { "text": "gone", "struck": true },
            ])
        );
        assert_eq!(
            said("_a_\n**b\nc**"),
            json!([
                { "text": "a", "emphasis": true },
                { "text": "\n**b\nc**" },
            ])
        );
    }

    #[test]
    fn each_line_of_a_persons_words_reads_on_its_own() {
        assert_eq!(
            said("don`t\n\nuse `x`"),
            json!([{ "text": "don`t\n\nuse " }, { "text": "x", "code": true }])
        );
        let shell = "ls \\\n  -la  \n*a\nb*";
        assert_eq!(said(shell), json!([{ "text": shell }]));
    }

    #[test]
    fn character_references_in_a_persons_words_stay_as_written() {
        assert_eq!(
            said(
                "&#xF0000; &nbsp;&amp; `&lt;` @Build [x](https://kodosi.com/?a=1&b=2) https://kodosi.com/?a&b"
            ),
            json!([
                { "text": "&#xF0000; &nbsp;&amp; " },
                { "text": "&lt;", "code": true },
                { "text": " " },
                { "text": "@Build", "mention": 3 },
                { "text": " " },
                { "text": "x", "link": "https://kodosi.com/?a=1&b=2" },
                { "text": " " },
                { "text": "https://kodosi.com/?a&b", "link": "https://kodosi.com/?a&b" },
            ])
        );
    }

    #[test]
    fn addresses_that_start_with_www_lead_to_the_web_as_gfm_links_them() {
        assert_eq!(
            said("Go to www.kodosi.com/docs. (www.kodosi.com) *www.kodosi.com*"),
            json!([
                { "text": "Go to " },
                { "text": "www.kodosi.com/docs", "link": "http://www.kodosi.com/docs" },
                { "text": ". (" },
                { "text": "www.kodosi.com", "link": "http://www.kodosi.com" },
                { "text": ") " },
                { "text": "www.kodosi.com", "emphasis": true, "link": "http://www.kodosi.com" },
            ])
        );
        assert_eq!(
            runs("See www.kodosi.com."),
            json!([
                { "text": "See " },
                { "text": "www.kodosi.com", "link": "http://www.kodosi.com" },
                { "text": "." },
            ])
        );
        for text in [
            "kodosi.com notes.md",
            "a.www.kodosi.com xwww.kodosi.com",
            "www.my_site.com www.",
        ] {
            assert_eq!(said(text), json!([{ "text": text }]), "{text}");
        }
        assert_eq!(
            said("`www.kodosi.com`"),
            json!([{ "text": "www.kodosi.com", "code": true }])
        );
    }

    #[test]
    fn a_mention_goes_to_the_first_of_names_that_are_as_long() {
        assert_eq!(
            serde_json::to_value(inline("@leo and @Leo", &["Leo", "leo"])).unwrap_or_default(),
            json!([
                { "text": "@leo", "mention": 0 },
                { "text": " and " },
                { "text": "@Leo", "mention": 0 },
            ])
        );
    }

    #[test]
    fn a_persons_long_words_read_whole_with_each_link_and_mention() {
        let line = "See https://kodosi.com/docs, www.kodosi.com and [notes](https://kodosi.com/n) for @Build 2 and @leo.\n";
        let copies = 64 * 1024 / line.len();
        let text = line.repeat(copies);
        let read = inline(&text, &NAMES);
        let words: String = read.iter().map(|run| run.text.as_str()).collect();
        assert_eq!(
            words,
            text.replace("[notes](https://kodosi.com/n)", "notes")
        );
        let links: Vec<&str> = read.iter().filter_map(|run| run.link.as_deref()).collect();
        assert_eq!(links.len(), 3 * copies);
        assert_eq!(
            links[..3],
            [
                "https://kodosi.com/docs",
                "http://www.kodosi.com",
                "https://kodosi.com/n"
            ]
        );
        let mentions: Vec<usize> = read.iter().filter_map(|run| run.mention).collect();
        assert_eq!(mentions.len(), 2 * copies);
        assert_eq!(mentions[..2], [4, 1]);
    }

    #[test]
    fn a_persons_links_lead_to_web_and_mail_addresses_and_never_to_files() {
        assert_eq!(
            said(
                "[docs](https://kodosi.com/docs), <https://kodosi.com>, <me@kodosi.com> and https://kodosi.com/a_b."
            ),
            json!([
                { "text": "docs", "link": "https://kodosi.com/docs" },
                { "text": ", " },
                { "text": "https://kodosi.com", "link": "https://kodosi.com" },
                { "text": ", " },
                { "text": "me@kodosi.com", "link": "mailto:me@kodosi.com" },
                { "text": " and " },
                { "text": "https://kodosi.com/a_b", "link": "https://kodosi.com/a_b" },
                { "text": "." },
            ])
        );
        assert_eq!(
            said(
                "[notes](notes.md) [hosts](file:///etc/hosts) [run](javascript:alert(1)) /etc/hosts ~/a.md src/main.rs"
            ),
            json!([{ "text": "notes hosts run /etc/hosts ~/a.md src/main.rs" }])
        );
    }

    #[test]
    fn the_signs_of_blocks_and_html_in_a_persons_words_stay_words() {
        for text in [
            "# Title",
            "Title\n===",
            "- one\n- two",
            "1. first",
            "> quoted",
            "| a | b |\n|---|---|\n| 1 | 2 |",
            "```rust\nfn a() {}\n```",
            "~~~\nfn a() {}\n~~~",
            "    indented",
            "---",
            "***",
            "<div>block</div>",
            "<b>bold</b> and<br>more",
            "- [ ] todo",
            "[a]: /docs\n[a]",
        ] {
            assert_eq!(said(text), json!([{ "text": text }]), "{text}");
        }
    }

    #[test]
    fn a_persons_spaces_and_lines_stay_as_written() {
        let text = "  two\n\n\n\tand a tab,   then\n    four";
        assert_eq!(said(text), json!([{ "text": text }]));
        assert_eq!(
            said("\u{a0}a\u{2003}b"),
            json!([{ "text": "\u{a0}a\u{2003}b" }])
        );
    }

    #[test]
    fn a_persons_mentions_keep_their_names_and_the_markdown_around_them() {
        assert_eq!(
            said(
                "**@Build 2** and @leo, `@amber wren` @fix *stars* [@Build](https://kodosi.com) mail@Build @Builder"
            ),
            json!([
                { "text": "@Build 2", "strong": true, "mention": 4 },
                { "text": " and " },
                { "text": "@leo", "mention": 1 },
                { "text": ", " },
                { "text": "@amber wren", "code": true, "mention": 2 },
                { "text": " " },
                { "text": "@fix *stars*", "mention": 5 },
                { "text": " " },
                { "text": "@Build", "link": "https://kodosi.com" },
                { "text": " mail@Build @Builder" },
            ])
        );
        assert_eq!(
            said("\u{f0000} @Build https://kodosi.com/@Leo Park"),
            json!([
                { "text": "\u{f0000} " },
                { "text": "@Build", "mention": 3 },
                { "text": " " },
                { "text": "https://kodosi.com/@Leo", "link": "https://kodosi.com/@Leo" },
                { "text": " Park" },
            ])
        );
    }

    #[test]
    fn hostile_words_of_a_person_read_at_once_and_their_links_stay_in_their_room() {
        let every_line_start: String = LINE_STARTS.iter().collect();
        assert_eq!(
            said(&format!("{every_line_start}**a** @Build")),
            json!([
                { "text": format!("{every_line_start}**a** ") },
                { "text": "@Build", "mention": 3 },
            ])
        );
        let shapes = [
            "*a* `b` @Build ".repeat(10_000),
            "@leo".repeat(20_000),
            format!("{}a{}", "*_".repeat(20_000), "_*".repeat(20_000)),
            format!("{}a", "[".repeat(40_000)),
            "```\n".repeat(20_000),
            format!("[a](https://kodosi.com/{}) b", "a".repeat(3_000)),
            format!(
                "[{}](https://kodosi.com/{})",
                "*a*b".repeat(16_000),
                "a".repeat(2_000)
            ),
            format!("https://kodosi.com/{} ", "a".repeat(2_000)).repeat(40),
            "\u{f0000}@Build\u{a0}".repeat(10_000),
            "&#xF0000;&nbsp;".repeat(5_000),
            "_www.".repeat(13_000),
        ];
        for text in &shapes {
            let started = std::time::Instant::now();
            let read = inline(text, &NAMES);
            assert!(started.elapsed() < std::time::Duration::from_secs(1));
            let characters: usize = read.iter().map(|run| run.text.chars().count()).sum();
            assert!(characters <= text.chars().count());
            assert!(
                read.iter()
                    .all(|run| !run.text.is_empty() && run.file.is_none())
            );
            let mut targets = 0;
            for target in read.iter().filter_map(|run| run.link.as_ref()) {
                assert!(target.len() <= MOST_TARGET);
                targets += target.len();
            }
            assert!(
                targets <= MOST_TARGETS.max(PERSON_TARGETS * text.len()),
                "{targets}"
            );
        }
    }
}
