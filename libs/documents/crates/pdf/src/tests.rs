use document::{Assets, Format, Refused};
use lopdf::{
    Dictionary, Document, Object, Stream,
    content::{Content, Operation},
    dictionary,
};

use crate::{Change, Model, Op, Pdf};

fn page_content(words: &[(&str, i64, i64)]) -> Vec<u8> {
    let mut operations = Vec::new();
    for (text, x, y) in words {
        operations.push(Operation::new("BT", Vec::new()));
        operations.push(Operation::new("Tf", vec!["F1".into(), 12.into()]));
        operations.push(Operation::new("Td", vec![(*x).into(), (*y).into()]));
        operations.push(Operation::new("Tj", vec![Object::string_literal(*text)]));
        operations.push(Operation::new("ET", Vec::new()));
    }
    Content { operations }.encode().unwrap()
}

fn pdf_file() -> Vec<u8> {
    pdf_with("visible words")
}

fn pdf_with(visible: &str) -> Vec<u8> {
    let mut document = Document::with_version("1.7");
    let pages = document.new_object_id();
    let font = document.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
    });
    let resources = document.add_object(dictionary! {
        "Font" => dictionary! { "F1" => font },
    });
    let mut kids = Vec::new();
    for words in [
        vec![(visible, 72, 700), ("secret number", 72, 600)],
        vec![("second page", 72, 700)],
    ] {
        let content = document.add_object(Stream::new(Dictionary::new(), page_content(&words)));
        let page = document.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages,
            "Contents" => content,
        });
        kids.push(Object::Reference(page));
    }
    let field = document.add_object(dictionary! {
        "T" => Object::string_literal("name"),
        "FT" => "Tx",
        "V" => Object::string_literal("Ana"),
        "DV" => Object::string_literal("original name"),
        "Subtype" => "Widget",
        "Rect" => vec![72.into(),530.into(),246.into(),555.into()],
    });
    document
        .get_dictionary_mut(kids[0].as_reference().unwrap())
        .unwrap()
        .set("Annots", vec![Object::Reference(field)]);
    let form = document.add_object(dictionary! {
        "Fields" => vec![Object::Reference(field)],
    });
    document.objects.insert(
        pages,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => kids,
            "Count" => 2,
            "Resources" => resources,
            "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
        }),
    );
    let catalog = document.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => pages,
        "AcroForm" => form,
    });
    document.trailer.set("Root", catalog);
    let mut bytes = Vec::new();
    document.save_to(&mut bytes).unwrap();
    bytes
}

fn read(file: &[u8]) -> Model {
    Pdf::read(file, &mut Assets::default()).unwrap()
}

fn ops(model: &mut Model, ops: Vec<Op>) -> Result<Change, Refused> {
    Pdf::apply(model, Change::Ops { ops }, &[], &mut Assets::default())
}

fn saved(model: &Model, file: &[u8]) -> Vec<u8> {
    Pdf::write(model, file, &Assets::default()).unwrap()
}

