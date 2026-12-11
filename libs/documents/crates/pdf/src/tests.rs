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
        vec![("visible words", 72, 700), ("secret number", 72, 600)],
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
    });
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
            x: 72.0,
            y: 700.0,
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
    assert_eq!(note.text, "Look here");
    assert_eq!(note.kind, "Text");
    assert_eq!(again.pages, model.pages);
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
