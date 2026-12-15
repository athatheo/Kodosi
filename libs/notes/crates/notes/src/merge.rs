use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
};

use crate::{
    body::{self, Body, DONE, OPEN},
    book::PageEntry,
    diff,
    ink::{Ink, PAGE},
};

pub(crate) fn text(base: &str, mine: &str, theirs: &str) -> String {
    if mine == base || mine == theirs {
        return theirs.to_owned();
    }
    if theirs == base {
        return mine.to_owned();
    }
    let (base, mine, theirs) = (body::lines(base), body::lines(mine), body::lines(theirs));
    let (my, their) = (diff::changed(&base, &mine), diff::changed(&base, &theirs));
    let mut merged: Vec<String> = Vec::new();
    let (mut at, mut next_my, mut next_their) = (0, 0, 0);
    while next_my < my.len() || next_their < their.len() {
        let (first_my, first_their) = (next_my, next_their);
        let mut stretch = match (my.get(next_my), their.get(next_their)) {
            (Some((mine, _)), Some((theirs, _))) if comes_first(mine, theirs) => {
                next_my += 1;
                mine.clone()
            }
            (Some((mine, _)), None) => {
                next_my += 1;
                mine.clone()
            }
            (_, Some((theirs, _))) => {
                next_their += 1;
                theirs.clone()
            }
            (None, None) => break,
        };
        loop {
            if let Some((old, _)) = my.get(next_my)
                && overlaps(old, &stretch)
            {
                stretch = stretch.start.min(old.start)..stretch.end.max(old.end);
                next_my += 1;
            } else if let Some((old, _)) = their.get(next_their)
                && overlaps(old, &stretch)
            {
                stretch = stretch.start.min(old.start)..stretch.end.max(old.end);
                next_their += 1;
            } else {
                break;
            }
        }
        merged.extend(
            base[at..stretch.start]
                .iter()
                .map(|line| (*line).to_owned()),
        );
        let was = &base[stretch.clone()];
        let mine_there = side(&base, &mine, &my[first_my..next_my], &stretch);
        let theirs_there = side(&base, &theirs, &their[first_their..next_their], &stretch);
        if first_my == next_my {
            settle(was, was, &theirs_there, &mut merged);
        } else if first_their == next_their {
            settle(was, &mine_there, was, &mut merged);
        } else {
            settle(was, &mine_there, &theirs_there, &mut merged);
        }
        at = stretch.end;
    }
    merged.extend(base[at..].iter().map(|line| (*line).to_owned()));
    merged.join("\n")
}

fn comes_first(one: &Range<usize>, other: &Range<usize>) -> bool {
    one.start < other.start || (one.start == other.start && one.is_empty())
}

fn overlaps(one: &Range<usize>, other: &Range<usize>) -> bool {
    match (one.is_empty(), other.is_empty()) {
        (true, true) => one.start == other.start,
        (true, false) => (other.start + 1..other.end).contains(&one.start),
        (false, true) => (one.start + 1..one.end).contains(&other.start),
        (false, false) => one.start < other.end && other.start < one.end,
    }
}

fn side<'a>(
    base: &[&'a str],
    lines: &[&'a str],
    changes: &[(Range<usize>, Range<usize>)],
    stretch: &Range<usize>,
) -> Vec<&'a str> {
    let mut there = Vec::new();
    let mut at = stretch.start;
    for (old, new) in changes {
        there.extend(&base[at..old.start]);
        there.extend(&lines[new.clone()]);
        at = old.end;
    }
    there.extend(&base[at..stretch.end]);
    there
}

fn settle(base: &[&str], mine: &[&str], theirs: &[&str], merged: &mut Vec<String>) {
    let mut take = |lines: &[&str]| merged.extend(lines.iter().map(|line| (*line).to_owned()));
    if mine == base || mine == theirs {
        take(theirs);
    } else if theirs == base {
        take(mine);
    } else if base.len() == mine.len() && mine.len() == theirs.len() {
        for ((base, mine), theirs) in base.iter().zip(mine).zip(theirs) {
            line(base, mine, theirs, merged);
        }
    } else {
        let mut kept: Vec<String> = theirs
            .iter()
            .filter(|line| !base.contains(line) || mine.contains(line))
            .map(|line| (*line).to_owned())
            .collect();
        for line in mine {
            if base.contains(line) || theirs.contains(line) {
                continue;
            }
            let twin = body::task(line).and_then(|task| {
                let twin = kept.iter_mut().find(|other| {
                    body::task(other).is_some_and(|other| other.words == task.words)
                })?;
                Some((task.done, twin))
            });
            match twin {
                Some((done, twin)) if done || base.contains(&twin.as_str()) => {
                    (*line).clone_into(twin);
                }
                Some(_) => {}
                None => kept.push((*line).to_owned()),
            }
        }
        merged.extend(kept);
    }
}

