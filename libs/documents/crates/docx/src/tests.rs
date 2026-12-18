use std::{collections::BTreeMap, io::Write as _, path::Path};

use document::{Assets, Format, Ordered, Refused};
use package::Package;
use serde_json::{Value, json};

use crate::{Change, Docx, Model, Op, Query, model::schema};

const WORD_MAIN: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

fn docx_file(body: &str) -> Vec<u8> {
    let document = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="{WORD_MAIN}"><w:body>{body}<w:sectPr><w:pgSz w:w="11906" w:h="16838"/></w:sectPr></w:body></w:document>"#
    );
    let relations = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"></Relationships>"#;
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, bytes) in [
        ("[Content_Types].xml", "<Types/>"),
        ("word/document.xml", document.as_str()),
        ("word/_rels/document.xml.rels", relations),
        ("word/settings.xml", "<settings   keep=\"exact bytes\"/>"),
    ] {
        writer.start_file(name, options).unwrap();
        writer.write_all(bytes.as_bytes()).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn read(file: &[u8]) -> Model {
    Docx::read(file, &mut Assets::default()).unwrap()
}

fn part(file: &[u8], name: &str) -> String {
    Package::open(file).unwrap().text(name).unwrap()
}

fn applied(model: &mut Model, change: Change) -> Result<Change, Refused> {
    Docx::apply(model, change, &[], &mut Assets::default())
}

fn steps_of(model: &mut Model, ops: Vec<Op>) -> Vec<Value> {
    let change = Change::Ops {
        ops,
        track: false,
        author: String::new(),
    };
    match applied(model, change).unwrap() {
        Change::Steps { steps, .. } => steps,
        other => panic!("{other:?}"),
    }
}

fn saved(model: &Model, file: &[u8]) -> Vec<u8> {
    Docx::write(model, file, &Assets::default()).unwrap()
}

fn blocks(model: &Model) -> Vec<Value> {
    let answer = Docx::query(model, Query::Read { block: None });
    answer.0["blocks"].as_array().unwrap().clone()
}

fn first_id(model: &Model) -> String {
    blocks(model)[0]["id"].as_str().unwrap().to_owned()
}

fn stepped(model: &mut Model, steps: Vec<Value>) {
    let change = Change::Steps {
        steps,
        touched: Vec::new(),
        keep: BTreeMap::default(),
        sources: BTreeMap::default(),
    };
    applied(model, change).unwrap();
}

fn starts(model: &Model) -> Vec<usize> {
    let mut position = 0;
    model
        .doc
        .content()
        .children()
        .iter()
        .map(|block| {
            let start = position;
            position += block.node_size();
            start
        })
        .collect()
}

fn drawing(id: u32) -> String {
    format!(
        concat!(
            r#"<w:drawing><wp:inline xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing">"#,
            r#"<wp:extent cx="952500" cy="952500"/><wp:docPr id="{id}" name="Picture {id}"/>"#,
            r#"<a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture">"#,
            r#"<a:blip xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" r:embed="rId9"/>"#,
            r#"</a:graphicData></a:graphic></wp:inline></w:drawing>"#,
        ),
        id = id
    )
}

fn with_picture(body: &str, picture: &[u8]) -> Vec<u8> {
    let types =
        r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"></Types>"#;
    let relations = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId9" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/image1.png"/></Relationships>"#;
    let parts = package::Parts::from([
        (
            "[Content_Types].xml".to_owned(),
            Some(types.as_bytes().to_vec()),
        ),
        (
            "word/_rels/document.xml.rels".to_owned(),
            Some(relations.as_bytes().to_vec()),
        ),
        ("word/media/image1.png".to_owned(), Some(picture.to_vec())),
    ]);
    package::rewrite(&docx_file(body), &parts).unwrap()
}

const THREE: &str = r#"<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Title</w:t></w:r></w:p><w:p w:rsidR="00AB"><w:r><w:rPr><w:rFonts w:ascii="Arial"/><w:b/><w:lang w:val="el-GR"/></w:rPr><w:t xml:space="preserve">bold words </w:t></w:r><w:r><w:t>and plain</w:t></w:r><w:bookmarkStart w:id="1" w:name="x"/></w:p><w:p><w:r><w:t>Last</w:t></w:r></w:p>"#;

#[test]
fn no_edit_means_the_same_bytes() {
    let file = docx_file(THREE);
    let model = read(&file);
    assert_eq!(saved(&model, &file), file);
}

#[test]
fn one_edit_changes_one_block_and_nothing_else() {
    let file = docx_file(THREE);
    let mut model = read(&file);
    let last = blocks(&model)[2]["id"].as_str().unwrap().to_owned();
    steps_of(
        &mut model,
        vec![Op::ReplaceText {
            find: "Last".to_owned(),
            with: "Final".to_owned(),
            block: Some(last),
            all: false,
        }],
    );
    let new_file = saved(&model, &file);
    let old_xml = part(&file, "word/document.xml");
    let new_xml = part(&new_file, "word/document.xml");
    assert_eq!(
        new_xml,
        old_xml.replace(
            "<w:p><w:r><w:t>Last</w:t></w:r></w:p>",
            r#"<w:p><w:r><w:t xml:space="preserve">Final</w:t></w:r></w:p>"#
        )
    );
    assert_eq!(
        part(&new_file, "word/settings.xml"),
        part(&file, "word/settings.xml")
    );
}

#[test]
fn an_edit_keeps_what_the_tree_does_not_show() {
    let file = docx_file(THREE);
    let mut model = read(&file);
    steps_of(
        &mut model,
        vec![Op::ReplaceText {
            find: "bold words".to_owned(),
            with: "heavy text".to_owned(),
            block: None,
            all: false,
        }],
    );
    let xml = part(&saved(&model, &file), "word/document.xml");
    assert!(xml.contains(r#"<w:rFonts w:ascii="Arial"/><w:b/><w:lang w:val="el-GR"/>"#));
    assert!(xml.contains(r#"<w:bookmarkStart w:id="1" w:name="x"/>"#));
    assert!(xml.contains(">heavy text "));
}

#[test]
fn a_view_can_send_steps_and_the_saved_file_reads_the_same() {
    let file = docx_file(THREE);
    let mut model = read(&file);
    let step = json!({
        "stepType": "replace",
        "from": 2,
        "to": 2,
        "slice": { "content": [{ "type": "text", "text": "A " }] },
    });
    let change = Change::Steps {
        steps: vec![step],
        touched: Vec::new(),
        keep: BTreeMap::default(),
        sources: BTreeMap::default(),
    };
    match applied(&mut model, change).unwrap() {
        Change::Steps { touched, .. } => assert_eq!(touched, [first_id(&model)]),
        other => panic!("{other:?}"),
    }
    let new_file = saved(&model, &file);
    let again = read(&new_file);
    assert_eq!(blocks(&again)[0]["text"], "TA itle");
    assert_eq!(blocks(&again)[0]["style"], "Heading1");
}

#[test]
fn old_steps_are_behind_and_old_ops_only_when_they_meet() {
    let mut model = read(&docx_file(THREE));
    let first = blocks(&model)[0]["id"].as_str().unwrap().to_owned();
    let last = blocks(&model)[2]["id"].as_str().unwrap().to_owned();
    let earlier = Ordered {
        rev: 1,
        author: "Ana".to_owned(),
        client: "ana".to_owned(),
        seq: 1,
        change: Change::Steps {
            steps: Vec::new(),
            touched: vec![first.clone()],
            keep: BTreeMap::default(),
            sources: BTreeMap::default(),
        },
    };
    let since = [earlier];
    let steps = Change::Steps {
        steps: Vec::new(),
        touched: Vec::new(),
        keep: BTreeMap::default(),
        sources: BTreeMap::default(),
    };
    let result = Docx::apply(&mut model, steps, &since, &mut Assets::default());
    assert!(matches!(result, Err(Refused::Behind(_))));

    let same_place = Change::Ops {
        ops: vec![Op::SetStyle {
            block: first,
            style: None,
        }],
        track: false,
        author: String::new(),
    };
    let result = Docx::apply(&mut model, same_place, &since, &mut Assets::default());
    match result {
        Err(Refused::Behind(detail)) => assert!(detail.contains("Ana")),
        other => panic!("{other:?}"),
    }

    let other_place = Change::Ops {
        ops: vec![Op::SetStyle {
            block: last,
            style: Some("Quote".to_owned()),
        }],
        track: false,
        author: String::new(),
    };
    assert!(Docx::apply(&mut model, other_place, &since, &mut Assets::default()).is_ok());
}

#[test]
fn tracked_edits_become_tracked_changes_in_the_file() {
    let file = docx_file(THREE);
    let mut model = read(&file);
    let change = Change::Ops {
        ops: vec![Op::ReplaceText {
            find: "Last".to_owned(),
            with: "Final".to_owned(),
            block: None,
            all: false,
        }],
        track: true,
        author: "Agent".to_owned(),
    };
    applied(&mut model, change).unwrap();
    let xml = part(&saved(&model, &file), "word/document.xml");
    assert!(xml.contains(r#"w:author="Agent""#));
    assert!(xml.contains(r#"<w:delText xml:space="preserve">Last</w:delText>"#));
    assert!(xml.contains("<w:ins "));
    let again = read(&saved(&model, &file));
    assert_eq!(Docx::query(&again, Query::Check).0["trackedChanges"], 2);
}

fn tracked(model: &mut Model, ops: Vec<Op>) -> Result<Change, Refused> {
    let change = Change::Ops {
        ops,
        track: true,
        author: "Agent".to_owned(),
    };
    applied(model, change)
}

fn decided(model: &Model, file: &[u8], op: Op) -> Model {
    let mut model = model.clone();
    let change = Change::Ops {
        ops: vec![op],
        track: false,
        author: "Ana".to_owned(),
    };
    applied(&mut model, change).unwrap();
    let again = read(&saved(&model, file));
    assert_eq!(Docx::query(&again, Query::Check).0["trackedChanges"], 0);
    again
}

#[test]
fn a_decision_keeps_one_side_of_each_tracked_change() {
    let file = docx_file(THREE);
    let mut model = read(&file);
    tracked(
        &mut model,
        vec![Op::ReplaceText {
            find: "Last".to_owned(),
            with: "Final".to_owned(),
            block: None,
            all: false,
        }],
    )
    .unwrap();
    let text = decided(&model, &file, Op::AcceptChanges { block: None })
        .doc
        .text_content();
    assert!(text.contains("Final") && !text.contains("Last"));
    let mut rejected = decided(&model, &file, Op::RejectChanges { block: None });
    let text = rejected.doc.text_content();
    assert!(text.contains("Last") && !text.contains("Final"));
    assert!(matches!(
        applied(
            &mut rejected,
            Change::Ops {
                ops: vec![Op::AcceptChanges { block: None }],
                track: false,
                author: "Ana".to_owned(),
            }
        ),
        Err(Refused::Invalid(_))
    ));
}

#[test]
fn text_with_characters_that_xml_cannot_hold_saves_a_file_that_opens() {
    let file = docx_file(THREE);
    let mut model = read(&file);
    steps_of(
        &mut model,
        vec![Op::InsertParagraph {
            text: "End of page 1\u{c}Page 2 \u{1b}[1mbold\u{1b}[0m\u{b}".to_owned(),
            after: None,
            style: None,
        }],
    );
    let again = read(&saved(&model, &file));
    assert_eq!(blocks(&again)[3]["text"], "End of page 1Page 2 [1mbold[0m");
}

#[test]
fn a_merge_keeps_a_persons_edit_and_the_writers_bytes() {
    let file = docx_file(THREE);
    let mut model = read(&file);
    let last = blocks(&model)[2]["id"].as_str().unwrap().to_owned();
    steps_of(
        &mut model,
        vec![Op::ReplaceText {
            find: "Last".to_owned(),
            with: "Person".to_owned(),
            block: Some(last),
            all: false,
        }],
    );
    let written = docx_file(&THREE.replace("Title", "From script"));
    let base = read(&file);
    let writer = read(&written);
    for change in Docx::compare(&base, &writer) {
        applied(&mut model, change).unwrap();
    }
    let xml = part(&saved(&model, &written), "word/document.xml");
    assert!(xml.contains("From script"));
    assert!(xml.contains("Person"));
    assert!(
        xml.contains(r#"<w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>From script</w:t></w:r>"#)
    );
}

const MERGED: &str = concat!(
    r#"<w:tbl><w:tblPr><w:tblW w:w="0" w:type="auto"/></w:tblPr><w:tblGrid><w:gridCol w:w="3000"/><w:gridCol w:w="6000"/></w:tblGrid>"#,
    r#"<w:tr><w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/><w:vMerge w:val="restart"/></w:tcPr><w:p><w:r><w:t>A</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>B</w:t></w:r></w:p></w:tc></w:tr>"#,
    r#"<w:tr><w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/><w:vMerge/></w:tcPr><w:p/></w:tc><w:tc><w:p><w:r><w:t>C</w:t></w:r></w:p></w:tc></w:tr>"#,
    r#"<w:tr><w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/><w:vMerge/></w:tcPr><w:p/></w:tc><w:tc><w:p><w:r><w:t>D</w:t></w:r></w:p></w:tc></w:tr>"#,
    r#"<w:tr><w:tc><w:tcPr><w:gridSpan w:val="2"/></w:tcPr><w:p><w:r><w:t>E</w:t></w:r></w:p></w:tc></w:tr>"#,
    r#"</w:tbl><w:p/>"#,
);

#[test]
fn a_changed_table_keeps_its_merges_and_a_grid_column_for_each_column() {
    let file = docx_file(MERGED);
    let mut model = read(&file);
    let mut table = model.doc.to_json(schema())["content"][0].clone();
    let rows = table["content"].as_array_mut().unwrap();
    rows.remove(0);
    rows[0]["content"][0]["attrs"]["merged"] = json!(false);
    for row in &mut rows[..2] {
        let cell = json!({ "type": "tableCell", "content": [{ "type": "paragraph" }] });
        row["content"].as_array_mut().unwrap().push(cell);
    }
    rows[2]["content"][0]["attrs"]["span"] = json!(3);
    let size = model.doc.content().children()[0].node_size();
    stepped(
        &mut model,
        vec![json!({
            "stepType": "replace",
            "from": 0,
            "to": size,
            "slice": { "content": [table] },
        })],
    );
    let new_file = saved(&model, &file);
    let xml = part(&new_file, "word/document.xml");
    assert!(xml.contains(
        r#"<w:tblGrid><w:gridCol w:w="3000"/><w:gridCol w:w="3000"/><w:gridCol w:w="3000"/></w:tblGrid>"#
    ));
    assert!(xml.contains(
        r#"<w:tr><w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/><w:vMerge w:val="restart"/></w:tcPr>"#
    ));
    assert!(xml.contains(r#"<w:tc><w:tcPr><w:gridSpan w:val="3"/></w:tcPr>"#));
    let table = &read(&new_file).doc.to_json(schema())["content"][0];
    let first = |row: usize| &table["content"][row]["content"][0]["attrs"];
    assert_eq!(first(0)["merged"], false);
    assert_eq!(first(1)["merged"], true);
    assert_eq!(first(2)["span"], 3);
}

#[test]
fn a_run_with_words_and_pictures_keeps_each_once_through_saves() {
    let body = format!(
        r#"<w:p><w:r w:rsidR="00AB"><w:rPr><w:b/></w:rPr><w:t xml:space="preserve">Figure 1: </w:t>{}{}</w:r></w:p><w:p><w:r><w:t>Next</w:t></w:r></w:p>"#,
        drawing(1),
        drawing(2)
    );
    let mut file = with_picture(&body, b"picture");
    for style in ["Caption", "Normal"] {
        let mut model = read(&file);
        let block = first_id(&model);
        steps_of(
            &mut model,
            vec![Op::SetStyle {
                block,
                style: Some(style.to_owned()),
            }],
        );
        file = saved(&model, &file);
    }
    let xml = part(&file, "word/document.xml");
    assert_eq!(xml.matches("Figure 1: ").count(), 1);
    assert_eq!(xml.matches("<w:drawing>").count(), 2);
    assert!(xml.contains(r#"<w:r w:rsidR="00AB"><w:rPr><w:b/></w:rPr><w:drawing>"#));
}

#[test]
fn a_change_that_the_file_could_not_save_is_refused_and_changes_nothing() {
    let mut model = read(&docx_file(THREE));
    let before = model.doc.clone();
    let [_, second, third] = starts(&model)[..] else {
        panic!("three blocks");
    };
    let inserted = |at: usize, node: Value| json!({ "stepType": "replace", "from": at, "to": at, "slice": { "content": [node] } });
    let words = inserted(second + 1, json!({ "type": "text", "text": "fine " }));
    let picture = json!({ "type": "image", "attrs": { "asset": null, "width": 9, "height": 9, "raw": null } });
    let link = json!({ "type": "link", "attrs": { "href": null, "relation": null } });
    let wide = json!({
        "type": "table",
        "content": [{ "type": "tableRow", "content": [{
            "type": "tableCell",
            "attrs": { "span": 4_000_000_000_u64 },
            "content": [{ "type": "paragraph" }],
        }] }],
    });
    for steps in [
        vec![inserted(second + 1, picture.clone())],
        vec![words, inserted(second + 1, picture)],
        vec![inserted(
            second + 1,
            json!({ "type": "inlineOpaque", "attrs": { "raw": null } }),
        )],
        vec![inserted(
            second + 1,
            json!({ "type": "inlineOpaque", "attrs": { "raw": "0123456789abcdef" } }),
        )],
        vec![json!({ "stepType": "addMark", "from": second + 1, "to": second + 5, "mark": link })],
        vec![
            json!({ "stepType": "attr", "pos": second, "attr": "props", "value": "0123456789abcdef" }),
        ],
        vec![inserted(third, wide)],
        vec![inserted(second + 1, json!({ "type": "video" }))],
    ] {
        let change = Change::Steps {
            steps: steps.clone(),
            touched: Vec::new(),
            keep: BTreeMap::default(),
            sources: BTreeMap::default(),
        };
        assert!(
            matches!(applied(&mut model, change), Err(Refused::Invalid(_))),
            "{steps:?}"
        );
        assert_eq!(model.doc, before);
    }
}

#[test]
fn a_link_keeps_its_relation_only_while_the_relation_goes_to_its_address() {
    let file = with_picture(THREE, b"picture");
    let mut model = read(&file);
    let start = starts(&model)[2] + 1;
    let link =
        json!({ "type": "link", "attrs": { "href": "https://example.com/", "relation": "rId9" } });
    stepped(
        &mut model,
        vec![json!({ "stepType": "addMark", "from": start, "to": start + 4, "mark": link })],
    );
    let saved = saved(&model, &file);
    let reopened = read(&saved).doc.to_json(schema());
    let marks = reopened["content"][2]["content"][0]["marks"]
        .as_array()
        .unwrap();
    let link = marks.iter().find(|mark| mark["type"] == "link").unwrap();
    assert_eq!(link["attrs"]["href"], "https://example.com/");
    assert_ne!(link["attrs"]["relation"], "rId9");
}

#[test]
fn a_person_or_an_agent_cannot_send_the_pieces_that_only_a_merge_brings() {
    let model = read(&docx_file(THREE));
    let pieces = BTreeMap::from([("0123456789abcdef".to_owned(), "<w:p/>".to_owned())]);
    let steps = |keep, sources| Change::Steps {
        steps: Vec::new(),
        touched: Vec::new(),
        keep,
        sources,
    };
    let ops = Change::Ops {
        ops: Vec::new(),
        track: false,
        author: String::new(),
    };
    assert!(Docx::sendable(&model, &steps(BTreeMap::new(), BTreeMap::new())).is_ok());
    assert!(Docx::sendable(&model, &ops).is_ok());
    assert!(Docx::sendable(&model, &steps(pieces.clone(), BTreeMap::new())).is_err());
    assert!(Docx::sendable(&model, &steps(BTreeMap::new(), pieces.clone())).is_err());
    let merge = Change::Merge {
        ops: Vec::new(),
        keep: pieces,
        sources: BTreeMap::new(),
    };
    assert!(Docx::sendable(&model, &merge).is_err());
}

#[test]
fn consecutive_outside_writes_after_an_unsaved_local_edit_preserve_both_edits() {
    use std::collections::HashMap;

    use document::{CONTRACT, Document, Effect, Input, ToDocument, Viewer, contract};

    let p = |text: &str| format!(r#"<w:p><w:r><w:t>{text}</w:t></w:r></w:p>"#);
    let original = docx_file(&format!("{}{}{}", p("Alpha"), p("Beta"), p("Gamma")));
    let mut doc = Document::<Docx>::open(original, 1, HashMap::new()).unwrap();
    doc.step(Input::Connected {
        recovery: false,
        pipe: 1,
        viewer: Viewer {
            id: "ana".into(),
            name: "Ana".into(),
            can_edit: true,
        },
    });
    doc.step(Input::Message {
        pipe: 1,
        frame: contract::encode_message(&ToDocument::Join {
            contract: CONTRACT,
            client: "ana".into(),
            epoch: 0,
            rev: 0,
            fresh: true,
        }),
    });
    // Local unsaved insertion after Alpha shifts ProseMirror offsets for Beta and Gamma.
    let alpha = first_id(doc.model());
    doc.step(Input::Message {
        pipe: 1,
        frame: contract::encode_message(&ToDocument::Change {
            seq: 1,
            base: 0,
            body: json!({
                "kind": "ops",
                "ops": [{
                    "op": "insertParagraph",
                    "after": alpha,
                    "text": "Local intro paragraph with extra length",
                }],
                "track": false,
                "author": "Ana",
            }),
        }),
    });
    assert_eq!(doc.rev(), 1);

    let ext1 = docx_file(&format!(
        "{}{}{}",
        p("Alpha"),
        p("Beta updated 1"),
        p("Gamma")
    ));
    let taken1 = doc.step(Input::FileChanged {
        file: ext1,
        writer: "Word".into(),
    });
    assert!(taken1.contains(&Effect::FileTaken));

    let ext2 = docx_file(&format!(
        "{}{}{}",
        p("Alpha"),
        p("Beta updated 1"),
        p("Gamma updated 2")
    ));
    let taken2 = doc.step(Input::FileChanged {
        file: ext2,
        writer: "Word".into(),
    });
    assert!(taken2.contains(&Effect::FileTaken));

    let texts: Vec<String> = blocks(doc.model())
        .into_iter()
        .map(|block| block["text"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        texts,
        [
            "Alpha",
            "Local intro paragraph with extra length",
            "Beta updated 1",
            "Gamma updated 2",
        ]
    );
}

#[test]
fn an_outside_writer_can_extend_its_copy_after_autosave_and_restart() {
    use document::{Changed, Document, Effect, Input, Restored};

    let file = |words: &[&str]| {
        docx_file(
            &words
                .iter()
                .map(|word| format!("<w:p><w:r><w:t>{word}</w:t></w:r></w:p>"))
                .collect::<String>(),
        )
    };
    let original = file(&["Alpha", "Beta", "Gamma"]);
    let steps = steps_of(
        &mut read(&original),
        vec![Op::ReplaceText {
            find: "Alpha".into(),
            with: "LOCAL".into(),
            block: None,
            all: false,
        }],
    );
    let mut records = vec![
        serde_json::to_vec(&Changed {
            rev: 1,
            seq: 1,
            author: "Ana".into(),
            client: "editor".into(),
            body: json!({"kind":"steps", "steps":steps}),
        })
        .unwrap(),
    ];
    let restore = |records: &[Vec<u8>], saved| {
        Document::<Docx>::restore(
            original.clone(),
            Restored {
                epoch: 1,
                saved,
                ..Restored::default()
            },
            records,
        )
        .unwrap()
    };
    let mut doc = restore(&records, vec![]);
    let external = |file| Input::FileChanged {
        file,
        writer: "Word".into(),
    };
    let first = file(&["Alpha", "Beta", "Gamma", "Delta"]);
    for effect in doc.step(external(first.clone())) {
        if let Effect::Append(record) = effect {
            records.push(record);
        }
    }
    let [Effect::Write { rev, .. }] = doc.save(&first)[..] else {
        panic!("expected save")
    };
    doc.step(Input::Saved { rev });
    let next = file(&["Alpha", "Beta", "Gamma", "Delta", "Epsilon"]);
    for mut open in [doc, restore(&records, vec![rev])] {
        assert!(
            open.step(external(next.clone()))
                .contains(&Effect::FileTaken)
        );
        let reopened = read(&saved(open.model(), &next));
        let paragraphs = blocks(&reopened);
        let words = paragraphs
            .iter()
            .map(|block| block["text"].as_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(words, ["LOCAL", "Beta", "Gamma", "Delta", "Epsilon"]);
    }
}

#[test]
fn the_view_has_what_the_file_takes_from_here() {
    let starts: Vec<&[u8]> = crate::write::PICTURES
        .iter()
        .map(|(start, _)| *start)
        .collect();
    let file = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../views/docx/src/generated/writable.ts"
    );
    let text = format!(
        "// This file was generated from documents/crates/docx. Do not edit this file manually.\n\nexport const MOST_SPAN = {};\nexport const PICTURE_STARTS = {};\n",
        crate::writable::MOST_SPAN,
        serde_json::to_string(&starts).unwrap()
    );
    if std::fs::read_to_string(file).ok().as_deref() == Some(text.as_str()) {
        return;
    }
    std::fs::create_dir_all(Path::new(file).parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
    panic!("the view had old rules of the file; they are written again in {file}, for this commit");
}
