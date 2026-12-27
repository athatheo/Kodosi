//! Short-lived suggestions, never jump targets without a person's choice.
//! Search the visible buffer first, then make one bounded, literal Git query.

use std::{cmp::Reverse, path::Path, time::Duration};

use super::{Folder, Place, Query, tools};
use crate::git;

const OUTPUT: usize = 2 * 1024 * 1024;
const LIMIT: usize = 12;

fn identifier(c: char) -> bool {
    c == '_' || c == '$' || c.is_alphanumeric()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Binding,
    Field,
    Function,
    Type,
    Variant,
    Module,
    Implementation,
}

struct Symbol<'a> {
    name: &'a str,
    origin: Option<&'a str>,
    member: bool,
    call: bool,
    qualified: bool,
    module: bool,
    implementation: bool,
}

impl<'a> Symbol<'a> {
    // Pierre and LSP use UTF-16 offsets. F12 can be at the end of a word.
    fn at(line: &'a str, column: u32, implementation: bool) -> Option<Self> {
        let mut left = (column - 1) as usize;
        let mut at = 0;
        for c in line.chars() {
            if left == 0 {
                break;
            }
            left = left.checked_sub(c.len_utf16())?;
            at += c.len_utf8();
        }
        let head = line[..at].trim_end_matches(identifier);
        let tail = line[at..].trim_start_matches(identifier);
        let name = &line[head.len()..line.len() - tail.len()];
        if name.is_empty() || name.len() > 128 || name.starts_with(char::is_numeric) {
            return None;
        }
        let tail = tail.trim_start();
        Some(Self {
            name,
            origin: None,
            member: head.ends_with('.') && !head.ends_with(".."),
            call: tail.starts_with(['(', '!']) || tail.starts_with("::<"),
            qualified: head.ends_with("::"),
            module: tail.starts_with("::") && !tail.starts_with("::<"),
            implementation,
        })
    }

    // Reject use sites and prefer the kind visible at the cursor. We don't
    // resolve types, scopes or imports here. That's the server's job.
    fn declaration(&self, before: &str, after: &str, local: bool) -> Option<Kind> {
        use Kind::*;
        let head = before.trim_start();
        if head.starts_with(['/', '*', '#']) || head.contains("//") {
            return None;
        }
        let tail = after.trim_start();
        let prev = head.split_whitespace().next_back().unwrap_or_default();
        if self.implementation
            && !head.contains('{')
            && (head.starts_with("impl ")
                || head.starts_with("impl<")
                || matches!(prev, "implements" | "extends" | "extension")
                || (head.contains(':')
                    && head
                        .split_whitespace()
                        .any(|w| matches!(w, "class" | "struct" | "enum" | "object"))))
        {
            return Some(Implementation);
        }
        if before.trim_end().ends_with(['.', ':']) {
            return None;
        }
        let kind = match prev {
            "fn" | "func" | "fun" | "def" | "function" | "macro_rules!" => Function,
            "struct" | "enum" | "class" | "trait" | "interface" | "protocol" | "type"
            | "typealias" | "union" | "namespace" | "object" => Type,
            "mod" => Module,
            "static" | "const" if !before.starts_with(char::is_whitespace) => Field,
            "mut" if head.trim_end().ends_with("let mut") => Binding,
            "let" | "var" | "val" | "const" | "for" => Binding,
            "return" | "throw" | "await" | "new" | "if" | "while" | "import" | "use" => {
                return None;
            }
            _ if local && !self.member && binding(head, tail) => Binding,
            _ if self.name.starts_with(char::is_uppercase)
                && head.is_empty()
                && (tail == ","
                    || tail.starts_with('{')
                    || tail.starts_with('(') && tail.ends_with(',')) =>
            {
                Variant
            }
            _ if tail.starts_with('(') && method(head, tail) => Function,
            _ if (tail.starts_with(": ") || tail.starts_with("?:") || tail.starts_with("= "))
                && (head.is_empty()
                    || head.starts_with("pub(")
                    || matches!(
                        prev,
                        "public" | "protected" | "private" | "readonly" | "pub"
                    )) =>
            {
                Field
            }
            _ => return None,
        };
        if self.implementation && (kind != Function || tail.ends_with(';')) {
            return None;
        }
        if kind == Binding && (!local || self.member || self.qualified) {
            return None;
        }
        Some(kind)
    }

    fn rank(&self, kind: Kind) -> u8 {
        use Kind::*;
        match kind {
            Implementation => 0,
            Module if self.module => 0,
            Binding if !self.module => 0,
            Function if self.call => 0,
            Field if !self.call => 0,
            Variant if self.qualified => 0,
            Type if !self.member => 0,
            Function | Field => 1,
            _ => 2,
        }
    }
}