fn text_of(file: &[u8], page: u32) -> String {
    Document::load_mem(file)
        .unwrap()
        .extract_text(&[page])
        .unwrap_or_default()
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

#[test]
fn no_edit_means_the_same_bytes() {
    let file = pdf_file();
    assert_eq!(saved(&read(&file), &file), file);
}

#[test]
fn a_note_goes_after_each_old_byte() {
    let file = pdf_file();
    let mut model = read(&file);
    ops(
        &mut model,
        vec![Op::AddNote {
            page: 1,
            text: "Look here".to_owned(),
            x: 72.123456789,
            y: 700.987654321,
            width: None,
            height: None,
            kind: None,
        }],
    )
    .unwrap();
    let new_file = saved(&model, &file);
    assert_eq!(&new_file[..file.len()], &file[..]);
    let again = read(&new_file);
    let note = again.notes.values().next().unwrap();
    assert_eq!(note.rect, model.notes.values().next().unwrap().rect);
    assert_eq!(note.text, "Look here");
    assert_eq!(note.kind, "Text");
    assert_eq!(again.pages, model.pages);
}

#[test]
fn a_field_save_keeps_external_page_edits_with_unchanged_geometry() {
    use document::{Changed, Effect, Input, Restored};
    let original = pdf_file();
    let restored = Restored {
        epoch: 1,
        ..Restored::default()
    };
    let mut records = vec![
        serde_json::to_vec(&Changed {
            rev: 1,
            seq: 1,
            author: "Ana".into(),
            client: "form".into(),
            body: serde_json::json!({"kind":"field", "name":"name", "value":"Lee"}),
        })
        .unwrap(),
    ];
    let mut live =
        document::Document::<Pdf>::restore(original.clone(), restored.clone(), &records).unwrap();
    let replacement = pdf_with("updated words");
    let mut other = read(&replacement);
    ops(
        &mut other,
        vec![Op::SetField {
            name: "name".into(),
            value: Some("Pat".into()),
        }],
    )
    .unwrap();
    let theirs = saved(&other, &replacement);
    let conflict = live.step(Input::FileChanged {
        file: theirs.clone(),
        writer: "editor".into(),
    });
    assert!(!conflict.contains(&Effect::FileTaken));
    assert_eq!(live.model().fields["name"], "Lee");

    for effect in live.step(Input::FileChanged {
        file: replacement.clone(),
        writer: "editor".into(),
    }) {
        if let Effect::Append(record) = effect {
            records.push(record);
        }
    }
    let mut reopened = document::Document::<Pdf>::restore(original, restored, &records).unwrap();
    assert_eq!(live.model(), reopened.model());
    let result = saved(reopened.model(), &replacement);
    assert_eq!(text_of(&result, 1), text_of(&replacement, 1));
    assert_eq!(read(&result).fields["name"], "Lee");

    reopened.step(Input::Rebased {
        file: result,
        epoch: 2,
    });
    let accepted = reopened.step(Input::FileChanged {
        file: theirs.clone(),
        writer: "editor".into(),
    });
    assert!(accepted.contains(&Effect::FileTaken));
    assert_eq!(reopened.model().fields["name"], "Pat");
    assert_eq!(saved(reopened.model(), &theirs), theirs);

    let second = pdf_with("third version");
    let accepted_second = reopened.step(Input::FileChanged {
        file: second.clone(),
        writer: "editor".into(),
    });
    assert!(accepted_second.contains(&Effect::FileTaken));
    assert_eq!(
        text_of(&saved(reopened.model(), &second), 1),
        text_of(&second, 1)
    );
}

#[test]
fn a_form_value_keeps_the_old_bytes() {
    let file = pdf_file();
    let mut model = read(&file);
    ops(
        &mut model,
        vec![Op::SetField {
            name: "name".to_owned(),
            value: Some("Βίκυ".to_owned()),
        }],
    )
    .unwrap();
    let new_file = saved(&model, &file);
    assert_eq!(&new_file[..file.len()], &file[..]);
    assert_eq!(read(&new_file).fields["name"], "Βίκυ");
}

#[test]
fn a_redaction_leaves_the_words_nowhere_and_seals() {
    let file = pdf_file();
    assert!(contains_bytes(&file, b"secret number"));
    for margin in [0., 5., 25., 50.] {
        let cover = [60. - margin, 590. - margin, 300. + margin, 620. + margin];
        let nearby = [170., 575., 320., 625.];
        for rects in [
            vec![cover],
            vec![cover, cover],
            vec![nearby, cover],
            vec![cover, nearby],
        ] {
            let mut model = read(&file);
            let change = ops(&mut model, vec![Op::Redact { page: 1, rects }]).unwrap();
            assert!(Pdf::seals(&change));
            let new_file = saved(&model, &file);
            assert!(!contains_bytes(&new_file, b"secret number"));
            assert!(!text_of(&new_file, 1).contains("secret"));
            assert!(text_of(&new_file, 1).contains("visible words"));
            assert!(text_of(&new_file, 2).contains("second page"));
        }
    }
}

#[test]
fn redacted_notes_never_return_in_the_live_model_or_on_save() {
    let file = pdf_file();
    let mut model = read(&file);
    let note = |text: &str, page, y| Op::AddNote {
        page,
        text: text.to_owned(),
        x: 72.,
        y,
        width: None,
        height: None,
        kind: None,
    };
    ops(&mut model, vec![note("old note", 1, 600.)]).unwrap();
    let file = saved(&model, &file);
    let mut model = read(&file);
    ops(
        &mut model,
        vec![
            note("new note", 1, 600.),
            note("above", 1, 720.),
            note("other page", 2, 600.),
        ],
    )
    .unwrap();
    let change = ops(
        &mut model,
        vec![Op::Redact {
            page: 1,
            rects: vec![[60., 590., 300., 635.]],
        }],
    )
    .unwrap();
    assert!(Pdf::seals(&change));
    let written = saved(&model, &file);
    for state in [&read(&written), &model] {
        let mut notes: Vec<_> = state
            .notes
            .values()
            .map(|note| note.text.as_str())
            .collect();
        notes.sort_unstable();
        assert_eq!(notes, ["above", "other page"]);
    }
}

#[test]
fn redaction_rejects_a_missing_page_or_an_invalid_area_without_a_change() {
    let mut model = read(&pdf_file());
    let before = model.clone();
    for (page, rects) in [
        (0, vec![[60., 590., 300., 625.]]),
        (1, vec![]),
        (1, vec![[60., 590., 60., 625.]]),
        (1, vec![[300., 590., 60., 625.]]),
        (1, vec![[60., 590., f64::INFINITY, 625.]]),
    ] {
        assert!(ops(&mut model, vec![Op::Redact { page, rects }]).is_err());
        assert_eq!(model, before);
    }
}

fn form_pdf(drawn: &str, operations: &[u8]) -> Vec<u8> {
    let mut document = Document::with_version("1.7");
    let pages = document.new_object_id();
    let font = document.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
    });
    let form = document.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject",
            "Subtype" => "Form",
            "BBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
            "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
        },
        page_content(&[("visible words", 72, 700), ("secret number", 72, 600)]),
    ));
    let mut content = operations.to_vec();
    content.extend_from_slice(format!("\nq 1 0 0 1 0 0 cm /{drawn} Do Q").as_bytes());
    let content = document.add_object(Stream::new(Dictionary::new(), content));
    let page = document.add_object(dictionary! {
        "Type" => "Page",
        "Parent" => pages,
        "Contents" => content,
        "Resources" => dictionary! { "XObject" => dictionary! { "Fm0" => form } },
    });
    document.objects.insert(
        pages,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => vec![Object::Reference(page)],
            "Count" => 1,
            "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
        }),
    );
    let catalog = document.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    document.trailer.set("Root", catalog);
    let mut bytes = Vec::new();
    document.save_to(&mut bytes).unwrap();
    bytes
}

