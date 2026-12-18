use std::collections::HashMap;

use document::{
    Assets, CONTRACT, Document, Effect, Format, Frame, Input, Refused, ToClient, ToDocument,
    Viewer, contract,
};
use serde_json::{Value, json};

use crate::{Change, Model, Plain, diff, lines::Text};

fn read(file: &str) -> Model {
    Plain::read(file.as_bytes(), &mut Assets::default()).unwrap()
}

fn lines(model: &Model) -> Vec<String> {
    Text::new(&model.doc)
        .lines()
        .into_iter()
        .map(str::to_owned)
        .collect()
}

fn apply(model: &mut Model, change: Change) -> Result<Change, Refused> {
    Plain::apply(model, change, &[], &mut Assets::default())
}

fn ops(model: &mut Model, ops: Value) -> Result<Change, Refused> {
    apply(
        model,
        Change::Ops {
            ops: serde_json::from_value(ops).unwrap(),
        },
    )
}

fn saved(model: &Model, file: &str) -> String {
    String::from_utf8(Plain::write(model, file.as_bytes(), &Assets::default()).unwrap()).unwrap()
}

fn merged(model: &mut Model, base: &str, written: &str) {
    for change in Plain::compare(&read(base), &read(written)) {
        drop(apply(model, change));
    }
}

#[test]
fn a_file_keeps_its_bytes_through_a_read_and_a_write() {
    for file in [
        "a\nb\n",
        "a\r\nb\r\n",
        "\u{feff}name: x\r\nlist:\r\n  - one",
        "a\r\nb\nc\n",
        "{\n  \"κλειδί\": \"日本\"\n}",
        "",
        "\u{feff}",
        "one\n\n\n",
    ] {
        assert_eq!(saved(&read(file), file), file);
    }
}

#[test]
fn a_save_keeps_the_mark_the_line_endings_and_the_last_line_ending() {
    for mark in ["", "\u{feff}"] {
        for newline in ["\n", "\r\n"] {
            for ending in ["", newline] {
                let file = format!("{mark}a: 1{newline}b: 2{ending}");
                let mut model = read(&file);
                ops(
                    &mut model,
                    json!([{ "op": "insertLines", "text": "c: 3\nd: 4\n" }]),
                )
                .unwrap();
                let expected = format!("{mark}a: 1{newline}b: 2{newline}c: 3{newline}d: 4{ending}");
                assert_eq!(saved(&model, &file), expected);
            }
        }
    }
}

#[test]
fn a_file_that_is_not_utf8_neither_opens_live_nor_reads() {
    assert!(Plain::opens(b"caf\xe9\n").is_err());
    assert!(Plain::read(b"caf\xe9\n", &mut Assets::default()).is_err());
    assert!(Plain::opens("\u{feff}café\n".as_bytes()).is_ok());
}

#[test]
fn an_outside_write_keeps_what_a_person_changed_elsewhere() {
    let base = "one\ntwo\nthree\nfour\nfive\nsix\n";
    let mut model = read(base);
    ops(
        &mut model,
        json!([{ "op": "replaceText", "find": "five", "with": "FIVE" }]),
    )
    .unwrap();
    merged(
        &mut model,
        base,
        "zero\none\n2\nthree\nfour\nfive\nsix\nseven\n",
    );
    assert_eq!(
        lines(&model),
        ["zero", "one", "2", "three", "four", "FIVE", "six", "seven"]
    );
}

fn viewer(name: &str) -> Viewer {
    Viewer {
        id: name.to_owned(),
        name: name.to_owned(),
        can_edit: true,
    }
}

fn message(document: &mut Document<Plain>, message: &ToDocument) -> Vec<Effect> {
    document.step(Input::Message {
        pipe: 1,
        frame: contract::encode_message(message),
    })
}

#[test]
fn moved_carets_reach_returning_readers_without_echoing_unchanged_positions() {
    let mut document = Document::<Plain>::open(b"abc".to_vec(), 7, HashMap::new()).unwrap();
    let join = |document: &mut Document<Plain>, pipe, name: &str| {
        document.step(Input::Connected {
            recovery: false,
            pipe,
            viewer: viewer(name),
        });
        document.step(Input::Message {
            pipe,
            frame: contract::encode_message(&ToDocument::Join {
                contract: CONTRACT,
                client: name.to_owned(),
                epoch: 0,
                rev: 0,
                fresh: true,
            }),
        })
    };
    join(&mut document, 1, "ana");
    join(&mut document, 2, "ben");
    let point = |document: &mut Document<Plain>, rev, at| {
        document.step(Input::Message {
            pipe: 2,
            frame: contract::encode_message(&ToDocument::Place {
                rev,
                body: json!({"from": at, "to": at}),
            }),
        })
    };
    assert!(!point(&mut document, 0, 2).is_empty());
    message(
        &mut document,
        &ToDocument::Change {
            seq: 1,
            base: 0,
            body: json!({"kind":"steps","steps":[{
                "stepType":"replace", "from":2, "to":2,
                "slice":{"content":[{"type":"text","text":"🌍"}]}
            }]}),
        },
    );
    assert_eq!(document.rev(), 1);
    let effects = join(&mut document, 3, "cam");
    let joined = effects.iter().find_map(|effect| match effect {
        Effect::Send { to, frame, .. } if to.contains(&3) => {
            contract::decode::<ToClient>(frame).ok()
        }
        _ => None,
    });
    let Some(Frame::Message(ToClient::Joined { peers, .. })) = joined else {
        panic!("the reader did not join");
    };
    let ben = peers.iter().find(|peer| peer.id == "ben").unwrap();
    assert_eq!(ben.place, json!({"from":4, "to":4}));
    assert!(point(&mut document, 0, 2).is_empty());
    assert!(point(&mut document, 1, 4).is_empty());
    assert!(matches!(point(&mut document, 1, 2).as_slice(),
        [Effect::Send { to, .. }] if to.len() == 2 && to.contains(&1) && to.contains(&3)));
}