fn line(base: &str, mine: &str, theirs: &str, merged: &mut Vec<String>) {
    let parts = |line| {
        body::task(line).map_or(("", None, line), |task| {
            (task.indent, Some(task.done), task.words)
        })
    };
    let (was, my, their) = (parts(base), parts(mine), parts(theirs));
    let indent = if my.0 == was.0 { their.0 } else { my.0 };
    let state = if my.1 == was.1 { their.1 } else { my.1 };
    let words = if my.2 == was.2 || my.2 == their.2 {
        their.2
    } else if their.2 == was.2 {
        my.2
    } else {
        merged.push(theirs.to_owned());
        merged.push(mine.to_owned());
        return;
    };
    merged.push(match state {
        None => words.to_owned(),
        Some(false) => format!("{indent}{OPEN}{words}"),
        Some(true) => format!("{indent}{DONE}{words}"),
    });
}

pub(crate) fn body(base: &Body, mine: &Body, theirs: &Body) -> Body {
    let mut merged = Body {
        text: text(&base.text, &mine.text, &theirs.text),
        ink: BTreeMap::new(),
        files: BTreeMap::new(),
    };
    let ids: BTreeSet<&String> = mine.ink.keys().chain(theirs.ink.keys()).collect();
    for id in ids {
        let mut ink = match (mine.ink.get(id), theirs.ink.get(id)) {
            (Some(mine), Some(theirs)) => drawing(base.ink.get(id), mine, theirs),
            (Some(only), None) | (None, Some(only))
                if (id == PAGE || id.starts_with("file:")) && base.ink.contains_key(id) =>
            {
                drawing(base.ink.get(id), only, &Ink::default())
            }
            (Some(only), None) | (None, Some(only)) => only.clone(),
            (None, None) => continue,
        };
        if id == PAGE && mine.text != theirs.text && !ink.strokes.is_empty() {
            let mut anchors = BTreeMap::new();
            for source in [mine, theirs] {
                let Some(layer) = source.ink.get(PAGE) else {
                    continue;
                };
                let rows =
                    (source.text != merged.text).then(|| diff::rows(&source.text, &merged.text));
                for stroke in &layer.strokes {
                    if let Some(row) = stroke.row {
                        if let Some(moved) = &rows {
                            anchors.entry(stroke.id).or_insert_with(|| moved(row));
                        } else {
                            anchors.insert(stroke.id, row);
                        }
                    }
                }
            }
            for stroke in &mut ink.strokes {
                stroke.row = anchors.get(&stroke.id).copied();
            }
        }
        merged.ink.insert(id.clone(), ink);
    }
    let file_ids: BTreeSet<&String> = mine.files.keys().chain(theirs.files.keys()).collect();
    for id in file_ids {
        let file = match (mine.files.get(id), theirs.files.get(id)) {
            (Some(mine), Some(_)) => mine.clone(),
            (Some(only), None) | (None, Some(only)) => only.clone(),
            (None, None) => continue,
        };
        merged.files.insert(id.clone(), file);
    }
    merged.tidy();
    merged
}

pub(crate) fn shared(one: &Body, other: &Body) -> Body {
    let (ones, others) = (one.lines(), other.lines());
    let both: Vec<&str> = diff::kept(&ones, &others)
        .into_iter()
        .map(|(line, _)| ones[line])
        .collect();
    Body {
        text: both.join("\n"),
        ink: BTreeMap::new(),
        files: BTreeMap::new(),
    }
}