fn redacted(model: &mut Model) -> Result<Change, Refused> {
    ops(
        model,
        vec![Op::Redact {
            page: 1,
            rects: vec![[60.0, 590.0, 300.0, 620.0]],
        }],
    )
}

#[test]
fn a_redaction_takes_the_words_out_of_a_form_and_the_pictures_in_the_page() {
    let picture = b"q 100 0 0 20 70 595 cm BI /W 1 /H 1 /CS /G /BPC 8 ID \x7f EI Q";
    let file = form_pdf("Fm0", picture);
    let mut model = read(&file);
    assert!(contains_bytes(&file, b"secret number"));
    redacted(&mut model).unwrap();
    let new_file = saved(&model, &file);
    assert!(!contains_bytes(&new_file, b"secret number"));
    assert!(contains_bytes(&new_file, b"visible words"));
    let document = Document::load_mem(&new_file).unwrap();
    let page = document.get_pages()[&1];
    let operators: Vec<String> = Content::decode(&document.get_page_content(page))
        .unwrap()
        .operations
        .into_iter()
        .map(|operation| operation.operator)
        .collect();
    assert!(operators.contains(&"Do".to_owned()));
    assert!(!operators.contains(&"BI".to_owned()));
}

#[test]
fn a_redaction_refuses_a_page_that_draws_what_it_cannot_look_into() {
    let file = form_pdf("Missing", b"");
    let mut model = read(&file);
    assert!(matches!(redacted(&mut model), Err(Refused::Invalid(_))));
    assert_eq!(saved(&model, &file), file);
}