// A simple import is useful evidence when several files export the same
// name. Use only a module name for ranking. Never open a path from source.
fn imported_from<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let line = line.trim_start();
    let (names, module) = if let Some(import) = line.strip_prefix("import ") {
        let (names, path) = import.split_once(" from ")?;
        let path = path.split(['\'', '"']).nth(1)?.rsplit('/').next()?;
        (names, path.split('.').next()?)
    } else if let Some(import) = line.strip_prefix("from ") {
        let (module, names) = import.split_once(" import ")?;
        (names, module.rsplit('.').next()?)
    } else {
        let import = line.strip_prefix("use ")?;
        let (path, names) = import
            .split_once("::{")
            .or_else(|| import.rsplit_once("::"))?;
        (names, path.rsplit("::").next()?)
    };
    (!module.is_empty() && names.split(|c| !identifier(c)).any(|word| word == name))
        .then_some(module)
}

fn binding(head: &str, tail: &str) -> bool {
    if tail.starts_with("::") {
        return false;
    }
    let head = head.trim_end();
    let pattern =
        head.starts_with("let ") || head.starts_with("for ") || head.starts_with("const ");
    (pattern && !head.contains('=') && head.ends_with(['(', '{', ',']))
        || (head.ends_with(['(', '|', ','])
            && (tail.starts_with([':', '|'])
                || tail.starts_with(") =>")
                || head.ends_with("catch (")))
        || tail.starts_with("=>") && !head.contains("::")
}

fn method(head: &str, tail: &str) -> bool {
    let head = head.trim_end();
    if head.contains(['=', '!', '"', '(', ')', '{', ';'])
        || head
            .split_whitespace()
            .any(|w| matches!(w, "for" | "while" | "match" | "if"))
    {
        return false;
    }
    tail.rsplit_once(')').is_some_and(|(_, rest)| {
        let rest = rest.trim_start();
        rest.starts_with(['{', ':']) || (!head.is_empty() && rest == ";")
    })
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Rank {
    not_imported: bool,
    kind: u8,
    other_file: bool,
    shared: Reverse<usize>,
    distance: u32,
}

struct Hit<'a> {
    path: &'a str,
    line: u32,
    text: &'a str,
    byte: usize,
    kind: Kind,
    rank: Rank,
}

fn consider<'a>(
    hits: &mut Vec<Hit<'a>>,
    query: &Query<'_>,
    symbol: &Symbol<'_>,
    path: &'a str,
    row: u32,
    text: &'a str,
) {
    let jump = &query.jump;
    let local = path == jump.path;
    if text.len() > 4096 || (local && row == jump.line) {
        return;
    }
    let Some((byte, kind)) = text.match_indices(symbol.name).find_map(|(at, _)| {
        let before = &text[..at];
        let after = &text[at + symbol.name.len()..];
        if before.ends_with(identifier) || after.starts_with(identifier) {
            return None;
        }
        let kind = symbol.declaration(before, after, local)?;
        if kind == Kind::Binding && row > jump.line {
            return None;
        }
        Some((at, kind))
    }) else {
        return;
    };
    let rank = Rank {
        not_imported: !symbol.origin.is_some_and(|module| {
            Path::new(path)
                .file_stem()
                .is_some_and(|stem| stem == module)
        }),
        kind: symbol.rank(kind),
        other_file: !local,
        shared: Reverse(
            path.split('/')
                .zip(jump.path.split('/'))
                .take_while(|(a, b)| a == b)
                .count(),
        ),
        distance: if local { jump.line.abs_diff(row) } else { 0 },
    };
    let i = hits.partition_point(|hit| hit.rank <= rank);
    if i < LIMIT {
        hits.insert(
            i,
            Hit {
                path,
                line: row,
                text,
                byte,
                kind,
                rank,
            },
        );
        hits.truncate(LIMIT);
    }
}