#[test]
fn an_outside_write_merges_from_the_saved_state_that_its_writer_read() {
    let original = "title\nb\nc\nd\n";
    let mut document =
        Document::<Plain>::open(original.as_bytes().to_vec(), 1, HashMap::new()).unwrap();
    document.step(Input::Connected {
        recovery: false,
        pipe: 1,
        viewer: viewer("ana"),
    });
    message(
        &mut document,
        &ToDocument::Join {
            contract: CONTRACT,
            client: "ana".to_owned(),
            epoch: 0,
            rev: 0,
            fresh: true,
        },
    );
    let mut retitled = |seq, base, title: &str| {
        message(
            &mut document,
            &ToDocument::Change {
                seq,
                base,
                body: json!({
                    "kind": "ops",
                    "ops": [{ "op": "replaceLines", "from": 1, "text": title }],
                }),
            },
        );
    };
    retitled(1, 0, "saved title");
    retitled(2, 1, "newest title");
    document.step(Input::Saved { rev: 1 });
    document.step(Input::FileChanged {
        file: b"saved title\nb\nc\nd\nwritten\n".to_vec(),
        writer: "script".to_owned(),
    });
    assert_eq!(
        lines(document.model()),
        ["newest title", "b", "c", "d", "written"]
    );
}

#[test]
fn consecutive_outside_writes_after_an_unsaved_local_edit_do_not_corrupt_or_stall() {
    let original = b"one\ntwo\nthree\n".to_vec();
    let mut document = Document::<Plain>::open(original.clone(), 1, HashMap::new()).unwrap();
    document.step(Input::Connected {
        recovery: false,
        pipe: 1,
        viewer: viewer("ana"),
    });
    message(
        &mut document,
        &ToDocument::Join {
            contract: CONTRACT,
            client: "ana".to_owned(),
            epoch: 0,
            rev: 0,
            fresh: true,
        },
    );
    let mut effects = message(
        &mut document,
        &ToDocument::Change {
            seq: 1,
            base: 0,
            body: json!({
                "kind": "ops",
                "ops": [{ "op": "insertLines", "after": 0, "text": "local A\nlocal B\nlocal C" }],
            }),
        },
    );
    let first = document.step(Input::FileChanged {
        file: b"one\ntwo edited first\nthree\n".to_vec(),
        writer: "script".to_owned(),
    });
    assert!(first.contains(&Effect::FileTaken));
    effects.extend(first);
    effects.extend(message(
        &mut document,
        &ToDocument::Change {
            seq: 2,
            base: 2,
            body: json!({"kind":"ops","ops":[{"op":"replaceLines","from":5,"text":"FINAL"}]}),
        },
    ));
    let records = effects
        .into_iter()
        .filter_map(|effect| match effect {
            Effect::Append(bytes) => Some(bytes),
            _ => None,
        })
        .collect::<Vec<_>>();
    let mut restored = Document::<Plain>::restore(
        original,
        document::Restored {
            epoch: 1,
            ..document::Restored::default()
        },
        &records,
    )
    .unwrap();
    let unchanged = restored.step(Input::FileChanged {
        file: b"one\ntwo edited first\nthree\n".to_vec(),
        writer: "script".to_owned(),
    });
    assert_eq!(unchanged, [Effect::FileTaken]);
    assert_eq!(lines(restored.model())[4], "FINAL");
    for document in [&mut document, &mut restored] {
        let second = document.step(Input::FileChanged {
            file: b"one\ntwo edited first\nthree edited second\n".to_vec(),
            writer: "script".to_owned(),
        });
        assert!(second.contains(&Effect::FileTaken));
        assert_eq!(
            lines(document.model()),
            [
                "local A",
                "local B",
                "local C",
                "one",
                "FINAL",
                "three edited second",
            ]
        );
    }
}

fn common(old: &[u8], new: &[u8]) -> usize {
    let mut table = vec![vec![0; new.len() + 1]; old.len() + 1];
    for (row, one) in old.iter().enumerate() {
        for (column, other) in new.iter().enumerate() {
            table[row + 1][column + 1] = if one == other {
                table[row][column] + 1
            } else {
                table[row][column + 1].max(table[row + 1][column])
            };
        }
    }
    table[old.len()][new.len()]
}

#[test]
fn a_diff_keeps_as_many_lines_as_the_texts_share_and_its_stretches_make_the_new_text() {
    let mut seed = 7_u64;
    let mut next = |below: u64| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        u8::try_from((seed >> 33) % below).unwrap()
    };
    for _ in 0..200 {
        let old = Vec::from_fn(usize::from(next(30)), |_| next(4));
        let new = Vec::from_fn(usize::from(next(30)), |_| next(4));
        let kept = diff::kept(&old, &new);
        assert_eq!(kept.len(), common(&old, &new), "{old:?} {new:?}");
        assert!(kept.iter().all(|(at, to)| old[*at] == new[*to]));
        assert!(
            kept.windows(2)
                .all(|pair| pair[0].0 < pair[1].0 && pair[0].1 < pair[1].1)
        );
        let mut rebuilt: Vec<u8> = Vec::new();
        let mut at = 0;
        for (from, to) in diff::changed(&old, &new) {
            rebuilt.extend(&old[at..from.start]);
            rebuilt.extend(&new[to]);
            at = from.end;
        }
        rebuilt.extend(&old[at..]);
        assert_eq!(rebuilt, new);
    }
}