#[test]
fn a_redaction_removes_shifted_tj_text_vectors_and_preserves_shared_forms_on_other_pages() {
    let mut document = Document::with_version("1.7");
    let pages = document.new_object_id();
    let font = document.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
    });
    let shared_form = document.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject",
            "Subtype" => "Form",
            "BBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
            "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
        },
        page_content(&[("first stamp", 260, 600), ("second stamp", 260, 500)]),
    ));
    let page1_ops = b"BT /F1 12 Tf 72 600 Td [(Prefix) -18000 (CONFIDENTIAL)] TJ ET \
        BT /F1 12 Tf 72 560 Td (Lead ) Tj (A_LONG_PREFIX_THAT_REACHES_RIGHT ) Tj (SECRET_TJ) Tj ET \
        q 0 0 0 RG 260 600 m 320 610 l S Q \
        q 0 0 0 RG 72 700 m 120 710 l S Q \
        q 1 0 0 1 0 0 cm /Fm0 Do Q \
        q 1 0 0 1 0 100 cm /Fm0 Do Q";
    let content1 = document.add_object(Stream::new(Dictionary::new(), page1_ops.to_vec()));
    let content2 = document.add_object(Stream::new(
        Dictionary::new(),
        b"q 1 0 0 1 0 0 cm /Fm0 Do Q".to_vec(),
    ));
    let page1 = document.add_object(dictionary! {
        "Type" => "Page",
        "Parent" => pages,
        "Contents" => content1,
        "Resources" => dictionary! {
            "Font" => dictionary! { "F1" => font },
            "XObject" => dictionary! { "Fm0" => shared_form },
        },
    });
    let page2 = document.add_object(dictionary! {
        "Type" => "Page",
        "Parent" => pages,
        "Contents" => content2,
        "Resources" => dictionary! {
            "XObject" => dictionary! { "Fm0" => shared_form },
        },
    });
    document.objects.insert(
        pages,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => vec![Object::Reference(page1), Object::Reference(page2)],
            "Count" => 2,
            "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
        }),
    );
    let struct_tree = document.add_object(dictionary! {
        "Type" => "StructTreeRoot",
        "ActualText" => Object::string_literal("CONFIDENTIAL"),
    });
    let catalog = document.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => pages,
        "StructTreeRoot" => struct_tree,
    });
    document.trailer.set("Root", catalog);
    let mut file = Vec::new();
    document.save_to(&mut file).unwrap();

    let mut model = read(&file);
    ops(
        &mut model,
        vec![Op::Redact {
            page: 1,
            rects: vec![[250.0, 550.0, 420.0, 620.0]],
        }],
    )
    .unwrap();
    let new_file = saved(&model, &file);
    assert!(!contains_bytes(&new_file, b"CONFIDENTIAL"));
    assert!(!contains_bytes(&new_file, b"SECRET_TJ"));
    let reloaded = Document::load_mem(&new_file).unwrap();
    let p1 = reloaded.get_pages()[&1];
    let p2 = reloaded.get_pages()[&2];
    let p1_xobjects = reloaded
        .get_dictionary(p1)
        .unwrap()
        .get(b"Resources")
        .unwrap()
        .as_dict()
        .unwrap()
        .get(b"XObject")
        .unwrap()
        .as_dict()
        .unwrap();
    let form_content = |id| {
        reloaded
            .get_object(id)
            .unwrap()
            .as_stream()
            .unwrap()
            .decompressed_content()
            .unwrap()
    };
    let ops_p1 = Content::decode(&reloaded.get_page_content(p1))
        .unwrap()
        .operations;
    let p1_forms: Vec<Vec<u8>> = ops_p1
        .iter()
        .filter(|op| op.operator == "Do")
        .map(|op| {
            let name = op.operands[0].as_name().unwrap();
            let id = p1_xobjects.get(name).unwrap().as_reference().unwrap();
            form_content(id)
        })
        .collect();
    assert_eq!(p1_forms.len(), 2);
    assert!(!contains_bytes(&p1_forms[0], b"first stamp"));
    assert!(contains_bytes(&p1_forms[0], b"second stamp"));
    assert!(contains_bytes(&p1_forms[1], b"first stamp"));
    assert!(!contains_bytes(&p1_forms[1], b"second stamp"));

    let p2_form = reloaded
        .get_dictionary(p2)
        .unwrap()
        .get(b"Resources")
        .unwrap()
        .as_dict()
        .unwrap()
        .get(b"XObject")
        .unwrap()
        .as_dict()
        .unwrap()
        .get(b"Fm0")
        .unwrap()
        .as_reference()
        .unwrap();
    assert!(contains_bytes(&form_content(p2_form), b"first stamp"));
    assert!(contains_bytes(&form_content(p2_form), b"second stamp"));

    let strokes = ops_p1.iter().filter(|op| op.operator == "S").count();
    assert_eq!(strokes, 1);
}