pub(super) async fn find(folder: &Folder, query: &Query<'_>, line: &str) -> Vec<Place> {
    let jump = &query.jump;
    let Some(mut symbol) = Symbol::at(line, jump.column, jump.implementation) else {
        return Vec::new();
    };
    if !symbol.member && !symbol.implementation {
        symbol.origin = query
            .text
            .lines()
            .find_map(|line| imported_from(line, symbol.name));
    }
    let mut hits = Vec::new();
    for (i, text) in query.text.lines().enumerate() {
        consider(&mut hits, query, &symbol, jump.path, i as u32 + 1, text);
    }
    let nearby = hits.first().is_some_and(|h| {
        h.rank.kind == 0 && symbol.origin.is_none() && !symbol.implementation && !symbol.member
    });
    let bytes = if nearby || symbol.name.len() == 1 {
        Vec::new()
    } else {
        grep(folder, query, symbol.name).await
    };
    let mut rest = bytes.as_slice();
    // With -z, paths may contain newlines. Git separates path and line
    // number with NULs, then ends the matched text with a newline.
    while let Some((path, tail)) = field(rest, 0) {
        let Some((row, tail)) = field(tail, 0) else {
            break;
        };
        let Some((text, tail)) = field(tail, b'\n') else {
            break;
        };
        rest = tail;
        if let (Ok(path), Ok(text), Some(row)) = (
            str::from_utf8(path),
            str::from_utf8(text),
            str::from_utf8(row).ok().and_then(|s| s.parse().ok()),
        ) && path != jump.path
        {
            consider(&mut hits, query, &symbol, path, row, text);
        }
    }
    // Excerpts and offsets come from the same bounded line, including
    // when the user has unsaved edits in the source file.
    let width = symbol.name.encode_utf16().count() as u32;
    hits.into_iter()
        .filter(|hit| hit.path == jump.path || folder.open(hit.path).is_ok())
        .map(|hit| {
            let text = Some(hit.text.trim().chars().take(180).collect());
            if hit.kind == Kind::Module
                && hit.text.trim_end().ends_with(';')
                && let Some(path) = module(folder, hit.path, symbol.name)
            {
                return Place {
                    path,
                    line: 1,
                    column: 1,
                    end_column: None,
                    text,
                };
            }
            let column = hit.text[..hit.byte].encode_utf16().count() as u32 + 1;
            Place {
                path: hit.path.to_owned(),
                line: hit.line,
                column,
                end_column: Some(column + width),
                text,
            }
        })
        .collect()
}

// For `mod name;`, prefer the source over the line that includes it.
fn module(folder: &Folder, parent: &str, name: &str) -> Option<String> {
    let path = Path::new(parent);
    let stem = path.file_stem()?.to_str()?;
    let mut dir = path.parent()?.to_owned();
    if !matches!(stem, "mod" | "lib" | "main") {
        dir.push(stem)
    }
    [format!("{name}.rs"), format!("{name}/mod.rs")]
        .into_iter()
        .find_map(|file| {
            let relative = dir
                .join(file)
                .to_str()?
                .replace(std::path::MAIN_SEPARATOR, "/");
            folder.open(&relative).ok().map(|_| relative)
        })
}

fn field(bytes: &[u8], end: u8) -> Option<(&[u8], &[u8])> {
    let at = bytes.iter().position(|&b| b == end)?;
    Some((&bytes[..at], &bytes[at + 1..]))
}

async fn grep(folder: &Folder, query: &Query<'_>, name: &str) -> Vec<u8> {
    let patterns = tools::patterns(query.tool);
    let mut args = vec![
        "grep",
        "-n",
        "-z",
        "-I",
        "-F",
        "--no-color",
        "--no-column",
        "--no-full-name",
        "--no-recurse-submodules",
        "--no-textconv",
        "--threads=2",
    ];
    if folder.is_git() {
        args.push("--untracked")
    } else {
        args.extend(["--no-index", "--exclude-standard"])
    }
    if !name.contains('$') {
        args.push("-w")
    }
    args.extend(["-e", name, "--"]);
    args.extend(patterns.iter().map(String::as_str));
    tokio::select! {
        biased;
        () = query.cancelled() => Vec::new(),
        result = tokio::time::timeout(Duration::from_secs(2), git::inspect_globs(&folder.root, &args, OUTPUT)) => match result {
            Ok(Ok(bytes)) if bytes.len() <= OUTPUT => bytes,
            _ => Vec::new(),
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::{fs, os::unix::fs::symlink};

    use super::*;
    use crate::code::language::Jump;

    #[tokio::test]
    async fn suggestions_respect_the_checkout_boundary_and_ignore_repository_helpers() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("checkout");
        fs::create_dir(&root).unwrap();
        let folder = Folder::new(root).unwrap();
        git::run(&folder.root, &["init", "--quiet", "--template="])
            .await
            .unwrap();
        for key in ["core.fsmonitor", "diff.source.textconv"] {
            git::run(
                &folder.root,
                &["config", "--local", key, "touch ran-helper"],
            )
            .await
            .unwrap();
        }
        fs::write(folder.root.join(".gitattributes"), "*.rs diff=source\n").unwrap();
        let text = "fn main() { launch() }";
        fs::write(folder.root.join("main.rs"), text).unwrap();
        fs::write(folder.root.join("inside.rs"), "pub fn launch() {}").unwrap();
        fs::write(dir.path().join("outside.rs"), "fn launch() { secret() }").unwrap();
        symlink("../outside.rs", folder.root.join("link.rs")).unwrap();
        let (_sender, stop) = tokio::sync::watch::channel(());
        let query = Query {
            jump: Jump {
                path: "main.rs",
                version: "",
                text: None,
                line: 1,
                column: 13,
                implementation: false,
                exact: false,
            },
            text,
            tool: "rust-analyzer",
            language: "rust",
            stop,
        };
        let places = find(&folder, &query, text).await;
        assert_eq!(places.len(), 1);
        assert_eq!(places[0].path, "inside.rs");
        assert!(!folder.root.join("ran-helper").exists());
    }
}