fn drawing(base: Option<&Ink>, mine: &Ink, theirs: &Ink) -> Ink {
    if base == Some(mine) || theirs == mine {
        return theirs.clone();
    }
    if base == Some(theirs) {
        return mine.clone();
    }
    let ids = |strokes: &[crate::Stroke]| strokes.iter().map(|s| s.id).collect::<BTreeSet<_>>();
    let old = base.map(|b| ids(&b.strokes)).unwrap_or_default();
    let my = ids(&mine.strokes);
    let their = ids(&theirs.strokes);
    let mut before = BTreeMap::new();
    let mut pending = Vec::new();
    for stroke in &mine.strokes {
        if their.contains(&stroke.id) {
            if !pending.is_empty() {
                before.insert(stroke.id, std::mem::take(&mut pending));
            }
        } else if !old.contains(&stroke.id) {
            pending.push(stroke.clone());
        }
    }
    let mut strokes = Vec::new();
    for stroke in &theirs.strokes {
        if let Some(new) = before.remove(&stroke.id) {
            strokes.extend(new);
        }
        if !old.contains(&stroke.id) || my.contains(&stroke.id) {
            strokes.push(stroke.clone());
        }
    }
    strokes.extend(pending);
    let paper = match base.and_then(|b| b.paper) {
        was if mine.paper == was => theirs.paper,
        _ => mine.paper,
    };
    let sketch = if mine.sketch.as_ref() == base.and_then(|b| b.sketch.as_ref()) {
        &theirs.sketch
    } else {
        &mine.sketch
    };
    Ink {
        height: mine.height.max(theirs.height),
        strokes,
        parts: Vec::new(),
        sketch: sketch.clone(),
        paper,
    }
}

pub(crate) fn pages(
    base: &[PageEntry],
    mine: &[PageEntry],
    theirs: &[PageEntry],
) -> Vec<PageEntry> {
    if mine == base || mine == theirs {
        return theirs.to_vec();
    }
    if theirs == base {
        return mine.to_vec();
    }
    let find = |list: &[PageEntry], id: &str| list.iter().find(|page| page.id == id).cloned();
    let mut merged = Vec::new();
    for their in theirs {
        let was = find(base, &their.id);
        match find(mine, &their.id) {
            Some(my) => {
                let created_at = match (my.created_at, their.created_at) {
                    (0, other) | (other, 0) => other,
                    (a, b) => a.min(b),
                };
                let updated_at = my.updated_at.max(their.updated_at);
                let pinned = if was.as_ref().is_some_and(|was| was.pinned == my.pinned) {
                    their.pinned
                } else {
                    my.pinned
                };
                let kind = if was.as_ref().is_some_and(|was| was.kind == my.kind) {
                    their.kind
                } else {
                    my.kind
                };
                let category = if was.as_ref().is_some_and(|was| was.category == my.category) {
                    their.category.clone()
                } else {
                    my.category
                };
                merged.push(PageEntry {
                    id: my.id,
                    name: if was.as_ref().is_some_and(|was| was.name == my.name) {
                        their.name.clone()
                    } else {
                        my.name
                    },
                    kind,
                    created_at,
                    updated_at,
                    pinned,
                    category,
                });
            }
            None if was.as_ref() == Some(their) => {}
            None => merged.push(their.clone()),
        }
    }
    for (at, my) in mine.iter().enumerate() {
        if merged.iter().any(|page| page.id == my.id) {
            continue;
        }
        let was = find(base, &my.id);
        if was.as_ref() == Some(my) {
            continue;
        }
        let place = mine[..at]
            .iter()
            .rev()
            .find_map(|before| merged.iter().position(|page| page.id == before.id))
            .map_or(if at == 0 { 0 } else { merged.len() }, |before| before + 1);
        merged.insert(place, my.clone());
    }
    merged
}