#[test]
fn redaction_seals_form_values_assets_and_replayed_edits() {
    let file = pdf_file();
    let mut assets = Assets::default();
    let mut model = Pdf::read(&file, &mut assets).unwrap();
    let old = document::hash_from_hex(&model.asset).unwrap();
    let edit = Change::Field {
        name: "name".into(),
        value: Some("unsaved value".into()),
    };
    Pdf::apply(&mut model, edit, &[], &mut assets).unwrap();
    let mut replay = model.clone();
    let change = Pdf::apply(
        &mut model,
        Change::Ops {
            ops: vec![Op::Redact {
                page: 1,
                rects: vec![[70., 525., 250., 560.]],
            }],
        },
        &[],
        &mut assets,
    )
    .unwrap();
    assert!(assets.get(&old).is_none());
    let hash = document::hash_from_hex(&model.asset).unwrap();
    assert_eq!(assets.get(&hash).unwrap().as_ref(), model.file.as_slice());
    Pdf::apply(&mut replay, change.clone(), &[], &mut Assets::default()).unwrap();
    for state in [&model, &replay] {
        let written = saved(state, &file);
        assert!(state.fields.is_empty());
        assert!(read(&written).fields.is_empty());
        for value in ["Ana", "original name", "unsaved value"] {
            assert!(!contains_bytes(&written, value.as_bytes()));
        }
        assert!(text_of(&written, 1).contains("visible words"));
    }
}

#[test]
fn page_order_is_always_a_permutation() {
    let mut model = read(&pdf_file());
    let before = model.clone();
    let first = model.pages[0].id.clone();
    for pages in [vec![], vec![first.clone()], vec![first.clone(), first]] {
        let change = Change::Work {
            work: crate::PageWork::Order { pages },
        };
        assert!(Pdf::apply(&mut model, change, &[], &mut Assets::default()).is_err());
    }
    for to in [0, 3] {
        assert!(ops(&mut model, vec![Op::MovePage { page: 1, to }]).is_err());
    }
    assert_eq!(model, before);
    ops(&mut model, vec![Op::MovePage { page: 1, to: 2 }]).unwrap();
    assert_eq!(model.pages[0], before.pages[1]);
}