pub(crate) fn categories(base: &[String], mine: &[String], theirs: &[String]) -> Vec<String> {
    if mine == base || mine == theirs {
        return theirs.to_vec();
    }
    if theirs == base {
        return mine.to_vec();
    }
    let mut merged: Vec<String> = theirs
        .iter()
        .filter(|cat| !base.contains(cat) || mine.contains(cat))
        .cloned()
        .collect();
    for cat in mine {
        if !merged.contains(cat) && !base.contains(cat) {
            merged.push(cat.clone());
        }
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{book::Kind, ink::Stroke};

    #[test]
    fn edits_in_different_places_both_stay() {
        let base = "Finish the total\n[ ] Fix the total\n[ ] Ask Leo\nA thought";
        let mine = "Finish the total\n[x] Fix the total\n[ ] Ask Leo\nA thought";
        let theirs = "Finish the total\n[ ] Fix the total\n[ ] Ask Leo\nA thought\nAnother thought";
        assert_eq!(
            text(base, mine, theirs),
            "Finish the total\n[x] Fix the total\n[ ] Ask Leo\nA thought\nAnother thought"
        );
    }

    #[test]
    fn a_tick_and_a_rewrite_of_one_task_merge() {
        assert_eq!(
            text("[ ] Ask Leo", "[x] Ask Leo", "[ ] Ask Leo and Ana"),
            "[x] Ask Leo and Ana"
        );
        assert_eq!(
            text("Ask Leo", "[ ] Ask Leo", "Ask Leo today"),
            "[ ] Ask Leo today"
        );
    }

    #[test]
    fn two_rewrites_of_one_line_keep_both() {
        assert_eq!(
            text("a\nb\nc", "a\nmine\nc", "a\ntheirs\nc"),
            "a\ntheirs\nmine\nc"
        );
    }

    #[test]
    fn a_line_that_one_side_deleted_stays_deleted() {
        assert_eq!(text("a\nb\nc", "a\nc", "a\nb\nc\nd"), "a\nc\nd");
        assert_eq!(
            text("a\nb\nc", "a\nb changed\nc", "a\nc"),
            "a\nb changed\nc"
        );
        assert_eq!(text("a\nb\nc\nd", "a\nd", "a\nc\nd"), "a\nd");
    }

    #[test]
    fn a_task_that_both_added_and_one_ticked_is_one_done_task() {
        assert_eq!(
            text("Today", "Today\n[x] Ask Leo", "Today\n[ ] Ask Leo"),
            "Today\n[x] Ask Leo"
        );
        assert_eq!(
            text("Today", "Today\n[ ] Ask Leo", "Today\n[x] Ask Leo\nMore"),
            "Today\n[x] Ask Leo\nMore"
        );
    }

    fn stroke(id: u64) -> Stroke {
        Stroke {
            id: crate::StrokeId(id),
            width: 8,
            points: [0, 0, 0].into(),
            subunits: None,
            row: None,
            tool: None,
            color: None,
        }
    }

    fn ink(ids: &[u64]) -> Ink {
        Ink {
            height: 200,
            strokes: ids.iter().copied().map(stroke).collect(),
            parts: Vec::new(),
            sketch: None,
            paper: None,
        }
    }

    fn sketch(ids: &[u64]) -> Body {
        Body {
            text: "![](ink:s)".to_owned(),
            ink: BTreeMap::from([("s".to_owned(), ink(ids))]),
            files: BTreeMap::new(),
        }
    }

    #[test]
    fn merging_any_pair_of_offline_erasures_and_additions_never_revives_or_duplicates_ink() {
        let ids = |mask: u8| {
            (0..4)
                .filter(|i| mask & (1 << i) != 0)
                .collect::<Vec<u64>>()
        };
        let before = 0b0011;
        let base = sketch(&ids(before));
        for left in 0..16 {
            for right in 0..16 {
                let merged = body(&base, &sketch(&ids(left)), &sketch(&ids(right)));
                let mut actual = merged.ink["s"]
                    .strokes
                    .iter()
                    .map(|s| s.id.0)
                    .collect::<Vec<_>>();
                actual.sort_unstable();
                let retained = before & left & right;
                let added = !before & (left | right);
                assert_eq!(
                    actual,
                    ids(retained | added),
                    "left {left:b}, right {right:b}"
                );
            }
        }
    }

    #[test]
    fn strokes_from_two_devices_all_stay_and_an_erased_one_stays_erased() {
        let merged = body(&sketch(&[1, 2]), &sketch(&[2, 3]), &sketch(&[1, 2, 4]));
        let ids: Vec<u64> = merged.ink["s"]
            .strokes
            .iter()
            .map(|stroke| stroke.id.0)
            .collect();
        assert_eq!(ids, [2, 4, 3]);
    }

    #[test]
    fn a_drawing_goes_when_its_line_goes() {
        let mut gone = sketch(&[1]);
        gone.text = String::new();
        assert!(body(&sketch(&[1]), &gone, &sketch(&[1])).ink.is_empty());
    }

    #[test]
    fn handwriting_follows_its_row_through_a_concurrent_text_insert_and_undo() {
        let mut base = Body {
            text: "Plan\nRoof".into(),
            ink: BTreeMap::from([(PAGE.to_owned(), ink(&[1]))]),
            ..Body::default()
        };
        base.ink.get_mut(PAGE).unwrap().strokes[0].row = Some(1);
        let insert = serde_json::from_value::<crate::Changes>(serde_json::json!({
            "text":{"at":0,"remove":0,"insert":"Studio\n"},
            "ink":{"page:":{"height":200,"rows":[[1,2]]}}
        }))
        .unwrap();
        let typed = insert.apply(base.clone()).unwrap();
        assert_eq!(typed.ink[PAGE].strokes[0].row, Some(2));
        let mut written = base.clone();
        written.ink.get_mut(PAGE).unwrap().strokes.push(Stroke {
            row: Some(1),
            ..stroke(2)
        });
        for (a, b) in [(&typed, &written), (&written, &typed)] {
            let mut merged = body(&base, a, b);
            assert_eq!(merged.text, "Studio\nPlan\nRoof");
            assert_eq!(merged.ink[PAGE].strokes.len(), 2);
            assert!(merged.ink[PAGE].strokes.iter().all(|s| s.row == Some(2)));
            merged.replace_text(base.text.clone());
            assert_eq!(merged, written);
        }
    }

    #[test]
    fn a_pen_only_page_survives_sync_without_a_markdown_placeholder() {
        let mut pen = Body::default();
        let mut layer = ink(&[1]);
        layer.strokes[0].row = Some(0);
        layer.paper = Some(crate::Paper::Narrow);
        pen.ink.insert(PAGE.to_owned(), layer);
        let typed = Body {
            text: "\nTyped below".into(),
            ..Body::default()
        };
        let merged = body(&Body::default(), &pen, &typed);
        assert_eq!(merged.text, typed.text);
        assert_eq!(merged.ink, pen.ink);
        assert!(body(&pen, &Body::default(), &pen).ink.is_empty());
    }

    #[test]
    fn revising_or_removing_a_sketch_never_overwrites_concurrent_pen_marks() {
        let change = |body: Body, edit: serde_json::Value| {
            serde_json::from_value::<crate::Changes>(serde_json::json!({"ink": {"s": edit}}))
                .unwrap()
                .apply(body)
                .unwrap()
        };
        let roof = |d: &str| serde_json::json!({"height": 200, "sketch": [{"d":d, "rgb":12, "tenths":15}]});
        let base = change(sketch(&[1]), roof("M0 90L100 25"));
        let pen = change(
            base.clone(),
            serde_json::json!({"height": 200, "insert": [[1, stroke(2)]]}),
        );
        assert_eq!(pen.ink["s"].sketch, base.ink["s"].sketch);
        for edit in [
            roof("M0 90L100 50"),
            serde_json::json!({"height":200, "sketch":[]}),
        ] {
            let revised = change(base.clone(), edit);
            for (mine, theirs) in [(&revised, &pen), (&pen, &revised)] {
                let merged = body(&base, mine, theirs);
                assert_eq!(merged.ink["s"].sketch, revised.ink["s"].sketch);
                assert_eq!(merged.ink["s"].strokes, [stroke(1), stroke(2)]);
            }
        }
    }

    #[test]
    fn erasing_all_marks_on_a_picture_keeps_only_concurrent_additions() {
        let mut picture = Body {
            text: "![](file:studio)".into(),
            files: BTreeMap::from([(
                "studio".into(),
                crate::FileMeta {
                    name: "studio.svg".into(),
                    mime: "image/svg+xml".into(),
                    size: 120,
                    local_path: None,
                },
            )]),
            ..Body::default()
        };
        let bare = picture.clone();
        let key = "file:studio";
        picture.ink.insert(key.into(), ink(&[1]));
        let mut annotated = picture.clone();
        annotated.ink.insert(key.into(), ink(&[1, 2]));
        for (mine, theirs) in [(&bare, &annotated), (&annotated, &bare)] {
            let merged = body(&picture, mine, theirs);
            assert_eq!(merged.text, bare.text);
            assert_eq!(merged.files, bare.files);
            assert_eq!(merged.ink[key].strokes, [stroke(2)]);
        }
        assert_eq!(body(&picture, &bare, &picture), bare);
        let gone = Body::default();
        assert_eq!(body(&picture, &gone, &annotated), gone);
    }

    fn page(id: &str, name: &str) -> PageEntry {
        PageEntry {
            id: id.to_owned(),
            name: name.to_owned(),
            kind: Kind::Notes,
            created_at: 0,
            updated_at: 0,
            pinned: false,
            category: String::new(),
        }
    }

    #[test]
    fn pages_added_on_two_devices_both_stay_and_a_removed_one_stays_removed() {
        let base = [page("a", "Launch"), page("b", "Ideas")];
        let mine = [page("a", "Launch week"), page("c", "Mine")];
        let theirs = [page("a", "Launch"), page("b", "Ideas"), page("d", "Theirs")];
        assert_eq!(
            pages(&base, &mine, &theirs),
            [
                page("a", "Launch week"),
                page("c", "Mine"),
                page("d", "Theirs")
            ]
        );
    }
}