#[test]
fn blank_fields_are_editable_but_missing_fields_and_host_replacements_are_refused() {
    let file = pdf_file();
    let mut model = read(&file);
    let set = |name: &str, value: Option<&str>| Op::SetField {
        name: name.to_owned(),
        value: value.map(str::to_owned),
    };
    ops(&mut model, vec![set("name", None)]).unwrap();
    let mut model = read(&saved(&model, &file));
    assert!(!model.fields.contains_key("name"));
    ops(&mut model, vec![set("name", Some("Ada"))]).unwrap();
    assert!(ops(&mut model, vec![set("missing", Some("bad"))]).is_err());
    assert_eq!(read(&saved(&model, &file)).fields["name"], "Ada");
    assert!(
        Pdf::sendable(
            &model,
            &Change::Group {
                changes: vec![Change::Base {
                    asset: model.asset.clone(),
                    pages: model.pages.clone()
                }]
            }
        )
        .is_err()
    );
}

#[test]
fn removing_a_note_leaves_the_reader_on_the_page() {
    use serde_json::json;
    let change = Change::Note {
        id: "n".into(),
        note: None,
    };
    assert_eq!(
        Pdf::retarget(&json!({"page":"p","note":"n"}), &change),
        Some(json!({"page":"p"}))
    );
    assert_eq!(
        Pdf::retarget(&json!({"page":"p","note":"other"}), &change),
        None
    );
}

#[test]
fn page_ops_and_work_are_refused_after_concurrent_page_order_removal_or_base_changes() {
    let file = pdf_file();
    let mut assets = Assets::default();
    let mut model = Pdf::read(&file, &mut assets).unwrap();
    let page1 = model.pages[0].id.clone();
    let page2 = model.pages[1].id.clone();

    // Another participant reorders pages: [page2, page1].
    let reordered = Pdf::apply(
        &mut model,
        Change::Work {
            work: crate::PageWork::Order {
                pages: vec![page2.clone(), page1.clone()],
            },
        },
        &[],
        &mut assets,
    )
    .unwrap();
    let since_reorder = [document::Ordered {
        rev: 1,
        author: "Ben".into(),
        client: "ben".into(),
        seq: 1,
        change: reordered,
    }];
    let before = model.clone();

    // Every 1-based page op from a stale agent must be refused with Refused::Behind.
    let stale_ops = [
        Op::Redact {
            page: 1,
            rects: vec![[10., 10., 50., 50.]],
        },
        Op::RemovePage { page: 1 },
        Op::MovePage { page: 1, to: 2 },
        Op::RotatePage {
            page: 1,
            degrees: 90,
        },
        Op::AddNote {
            page: 1,
            text: "hi".into(),
            x: 10.,
            y: 10.,
            width: None,
            height: None,
            kind: None,
        },
    ];
    for op in stale_ops {
        let result = Pdf::apply(
            &mut model,
            Change::Ops { ops: vec![op] },
            &since_reorder,
            &mut assets,
        );
        assert!(matches!(result, Err(document::Refused::Behind(_))));
        assert_eq!(model, before);
    }

    // Stale UI PageWork::Order after concurrent Order is refused as Invalid so Client reloads instead of retrying.
    let stale_order = Pdf::apply(
        &mut model,
        Change::Work {
            work: crate::PageWork::Order {
                pages: vec![page1.clone(), page2.clone()],
            },
        },
        &since_reorder,
        &mut assets,
    );
    assert!(matches!(stale_order, Err(document::Refused::Invalid(_))));
    assert_eq!(model, before);

    // After a concurrent Change::Base replacement, UI PageWork::Redact (and other PageWork) is refused as Invalid.
    let since_base = [document::Ordered {
        rev: 2,
        author: "File".into(),
        client: "file:editor".into(),
        seq: 0,
        change: Change::Group {
            changes: vec![Change::Base {
                asset: model.asset.clone(),
                pages: model.pages.clone(),
            }],
        },
    }];
    let stale_redact = Pdf::apply(
        &mut model,
        Change::Work {
            work: crate::PageWork::Redact {
                page: page1,
                rects: vec![[10., 10., 50., 50.]],
            },
        },
        &since_base,
        &mut assets,
    );
    assert!(matches!(stale_redact, Err(document::Refused::Invalid(_))));
    assert_eq!(model, before);
}
