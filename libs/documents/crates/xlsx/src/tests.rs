use std::{io::Write as _, time::Duration};

use document::{Assets, Format, Refused};
use package::Package;
use serde_json::json;

use crate::{Change, Model, Op, Query, Value, Xlsx};

const SHEET: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><dimension ref="A1:B4"/><sheetData><row r="1" spans="1:2" x14ac:custom="kept"><c r="A1" s="1"><v>2</v></c><c r="B1" t="s"><v>0</v></c></row><row r="2"><c r="A2"><v>3</v></c></row><row r="3"><c r="A3"><f>A1+A2</f><v>5</v></c><c r="B3"><f t="shared" ref="B3:B4" si="0">A3*2</f><v>10</v></c></row><row r="4"><c r="B4"><f t="shared" si="0"/><v>0</v></c></row></sheetData><mergeCells count="1"><mergeCell ref="A9:B9"/></mergeCells></worksheet>"#;
const WORKBOOK: &str = r#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Data" sheetId="1" r:id="rId1"/></sheets></workbook>"#;
const RELATIONS: &str = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/><Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings" Target="sharedStrings.xml"/></Relationships>"#;
const STRINGS: &str = r#"<?xml version="1.0"?><sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><si><t>hello</t></si></sst>"#;
const STYLES: &str = r#"<?xml version="1.0"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><fonts count="2"><font><sz val="11"/><name val="Calibri"/></font><font><b/><sz val="12"/><color rgb="FFFF0000"/><name val="Arial"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border/></borders><cellXfs count="2"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/><xf numFmtId="0" fontId="1" fillId="0" borderId="0"/></cellXfs></styleSheet>"#;
const TYPES: &str = r#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/><Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/><Override PartName="/xl/sharedStrings.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml"/></Types>"#;
const ROOT_RELATIONS: &str = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#;

fn xlsx_file() -> Vec<u8> {
    xlsx_file_with(
        &SHEET.replace(" x14ac:custom=\"kept\"", " ht=\"20\""),
        WORKBOOK,
        STYLES,
    )
}

fn xlsx_file_with(sheet: &str, workbook: &str, styles: &str) -> Vec<u8> {
    xlsx_package(&[
        ("[Content_Types].xml", TYPES),
        ("_rels/.rels", ROOT_RELATIONS),
        ("xl/workbook.xml", workbook),
        ("xl/_rels/workbook.xml.rels", RELATIONS),
        ("xl/worksheets/sheet1.xml", sheet),
        ("xl/sharedStrings.xml", STRINGS),
        ("xl/styles.xml", styles),
    ])
}

fn xlsx_package(parts: &[(&str, &str)]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, bytes) in parts {
        writer.start_file(*name, options).unwrap();
        writer.write_all(bytes.as_bytes()).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn read(file: &[u8]) -> Model {
    Xlsx::read(file, &mut Assets::default()).unwrap()
}

fn part(file: &[u8], name: &str) -> String {
    Package::open(file).unwrap().text(name).unwrap()
}

fn ops(model: &mut Model, ops: Vec<Op>) -> Result<Change, Refused> {
    Xlsx::apply(model, Change::Ops { ops }, &[], &mut Assets::default())
}

fn saved(model: &Model, file: &[u8]) -> Vec<u8> {
    Xlsx::write(model, file, &Assets::default()).unwrap()
}

fn set(cell: &str, value: Value) -> Op {
    Op::SetCell {
        sheet: "Data".to_owned(),
        cell: cell.to_owned(),
        value: Some(value),
        formula: None,
    }
}

fn cells(model: &Model) -> serde_json::Value {
    Xlsx::query(
        model,
        Query::Read {
            sheet: None,
            range: None,
        },
    )
    .0["sheets"][0]["cells"]
        .clone()
}

fn cell_value(model: &Model, name: &str) -> serde_json::Value {
    cells(model)
        .as_array()
        .unwrap()
        .iter()
        .find(|cell| cell["cell"] == name)
        .map_or(serde_json::Value::Null, |cell| cell["value"].clone())
}

#[test]
fn no_edit_means_the_same_bytes() {
    let file = xlsx_file();
    let model = read(&file);
    assert_eq!(saved(&model, &file), file);
}

#[test]
fn the_editor_and_queries_use_the_workbooks_dates_after_saving() {
    for (property, serial, date1904) in [
        ("", 40729.0, false),
        (r#"<workbookPr date1904="1"/>"#, 39267.0, true),
    ] {
        let file = xlsx_file_with(
            &SHEET.replace(" x14ac:custom=\"kept\"", ""),
            &WORKBOOK.replace("<sheets>", &format!("{property}<sheets>")),
            STYLES,
        );
        let mut model = read(&file);
        ops(
            &mut model,
            vec![
                set("A1", Value::Number(serial)),
                set_formula("C1", "YEAR(A1)"),
                set_formula("D1", "DATE(2011,7,5)"),
            ],
        )
        .unwrap();
        let again = read(&saved(&model, &file));
        let snapshot = Xlsx::snapshot(&again).0;
        assert_eq!(snapshot["date1904"], date1904);
        let first = &snapshot["sheets"][0]["cells"]["0"];
        assert_eq!(first["0"]["value"], serial);
        assert_eq!(first["2"]["value"], 2011.0);
        assert_eq!(first["3"]["value"], serial);
        let answer = Xlsx::query(
            &again,
            Query::Read {
                sheet: None,
                range: Some("C1".to_owned()),
            },
        )
        .0;
        assert_eq!(answer["date1904"], date1904);
        assert_eq!(answer["sheets"][0]["cells"][0]["value"], 2011.0);
    }
}

#[test]
fn only_an_outside_workbook_change_can_switch_the_calendar() {
    let mut model = read(&xlsx_file());
    let file = xlsx_file_with(
        &SHEET.replace(" x14ac:custom=\"kept\"", " ht=\"20\""),
        &WORKBOOK.replace("<sheets>", r#"<workbookPr date1904="true"/><sheets>"#),
        STYLES,
    );
    let changes = Xlsx::compare(&model, &read(&file));
    assert!(
        Xlsx::sendable(
            &model,
            &Change::Group {
                changes: changes.clone()
            }
        )
        .is_err()
    );
    for update in changes {
        change(&mut model, update);
    }
    assert_eq!(Xlsx::snapshot(&model).0["date1904"], true);
    ops(&mut model, vec![set_formula("C1", "DATE(2011,7,5)")]).unwrap();
    let again = read(&saved(&model, &file));
    assert_eq!(
        Xlsx::snapshot(&again).0["sheets"][0]["cells"]["0"]["2"]["value"],
        39267.0
    );
}

#[test]
fn an_outside_calendar_change_cannot_reinterpret_a_pending_date() {
    use document::{Effect, Input};

    let mut live = edited(
        &xlsx_file(),
        json!({
            "kind":"cells", "sheet":"1",
            "cells":[{"row":0,"column":2,"value":40729}, {"row":0,"column":3,"formula":"YEAR(C1)"}]
        }),
    );
    let file = xlsx_file_with(
        &SHEET.replace(" x14ac:custom=\"kept\"", " ht=\"20\""),
        &WORKBOOK.replace("<sheets>", r#"<workbookPr date1904="true"/><sheets>"#),
        STYLES,
    );
    let effects = live.step(Input::FileChanged {
        file,
        writer: "Excel".into(),
    });
    assert_eq!(cell_value(live.model(), "D1"), 2011.0);
    assert!(!effects.contains(&Effect::FileTaken));
}

#[test]
fn an_edit_changes_one_cell_and_the_results_that_follow_it() {
    let file = xlsx_file();
    let mut model = read(&file);
    ops(&mut model, vec![set("A2", Value::Number(10.0))]).unwrap();
    let new_file = saved(&model, &file);
    let xml = part(&new_file, "xl/worksheets/sheet1.xml");
    assert!(xml.contains(r#"<c r="A2"><v>10</v></c>"#));
    assert!(xml.contains(r#"<row r="1" spans="1:2" ht="20">"#));
    assert_eq!(
        part(&new_file, "xl/sharedStrings.xml"),
        part(&file, "xl/sharedStrings.xml")
    );
    let again = read(&new_file);
    assert_eq!(cell_value(&again, "A3"), 12.0);
    assert_eq!(cell_value(&again, "B3"), 24.0);
    assert!(xml.contains(r#"<c r="A3"><f>A1+A2</f><v>12</v></c>"#));
    assert!(xml.contains(r#"<c r="B3"><f t="shared" ref="B3:B4" si="0">A3*2</f><v>24</v></c>"#));
}

fn set_formula(cell: &str, formula: &str) -> Op {
    Op::SetCell {
        sheet: "Data".to_owned(),
        cell: cell.to_owned(),
        value: None,
        formula: Some(formula.to_owned()),
    }
}

fn formula_at(model: &Model, row: usize, column: usize) -> serde_json::Value {
    Xlsx::snapshot(model).0["sheets"][0]["cells"][row.to_string()][column.to_string()]["formula"]
        .clone()
}

#[test]
fn a_change_to_the_cell_that_holds_a_shared_formula_leaves_the_others_their_formula() {
    let file = xlsx_file();
    let mut model = read(&file);
    let bold = crate::model::Look {
        bold: true,
        ..crate::model::Look::default()
    };
    format(&mut model, "B3:B3", bold);
    let styled = saved(&model, &file);
    let xml = part(&styled, "xl/worksheets/sheet1.xml");
    assert!(xml.contains(r#"<f t="shared" ref="B3:B4" si="0">A3*2</f>"#));
    assert_eq!(formula_at(&read(&styled), 3, 1), "A4*2");
    ops(&mut model, vec![set_formula("B3", "A3*3")]).unwrap();
    let changed = saved(&model, &styled);
    assert!(!part(&changed, "xl/worksheets/sheet1.xml").contains("shared"));
    let again = read(&changed);
    assert_eq!(formula_at(&again, 2, 1), "A3*3");
    assert_eq!(formula_at(&again, 3, 1), "A4*2");
}

#[test]
fn a_save_that_cannot_work_out_the_formulas_asks_the_program_that_opens_it_to() {
    let sheet = SHEET.replace(" x14ac:custom=\"kept\"", "");
    for (before, asking) in [
        ("", r#"<calcPr fullCalcOnLoad="1"/>"#),
        (
            r#"<calcPr calcId="191029"/>"#,
            r#"<calcPr fullCalcOnLoad="1" calcId="191029"/>"#,
        ),
    ] {
        let workbook = WORKBOOK.replace("</sheets>", &format!("</sheets>{before}"));
        let file = xlsx_file_with(&sheet, &workbook, STYLES);
        let mut model = read(&file);
        ops(&mut model, vec![set("A2", Value::Number(10.0))]).unwrap();
        let unfinished = crate::write::write(&model, &file, Duration::ZERO).unwrap();
        assert!(
            part(&unfinished, "xl/workbook.xml").contains(&format!("</sheets>{asking}</workbook>"))
        );
        assert!(
            part(&unfinished, "xl/worksheets/sheet1.xml").contains(r#"<c r="A3"><f>A1+A2</f></c>"#)
        );
        let finished = saved(&model, &unfinished);
        assert!(
            part(&finished, "xl/workbook.xml").contains(&format!("</sheets>{before}</workbook>"))
        );
        assert!(
            part(&finished, "xl/worksheets/sheet1.xml")
                .contains(r#"<c r="A3"><f>A1+A2</f><v>12</v></c>"#)
        );
    }
}

#[test]
fn formulas_in_a_loop_keep_their_values() {
    let sheet = SHEET.replace(" x14ac:custom=\"kept\"", "").replace(
        r#"<c r="B1" t="s"><v>0</v></c>"#,
        r#"<c r="B1" t="s"><v>0</v></c><c r="C1"><f>D1</f><v>7</v></c><c r="D1"><f>C1</f><v>7</v></c>"#,
    );
    let mut model = read(&xlsx_file_with(&sheet, WORKBOOK, STYLES));
    ops(&mut model, vec![set("A2", Value::Number(10.0))]).unwrap();
    assert_eq!(cell_value(&model, "C1"), 7.0);
}

#[test]
fn a_workbook_saves_with_its_chart_sheet_as_it_is() {
    let chart_sheet = r#"<?xml version="1.0"?><chartsheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheetViews><sheetView workbookViewId="0"/></sheetViews><drawing r:id="rId1"/></chartsheet>"#;
    let workbook = WORKBOOK.replace(
        "</sheets>",
        r#"<sheet name="Chart" sheetId="2" r:id="rId4"/></sheets>"#,
    );
    let relations = RELATIONS.replace(
        "</Relationships>",
        r#"<Relationship Id="rId4" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/chartsheet" Target="chartsheets/sheet1.xml"/></Relationships>"#,
    );
    let file = xlsx_package(&[
        ("[Content_Types].xml", TYPES),
        ("_rels/.rels", ROOT_RELATIONS),
        ("xl/workbook.xml", &workbook),
        ("xl/_rels/workbook.xml.rels", &relations),
        (
            "xl/worksheets/sheet1.xml",
            &SHEET.replace(" x14ac:custom=\"kept\"", ""),
        ),
        ("xl/chartsheets/sheet1.xml", chart_sheet),
        ("xl/sharedStrings.xml", STRINGS),
        ("xl/styles.xml", STYLES),
    ]);
    let mut model = read(&file);
    ops(&mut model, vec![set("A2", Value::Number(10.0))]).unwrap();
    let new_file = saved(&model, &file);
    assert!(part(&new_file, "xl/worksheets/sheet1.xml").contains(r#"<c r="A2"><v>10</v></c>"#));
    assert_eq!(part(&new_file, "xl/chartsheets/sheet1.xml"), chart_sheet);
    for op in [
        Op::SetCell {
            sheet: "Chart".to_owned(),
            cell: "A1".to_owned(),
            value: Some(Value::Number(1.0)),
            formula: None,
        },
        Op::InsertRows {
            sheet: "Chart".to_owned(),
            at: 0,
            count: 1,
        },
    ] {
        assert!(matches!(
            ops(&mut model, vec![op]),
            Err(Refused::Invalid(_))
        ));
    }
}

#[test]
fn a_new_look_keeps_the_workbook_font_and_existing_styles() {
    let styles = STYLES.replace(
        r#"<sz val="11"/><name val="Calibri"/>"#,
        r#"<sz val="13.5"/><name val="Cambria"/>"#,
    );
    let file = xlsx_file_with(
        &SHEET.replace(" x14ac:custom=\"kept\"", " ht=\"20\""),
        WORKBOOK,
        &styles,
    );
    let mut model = read(&file);
    ops(
        &mut model,
        vec![Op::FormatRange {
            sheet: "Data".to_owned(),
            range: "A2:A2".to_owned(),
            look: crate::model::Look {
                bold: true,
                strike: true,
                fill: Some("00FF00".to_owned()),
                number_format: Some("0.00%".to_owned()),
                vertical: Some("center".to_owned()),
                ..crate::model::Look::default()
            },
        }],
    )
    .unwrap();
    let new_file = saved(&model, &file);
    let again = read(&new_file);
    let snapshot = Xlsx::snapshot(&again).0;
    let style = snapshot["sheets"][0]["cells"]["1"]["0"]["style"]
        .as_u64()
        .unwrap();
    assert_eq!(style, 2);
    assert_eq!(
        snapshot["defaultFont"],
        json!({ "name": "Cambria", "size": 13.5 })
    );
    assert_eq!(snapshot["looks"][2]["font"], "Cambria");
    assert_eq!(snapshot["looks"][2]["size"], 13.5);
    assert_eq!(snapshot["looks"][2]["fill"], "00FF00");
    assert_eq!(snapshot["looks"][2]["numberFormat"], "0.00%");
    assert_eq!(snapshot["looks"][2]["strike"], true);
    assert_eq!(snapshot["looks"][2]["vertical"], "center");
    assert_eq!(snapshot["looks"][1]["color"], "FF0000");
}

#[test]
fn an_invalid_style_in_an_outside_edit_cannot_commit_just_the_calendar_or_lose_the_value() {
    use document::{Document, Effect, Input};

    let original = xlsx_file();
    let mut live = Document::<Xlsx>::open(original.clone(), 1, Default::default()).unwrap();
    let outside = |style| Input::FileChanged {
        file: xlsx_file_with(
            &part(&original, "xl/worksheets/sheet1.xml").replace(
                r#"<c r="A2"><v>3"#,
                &format!(r#"<c r="A2" s="{style}"><v>42"#),
            ),
            &WORKBOOK.replace("<sheets>", r#"<workbookPr date1904="true"/><sheets>"#),
            STYLES,
        ),
        writer: "Alice".to_owned(),
    };

    assert!(live.step(outside(99)).is_empty());
    assert_eq!(live.rev(), 0);
    assert_eq!(live.model(), &read(&original));
    assert!(live.step(outside(1)).contains(&Effect::FileTaken));
    assert!(live.model().dates_from_1904);
    assert_eq!(cell_value(live.model(), "A2"), 42.0);
    assert_eq!(live.model().sheets[0].cells[&(1, 0)].style, Some(1));
}

#[test]
fn an_outside_format_keeps_pending_values_and_local_styles_at_the_same_index() {
    let file = xlsx_file();
    let original = read(&file);
    let mut local = original.clone();
    ops(&mut local, vec![set("A2", Value::Number(42.0))]).unwrap();
    format(
        &mut local,
        "B1:B1048576",
        crate::model::Look {
            italic: true,
            ..Default::default()
        },
    );
    let mut other = original.clone();
    format(
        &mut other,
        "A2",
        crate::model::Look {
            underline: true,
            ..Default::default()
        },
    );
    let outside = saved(&other, &file);
    for update in Xlsx::compare(&original, &read(&outside)) {
        change(&mut local, update);
    }

    let reopened = read(&saved(&local, &outside));
    assert_eq!(cell_value(&reopened, "A2"), 42.0);
    let sheet = &reopened.sheets[0];
    let own = sheet.cells[&(0, 1)].style.unwrap();
    let imported = sheet.cells[&(1, 0)].style.unwrap();
    assert_eq!(sheet.column_styles[&1], own);
    assert!(reopened.looks[own as usize].italic);
    assert!(reopened.looks[imported as usize].underline);
}

#[test]
fn replacing_a_style_slot_cannot_retarget_pending_or_stale_editor_changes() {
    let file = xlsx_file();
    let base = read(&file);
    let mut outside = base.clone();
    outside.looks[1].color = Some("0000FF".to_owned());
    let updates = Xlsx::compare(&base, &outside);
    assert!(!updates.is_empty());
    assert!(
        Xlsx::sendable(
            &base,
            &Change::Group {
                changes: updates.clone()
            }
        )
        .is_err()
    );

    let paint = || {
        serde_json::from_value::<Change>(json!({
            "kind":"cells", "sheet":"1", "cells":[{"row":1,"column":0,"style":1}]
        }))
        .unwrap()
    };
    let mut edited = base.clone();
    change(&mut edited, paint());
    assert!(!Xlsx::can_merge(&base, &edited, &outside, &updates, &[]));
    assert!(Xlsx::can_merge(&base, &base, &outside, &updates, &[]));

    let mut current = base;
    let since: Vec<_> = updates
        .into_iter()
        .map(|update| {
            change(&mut current, update.clone());
            document::Ordered {
                rev: 1,
                seq: 0,
                author: "File".into(),
                client: "file:test".into(),
                change: update,
            }
        })
        .collect();
    assert!(matches!(
        Xlsx::apply(&mut current, paint(), &since, &mut Assets::default()),
        Err(Refused::Behind(_))
    ));
    assert_eq!(current, outside);
}

fn format(model: &mut Model, range: &str, look: crate::model::Look) {
    ops(
        model,
        vec![Op::FormatRange {
            sheet: "Data".to_owned(),
            range: range.to_owned(),
            look,
        }],
    )
    .unwrap();
}

#[test]
fn inserted_rows_move_cells_and_formulas() {
    let file = xlsx_file();
    let mut model = read(&file);
    ops(
        &mut model,
        vec![Op::InsertRows {
            sheet: "Data".to_owned(),
            at: 1,
            count: 2,
        }],
    )
    .unwrap();
    let new_file = saved(&model, &file);
    let again = read(&new_file);
    let snapshot = Xlsx::snapshot(&again).0;
    assert_eq!(snapshot["sheets"][0]["cells"]["4"]["0"]["formula"], "A1+A4");
    assert_eq!(cell_value(&again, "A5"), 5.0);
    assert_eq!(cell_value(&again, "A4"), 3.0);
}

#[test]
fn moved_rows_take_what_points_at_them() {
    let sheet = SHEET
        .replace(" x14ac:custom=\"kept\"", "")
        .replace(
            r#"<row r="2">"#,
            r#"<row r="2" ht="33" s="1" customFormat="1">"#,
        )
        .replace(
            "</mergeCells>",
            r#"</mergeCells><conditionalFormatting sqref="A2:A3 B4"><cfRule type="cellIs" priority="1" operator="greaterThan"><formula>1</formula></cfRule></conditionalFormatting><conditionalFormatting sqref="A1"><cfRule type="cellIs" priority="2" operator="greaterThan"><formula>1</formula></cfRule></conditionalFormatting>"#,
        );
    let workbook = WORKBOOK.replace(
        "</sheets>",
        r#"</sheets><definedNames><definedName name="Top">Data!$A$2:$A$3</definedName></definedNames>"#,
    );
    let file = xlsx_file_with(&sheet, &workbook, STYLES);
    let mut model = read(&file);
    ops(
        &mut model,
        vec![Op::InsertRows {
            sheet: "Data".to_owned(),
            at: 1,
            count: 2,
        }],
    )
    .unwrap();
    let new_file = saved(&model, &file);
    let xml = part(&new_file, "xl/worksheets/sheet1.xml");
    assert!(xml.contains(r#"<row r="4" s="1" customFormat="1" ht="33" customHeight="1">"#));
    assert!(xml.contains(r#"sqref="A4:A5 B6""#));
    assert!(xml.contains(r#"sqref="A1""#));
    assert!(xml.contains(r#"ref="A11:B11""#));
    assert!(part(&new_file, "xl/workbook.xml").contains("Data!$A$4:$A$5"));
    let again = read(&new_file);
    assert_eq!(Xlsx::snapshot(&again).0["sheets"][0]["heights"]["3"], 33.0);
}

#[test]
fn renames_are_unique_and_survive_a_save_and_an_external_swap() {
    let workbook = WORKBOOK.replace(r#"name="Data""#, "name = 'D&#97;ta'")
        .replace("</sheets>", r#"</sheets><definedNames><definedName name="Top">Data!$A$2:$A$3</definedName></definedNames>"#);
    let sheet = SHEET
        .replace(" x14ac:custom=\"kept\"", "")
        .replace("A1+A2", "data!A1+'Data'!A2");
    let file = xlsx_file_with(&sheet, &workbook, STYLES);
    let mut model = read(&file);
    ops(
        &mut model,
        vec![Op::AddSheet {
            name: "Other".into(),
        }],
    )
    .unwrap();
    let before = model.clone();
    let rename = |name: &str| Op::RenameSheet {
        sheet: "Data".into(),
        name: name.into(),
    };
    for name in [
        "oTHER",
        "  ",
        "Bad/Name",
        "'End",
        "History",
        "12345678901234567890123456789012",
    ] {
        assert!(ops(&mut model, vec![rename(name)]).is_err(), "{name}");
        assert_eq!(model, before);
    }
    ops(&mut model, vec![rename("O'Neil & Co")]).unwrap();
    let mut reopened = read(&saved(&model, &file));
    assert_eq!(reopened.sheets[0].name, "O'Neil & Co");

    assert_eq!(reopened.names[0].text, "'O''Neil & Co'!$A$2:$A$3");
    assert_eq!(
        reopened.sheets[0].cells[&(2, 0)].formula.as_deref(),
        Some("'O''Neil & Co'!A1+'O''Neil & Co'!A2")
    );
    let mut swapped = reopened.clone();
    let [first, second] = swapped.sheets.as_mut_slice() else {
        unreachable!()
    };
    std::mem::swap(&mut first.name, &mut second.name);
    swapped.names[0].text = "'Other'!$A$2:$A$3".into();
    swapped.sheets[0].cells.get_mut(&(2, 0)).unwrap().formula =
        Some("'Other'!A1+'Other'!A2".into());
    for change in Xlsx::compare(&reopened, &swapped) {
        Xlsx::apply(&mut reopened, change, &[], &mut Assets::default()).unwrap();
    }
    assert_eq!(reopened, swapped);
}

#[test]
fn a_file_can_keep_sheet_names_that_new_edits_cannot_choose() {
    let file = xlsx_file();
    let mut open = read(&file);
    let mut outside = open.clone();
    let names = [
        "History",
        "data",
        "A sheet longer than thirty-one characters",
    ];
    for name in names {
        let added = Change::AddSheet {
            id: (outside.sheets.len() + 1).to_string(),
            name: name.into(),
            index: None,
            source: None,
        };
        assert!(Xlsx::sendable(&open, &added).is_err());
        change(&mut outside, added);
    }
    let theirs = saved(&outside, &file);
    let rels = "xl/_rels/workbook.xml.rels";
    let original = "xl/worksheets/sheetN2.xml";
    let theirs = package::rewrite(
        &theirs,
        &std::collections::BTreeMap::from([
            (
                rels.into(),
                Some(
                    part(&theirs, rels)
                        .replace("sheetN2.xml", "history.xml")
                        .into_bytes(),
                ),
            ),
            (
                "xl/worksheets/history.xml".into(),
                Some(part(&theirs, original).into_bytes()),
            ),
            (original.into(), None),
        ]),
    )
    .unwrap();
    for update in Xlsx::compare(&open, &read(&theirs)) {
        change(&mut open, update);
    }
    let add = |name: &str| Op::AddSheet { name: name.into() };
    let edit = Op::SetCell {
        sheet: "History".into(),
        cell: "A1".into(),
        value: Some(Value::Number(42.0)),
        formula: None,
    };
    ops(&mut open, vec![add("Notes"), edit]).unwrap();
    let again = read(&saved(&open, &theirs));
    let tabs: Vec<_> = again.sheets.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(tabs, ["Data", names[0], names[1], names[2], "Notes"]);
    assert_eq!(
        again.sheets[1].cells[&(0, 0)].value,
        Some(Value::Number(42.0))
    );
}

#[test]
fn a_new_sheet_cannot_inherit_references_to_a_deleted_sheet() {
    let file = xlsx_file();
    let mut model = read(&file);
    let add = Op::AddSheet {
        name: "Budget".into(),
    };
    ops(&mut model, vec![add.clone()]).unwrap();
    ops(
        &mut model,
        vec![set_formula("C1", "SUM(Budget!A1:B2)+Budget!B3")],
    )
    .unwrap();
    ops(
        &mut model,
        vec![Op::RemoveSheet {
            sheet: "Budget".into(),
        }],
    )
    .unwrap();
    ops(&mut model, vec![add]).unwrap();
    let again = read(&saved(&model, &file));
    assert_eq!(
        again.sheets[0].cells[&(0, 2)].formula.as_deref(),
        Some("SUM(#REF!)+#REF!")
    );
}

#[test]
fn a_stale_edit_cannot_follow_a_numeric_tab_name_to_another_sheet() {
    let file = xlsx_file();
    let mut model = read(&file);
    ops(&mut model, vec![Op::AddSheet { name: "1".into() }]).unwrap();
    let since = [document::Ordered {
        rev: 2,
        seq: 1,
        author: "Alex".into(),
        client: "other".into(),
        change: ops(
            &mut model,
            vec![Op::RenameSheet {
                sheet: "1".into(),
                name: "Notes".into(),
            }],
        )
        .unwrap(),
    }];
    let edit = Change::Ops {
        ops: vec![Op::SetCell {
            sheet: "1".into(),
            cell: "A1".into(),
            value: Some(Value::Number(90.0)),
            formula: None,
        }],
    };
    assert!(matches!(
        Xlsx::apply(&mut model, edit, &since, &mut Assets::default()),
        Err(Refused::Behind(_))
    ));
    let unrelated = Change::Ops {
        ops: vec![set("B1", Value::Number(5.0))],
    };
    Xlsx::apply(&mut model, unrelated, &since, &mut Assets::default()).unwrap();
    let again = read(&saved(&model, &file));
    assert_eq!(cell_value(&again, "A1"), json!(2.0));
    assert_eq!(cell_value(&again, "B1"), json!(5.0));
}

#[test]
fn a_sheet_local_name_follows_its_sheet_through_tab_insertion() {
    let workbook = WORKBOOK.replace(
        "</sheets>",
        r#"</sheets><definedNames><definedName name="Top" localSheetId="0">Data!$A$2</definedName><definedName name="All">Data!$A$1</definedName></definedNames>"#,
    );
    let file = xlsx_file_with(
        &SHEET.replace(" x14ac:custom=\"kept\"", ""),
        &workbook,
        STYLES,
    );
    let mut model = read(&file);
    change(
        &mut model,
        Change::AddSheet {
            id: "new".into(),
            index: Some(0),
            name: "Overview".into(),
            source: None,
        },
    );
    let inserted = saved(&model, &file);
    let mut again = read(&inserted);
    assert_eq!(
        again.names[0].sheet_number,
        Some(again.named("Data").unwrap().number)
    );
    ops(
        &mut again,
        vec![Op::RemoveSheet {
            sheet: "Data".into(),
        }],
    )
    .unwrap();
    let after = read(&saved(&again, &inserted));
    assert_eq!(after.names.len(), 1);
    assert_eq!(after.names[0].name, "All");
    assert_eq!(after.names[0].text, "#REF!");
}

#[test]
fn insertion_cannot_push_a_formatted_column_off_the_sheet() {
    let file = xlsx_file();
    let mut model = read(&file);
    format(
        &mut model,
        "XFD1:XFD1048576",
        crate::model::Look {
            bold: true,
            ..Default::default()
        },
    );
    let before = model.sheets[0].column_styles.clone();
    assert!(
        ops(
            &mut model,
            vec![Op::InsertColumns {
                sheet: "Data".into(),
                at: 0,
                count: 1
            }]
        )
        .is_err()
    );
    assert_eq!(model.sheets[0].column_styles, before);
}

#[test]
fn numeric_tab_names_select_the_same_sheet_for_reading_pointing_and_editing() {
    let mut model = read(&xlsx_file());
    ops(&mut model, vec![Op::AddSheet { name: "1".into() }]).unwrap();
    let query = Query::Read {
        sheet: Some("1".into()),
        range: Some("A1".into()),
    };
    let place = Xlsx::query_place(&model, &query).unwrap();
    assert_eq!(place["sheet"], model.sheets[1].id);
    let answer = Xlsx::query(&model, query);
    assert_eq!(answer.0["sheets"], json!([{"name":"1","cells":[]}]));
    ops(
        &mut model,
        vec![Op::RenameSheet {
            sheet: "1".into(),
            name: "Notes".into(),
        }],
    )
    .unwrap();
    assert_eq!(model.sheets[0].name, "Data");
    assert_eq!(model.sheets[1].name, "Notes");
}

#[test]
fn a_removed_sheet_leaves_no_part_behind() {
    let file = xlsx_file();
    let mut model = read(&file);
    let apply = |model: &mut Model, change| {
        Xlsx::apply(model, change, &[], &mut Assets::default()).unwrap();
    };
    apply(
        &mut model,
        Change::AddSheet {
            id: "added".to_owned(),
            name: "Added".to_owned(),
            index: None,
            source: None,
        },
    );
    let with_sheet = saved(&model, &file);
    assert!(
        Package::open(&with_sheet)
            .unwrap()
            .has("xl/worksheets/sheetN2.xml")
    );
    apply(
        &mut model,
        Change::RemoveSheet {
            sheet: "added".to_owned(),
        },
    );
    let without_sheet = saved(&model, &with_sheet);
    assert!(
        !Package::open(&without_sheet)
            .unwrap()
            .has("xl/worksheets/sheetN2.xml")
    );
    assert!(!part(&without_sheet, "xl/_rels/workbook.xml.rels").contains("sheetN2"));
    assert!(!part(&without_sheet, "[Content_Types].xml").contains("sheetN2"));
    assert!(part(&without_sheet, "[Content_Types].xml").contains("sheet1.xml"));
}

fn change(model: &mut Model, change: Change) {
    Xlsx::apply(model, change, &[], &mut Assets::default()).unwrap();
}

fn freeze(top: u32, left: u32, rows: u32, columns: u32) -> Change {
    Change::Freeze {
        sheet: "1".to_owned(),
        top,
        left,
        rows,
        columns,
    }
}

fn hide(rows: &[(u32, bool)], columns: &[(u32, bool)]) -> Change {
    Change::Hidden {
        sheet: "1".to_owned(),
        rows: rows.iter().copied().collect(),
        columns: columns.iter().copied().collect(),
    }
}

#[test]
fn hidden_lines_and_frozen_panes_reach_the_file() {
    let file = xlsx_file();
    let mut model = read(&file);
    change(&mut model, hide(&[(1, true), (11, true)], &[(2, true)]));
    change(&mut model, freeze(0, 0, 1, 2));
    let hidden = saved(&model, &file);
    let xml = part(&hidden, "xl/worksheets/sheet1.xml");
    assert!(xml.contains(r#"<sheetViews><sheetView workbookViewId="0"><pane xSplit="2" ySplit="1" topLeftCell="C2" activePane="bottomRight" state="frozen"/></sheetView></sheetViews><cols><col min="3" max="3" hidden="1"/></cols><sheetData>"#));
    assert!(xml.contains(r#"<row r="2" hidden="1">"#));
    assert!(xml.contains(r#"<row r="12" hidden="1"></row>"#));
    let again = read(&hidden);
    assert_eq!(saved(&again, &hidden), hidden);
    let sheet = &Xlsx::snapshot(&again).0["sheets"][0];
    assert_eq!(sheet["hiddenRows"], json!([1, 11]));
    assert_eq!(sheet["hiddenColumns"], json!([2]));
    assert_eq!(
        sheet["frozen"],
        json!({ "top": 0, "left": 0, "rows": 1, "columns": 2 })
    );
    assert_eq!(
        Xlsx::compare(&read(&file), &again),
        vec![
            hide(&[(1, true), (11, true)], &[(2, true)]),
            freeze(0, 0, 1, 2)
        ]
    );

    change(&mut model, hide(&[(1, false), (11, false)], &[(2, false)]));
    change(&mut model, freeze(0, 0, 0, 0));
    let xml = part(&saved(&model, &hidden), "xl/worksheets/sheet1.xml");
    assert!(!xml.contains("hidden") && !xml.contains("<cols") && !xml.contains("<pane"));
}

#[test]
fn lookups_and_copied_formulas_keep_their_own_inputs_on_read_and_save() {
    let file = xlsx_file();
    let mut model = read(&file);
    let mut changes = vec![
        set("D1", Value::Number(7.)),
        set("E1", Value::Number(3.125)),
        set_formula("F1", "MATCH(TRUE,{1,TRUE},0)"),
        set_formula("G1", r#"LEN("A🦀")"#),
    ];
    for row in 1..=40 {
        changes.push(set(&format!("J{row}"), Value::Number(7.)));
        changes.push(set_formula(
            &format!("K{row}"),
            &format!("ROUNDUP(VLOOKUP(J{row},$D$1:$E$1,2,0),{})", row % 2),
        ));
    }
    ops(&mut model, changes).unwrap();
    let rows = cells(&model);
    let saved = read(&saved(&model, &file));
    let check = |name: &str, row, col, expected| {
        let cell = rows
            .as_array()
            .unwrap()
            .iter()
            .find(|cell| cell["cell"] == name)
            .unwrap();
        assert_eq!(cell["value"], expected, "{name}");
        assert_eq!(
            saved.sheets[0].cells[&(row, col)].value,
            Some(Value::Number(expected)),
            "{name}"
        );
    };
    for row in 1..=40 {
        check(
            &format!("K{row}"),
            row - 1,
            10,
            if row % 2 == 1 { 3.2 } else { 4. },
        );
    }
    check("F1", 0, 5, 2.);
    check("G1", 0, 6, 3.);
}

#[test]
fn formulas_preserve_excel_text_and_date_rules_through_save() {
    let file = xlsx_file();
    let mut model = read(&file);
    ops(
        &mut model,
        vec![
            set_formula("D1", r#"TEXTJOIN(",",,"a","","b")"#),
            set_formula("E1", r#"TEXTJOIN(",",FALSE,"a","","b")"#),
            set_formula("F1", "EOMONTH(DATE(9999,12,1),1)"),
            set_formula("G1", r#"LEN(REPT("🦀",16384))"#),
        ],
    )
    .unwrap();
    let saved = read(&saved(&model, &file));
    for (col, expected) in [
        (3, Value::Text("a,b".into())),
        (4, Value::Text("a,,b".into())),
        (
            5,
            Value::Error {
                error: "#NUM!".into(),
            },
        ),
        (
            6,
            Value::Error {
                error: "#VALUE!".into(),
            },
        ),
    ] {
        assert_eq!(saved.sheets[0].cells[&(0, col)].value, Some(expected));
    }
}

#[test]
fn an_agent_paste_only_conflicts_with_cells_it_writes() {
    let mut model = read(&xlsx_file());
    let mut since = [document::Ordered {
        rev: 1,
        seq: 1,
        author: "Alex".into(),
        client: "editor".into(),
        change: ops(&mut model, vec![set("B2", Value::Number(42.0))]).unwrap(),
    }];
    let paste = Change::Ops {
        ops: vec![Op::SetRange {
            sheet: "Data".into(),
            start: "A1".into(),
            rows: vec![
                vec![Some(Value::Number(3.0)), None],
                vec![Some(Value::Number(5.0))],
            ],
        }],
    };
    Xlsx::apply(&mut model, paste.clone(), &since, &mut Assets::default()).unwrap();
    assert_eq!(cell_value(&model, "B2"), 42.0);
    assert_eq!(cell_value(&model, "A2"), 5.0);
    since[0].change = ops(&mut model, vec![set("A2", Value::Number(7.0))]).unwrap();
    assert!(
        matches!(Xlsx::apply(&mut model, paste.clone(), &since, &mut Assets::default()),
        Err(Refused::Behind(reason)) if reason.contains("Data!A2") && reason.contains("Alex"))
    );
    since[0].change = Change::Rows {
        sheet: "1".into(),
        at: 0,
        count: 1,
    };
    assert!(matches!(
        Xlsx::apply(&mut model, paste, &since, &mut Assets::default()),
        Err(Refused::Behind(_))
    ));
    assert_eq!(cell_value(&model, "A2"), 7.0);
}

#[test]
fn a_sparse_clear_keeps_styles_and_round_trips_after_other_edits() {
    let file = xlsx_file();
    let mut model = read(&file);
    let mut replay = model.clone();
    let change = ops(
        &mut model,
        vec![
            set("XFD1048576", Value::Bool(true)),
            Op::FormatRange {
                sheet: "Data".into(),
                range: "D1:E2".into(),
                look: crate::model::Look {
                    bold: true,
                    ..Default::default()
                },
            },
            Op::ClearRange {
                sheet: "Data".into(),
                range: "A1:XFD1048576".into(),
            },
        ],
    )
    .unwrap();
    let on_wire = serde_json::to_vec(&change).unwrap();
    Xlsx::apply(
        &mut replay,
        serde_json::from_slice(&on_wire).unwrap(),
        &[],
        &mut Assets::default(),
    )
    .unwrap();
    assert_eq!(replay, model);
    let saved = read(&saved(&model, &file));
    let cells = &saved.sheets[0].cells;
    assert_eq!(cells.len(), 5);
    assert_eq!(cells[&(0, 0)].style, Some(1));
    assert_eq!(cells[&(1, 4)].style, Some(2));
    assert!(
        cells
            .values()
            .all(|cell| cell.value.is_none() && cell.formula.is_none())
    );
}

#[test]
fn a_stale_range_conflicts_even_when_another_editor_cleared_it() {
    let mut model = read(&xlsx_file());
    let clear = |range: &str| Op::ClearRange {
        sheet: "Data".into(),
        range: range.into(),
    };
    let since = [document::Ordered {
        rev: 1,
        seq: 1,
        author: "Alex".into(),
        client: "editor".into(),
        change: ops(&mut model, vec![clear("B2:C3")]).unwrap(),
    }];
    assert_eq!(cell_value(&model, "A2"), 3.0);
    assert!(!model.sheets[0].cells.contains_key(&(2, 1)));
    for op in [clear("C3:F9"), set("C3", Value::Bool(true))] {
        assert!(matches!(
            Xlsx::apply(&mut model, Change::Ops { ops: vec![op] }, &since, &mut Assets::default()),
            Err(Refused::Behind(reason)) if reason.contains("Data!C3")
        ));
    }
    Xlsx::apply(
        &mut model,
        Change::Ops {
            ops: vec![clear("D1:D4")],
        },
        &since,
        &mut Assets::default(),
    )
    .unwrap();
}

#[test]
fn whole_column_formats_stay_sparse_and_follow_insertions_and_new_cells() {
    let original = xlsx_file();
    let mut model = read(&original);
    let look = crate::model::Look {
        bold: true,
        ..Default::default()
    };
    let count = model.sheets[0].cells.len();
    format(&mut model, "B1:C1048576", look);
    assert_eq!(model.sheets[0].cells.len(), count);
    assert_eq!(model.sheets[0].cells[&(0, 1)].style, Some(2));
    let file = saved(&model, &original);
    let mut opened = read(&file);
    assert_eq!(opened.sheets[0].cells.len(), count);
    assert_eq!(
        Xlsx::snapshot(&opened).0["sheets"][0]["columnStyles"],
        json!({"1":2,"2":2})
    );
    let mut again = read(&original);
    for change in Xlsx::compare(&again, &opened) {
        Xlsx::apply(&mut again, change, &[], &mut Assets::default()).unwrap();
    }
    assert_eq!(
        again.sheets[0].column_styles,
        opened.sheets[0].column_styles
    );
    assert_eq!(again.looks, opened.looks);
    ops(
        &mut opened,
        vec![
            Op::InsertColumns {
                sheet: "Data".into(),
                at: 1,
                count: 1,
            },
            set("D19", Value::Number(17.0)),
        ],
    )
    .unwrap();
    let moved = read(&saved(&opened, &file));
    assert_eq!(
        Xlsx::snapshot(&moved).0["sheets"][0]["columnStyles"],
        json!({"2":2,"3":2})
    );
    assert_eq!(moved.sheets[0].cells[&(18, 3)].style, Some(2));
}

#[test]
fn an_external_reset_of_column_width_survives_a_pending_cell_edit() {
    let file = xlsx_file();
    let outside = read(&file);
    let mut base = outside.clone();
    base.sheets[0].widths.insert(0, 25.0);
    let mut live = base.clone();
    ops(&mut live, vec![set("B3", Value::Number(42.0))]).unwrap();
    for change in Xlsx::compare(&base, &outside) {
        Xlsx::apply(&mut live, change, &[], &mut Assets::default()).unwrap();
    }
    let reopened = read(&saved(&live, &file));
    assert_eq!(reopened.sheets[0].widths, outside.sheets[0].widths);
    assert_eq!(
        reopened.sheets[0].cells[&(2, 1)].value,
        Some(Value::Number(42.0))
    );
}

#[test]
fn invalid_layout_changes_cannot_enter_the_workbook() {
    let mut model = read(&xlsx_file());
    let before = model.clone();
    for change in [
        json!({"kind":"size","sheet":"1","widths":{"16384":10}}),
        json!({"kind":"size","sheet":"1","widths":{"0":10},"heights":{"1048576":25}}),
        json!({"kind":"merges","sheet":"1","add":[[0,0,1,16384]]}),
        json!({"kind":"merges","sheet":"1","add":[[8,1,7,2]]}),
    ] {
        let change = serde_json::from_value(change).unwrap();
        assert!(matches!(
            Xlsx::apply(&mut model, change, &[], &mut Assets::default()),
            Err(Refused::Invalid(_))
        ));
        assert_eq!(model, before);
    }
}

#[test]
fn an_oversized_format_is_refused_before_writing_any_part_of_the_batch() {
    let mut model = read(&xlsx_file());
    let before = model.clone();
    let style = |range: &str| Op::FormatRange {
        sheet: "Data".into(),
        range: range.into(),
        look: Default::default(),
    };
    for batch in [
        vec![set("A1", Value::Bool(false)), style("A2:XFD1048576")],
        vec![style("A2:A1048576"), style("B1:B4")],
    ] {
        assert!(matches!(ops(&mut model, batch), Err(Refused::Invalid(_))));
        assert_eq!(model, before);
    }
}

#[test]
fn a_refused_batch_leaves_values_and_style_tables_intact() {
    let mut model = read(&xlsx_file());
    let before = model.clone();
    let paint = |sheet: &str| Change::Cells {
        sheet: sheet.into(),
        cells: vec![crate::CellChange {
            look: Some(crate::model::Look {
                fill: Some("FF3322".into()),
                ..Default::default()
            }),
            ..Default::default()
        }],
    };
    for changes in [
        vec![paint("1"), paint("missing")],
        vec![paint("1"), Change::RemoveSheet { sheet: "1".into() }],
    ] {
        assert!(
            Xlsx::apply(
                &mut model,
                Change::Group { changes },
                &[],
                &mut Assets::default()
            )
            .is_err()
        );
        assert_eq!(model, before);
    }
}

#[test]
fn reading_a_literal_range_never_waits_for_formulas_elsewhere() {
    let model = read(&xlsx_file());
    let read_range = |range: &str| {
        crate::ops::answer(
            &model,
            &Query::Read {
                sheet: Some("Data".into()),
                range: Some(range.into()),
            },
            Duration::ZERO,
        )
    };
    let result = read_range("A1:A2");
    assert!(result.get("problem").is_none());
    assert_eq!(result["sheets"][0]["cells"].as_array().unwrap().len(), 2);
    let mixed = read_range("A2:A3");
    assert!(mixed["problem"].is_string());
    let cells = &mixed["sheets"][0]["cells"];
    assert_eq!(cells[0]["value"], 3.0);
    assert!(cells[1]["value"].is_null());
    assert_eq!(cells[1]["formula"], "A1+A2");
    for invalid in ["wrong", "C3:A1", "XFE1", "A1048577"] {
        let result = read_range(invalid);
        assert!(result["problem"].is_string());
        assert_eq!(result["sheets"], json!([]));
    }
}

#[test]
fn a_literal_sheet_needs_no_evaluation_or_copy() {
    let file = xlsx_file_with(
        r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1"><v>42</v></c></row></sheetData></worksheet>"#,
        WORKBOOK,
        STYLES,
    );
    let model = read(&file);
    let result = crate::calculate::calculated(&model, Duration::ZERO).unwrap();
    assert!(matches!(result.model, std::borrow::Cow::Borrowed(_)));
    assert_eq!(
        crate::write::write(&model, &file, Duration::ZERO).unwrap(),
        file
    );
}

#[test]
fn replacing_a_sheet_does_not_revive_a_selection_on_it() {
    let change = Change::Group {
        changes: vec![
            Change::RemoveSheet {
                sheet: "old".into(),
            },
            Change::AddSheet {
                id: "old".into(),
                name: "Restored".into(),
                index: None,
                source: None,
            },
        ],
    };
    assert_eq!(
        Xlsx::retarget(&json!({"sheet":"old","row":1,"column":2}), &change),
        Some(json!(null))
    );
    assert_eq!(
        Xlsx::retarget(&json!({"sheet":"other","row":1,"column":2}), &change),
        None
    );
}

fn edited(original: &[u8], body: serde_json::Value) -> document::Document<Xlsx> {
    use document::{CONTRACT, Document, Input, ToDocument, Viewer, contract};

    let mut live = Document::<Xlsx>::open(original.to_vec(), 1, Default::default()).unwrap();
    live.step(Input::Connected {
        recovery: false,
        pipe: 1,
        viewer: Viewer {
            id: "ana".into(),
            name: "Ana".into(),
            can_edit: true,
        },
    });
    live.step(Input::Message {
        pipe: 1,
        frame: contract::encode_message(&ToDocument::Join {
            contract: CONTRACT,
            client: "ana".into(),
            epoch: 0,
            rev: 0,
            fresh: true,
        }),
    });
    live.step(Input::Message {
        pipe: 1,
        frame: contract::encode_message(&ToDocument::Change {
            seq: 1,
            base: 0,
            body,
        }),
    });
    live
}

fn with_local_tab(original: &[u8]) -> document::Document<Xlsx> {
    let live = edited(
        original,
        json!({
            "kind": "group",
            "changes": [
                { "kind": "addSheet", "id": "k9a8s7d6", "name": "LocalTab" },
                { "kind": "cells", "sheet": "k9a8s7d6", "cells": [{ "row": 0, "column": 0, "value": 99 }] }
            ]
        }),
    );
    assert_eq!(live.model().sheets.len(), 2);
    assert_eq!(live.model().sheets[1].number, 2);
    live
}

#[test]
fn a_journal_rotated_after_adding_a_tab_can_recover_the_next_unsaved_cell() {
    use document::{Document, Effect, Input, Restored, ToDocument, contract};

    let original = xlsx_file();
    let mut live = with_local_tab(&original);
    let written = saved(live.model(), &original);
    live.step(Input::Saved { rev: live.rev() });
    let restored = Restored {
        epoch: 2,
        first_rev: live.rev(),
        seqs: live.seqs().clone(),
        ids: live.file_ids(),
        saved: vec![],
    };
    live.step(Input::Rebased {
        file: written.clone(),
        epoch: 2,
    });
    let effects = live.step(Input::Message {
        pipe: 1,
        frame: contract::encode_message(&ToDocument::Change {
            seq: 2,
            base: live.rev(),
            body: json!({"kind":"cells", "sheet":"k9a8s7d6", "cells":[{"row":2,"column":1,"value":123}]}),
        }),
    });
    let record = effects
        .into_iter()
        .find_map(|effect| match effect {
            Effect::Append(record) => Some(record),
            _ => None,
        })
        .unwrap();
    let reopened = Document::<Xlsx>::restore(written.clone(), restored, &[record]).unwrap();
    let disk = read(&saved(reopened.model(), &written));
    assert_eq!(
        disk.sheets[1].cells[&(2, 1)].value,
        Some(Value::Number(123.0))
    );
}

#[test]
fn a_new_tab_cannot_inherit_a_deleted_tabs_editor_id_from_a_losing_save() {
    use document::{Effect, Input, ToDocument, contract};

    let original = xlsx_file();
    let mut live = with_local_tab(&original);
    live.step(Input::Saved { rev: live.rev() });
    live.step(Input::Message {
        pipe: 1,
        frame: contract::encode_message(&ToDocument::Change {
            seq: 2,
            base: live.rev(),
            body: json!({"kind":"removeSheet","sheet":"k9a8s7d6"}),
        }),
    });
    live.step(Input::Saved { rev: live.rev() });
    let mut outside = read(&original);
    change(
        &mut outside,
        Change::AddSheet {
            id: "2".into(),
            name: "New".into(),
            index: None,
            source: None,
        },
    );
    let effects = live.step(Input::FileChanged {
        file: saved(&outside, &original),
        writer: "Excel".into(),
    });
    assert!(effects.contains(&Effect::FileTaken));
    assert!(live.model().sheet("k9a8s7d6").is_none());
    assert_eq!(live.model().sheet("2").unwrap().name, "New");
}

#[test]
fn filling_a_gap_in_sheet_numbers_cannot_overwrite_a_tab_with_that_editor_id() {
    let original = xlsx_file();
    let add = |id: &str, name: &str| Change::AddSheet {
        id: id.into(),
        name: name.into(),
        index: None,
        source: None,
    };
    let mut live = read(&original);
    change(&mut live, add("temporary", "Temporary"));
    change(
        &mut live,
        Change::RemoveSheet {
            sheet: "temporary".into(),
        },
    );
    ops(
        &mut live,
        vec![Op::AddSheet {
            name: "Agent".into(),
        }],
    )
    .unwrap();
    let written = saved(&live, &original);
    let mut outside = read(&written);
    change(&mut outside, add("2", "External"));
    outside.sheets.last_mut().unwrap().number = 2;
    let mut incoming = read(&saved(&outside, &written));
    Xlsx::match_ids(&mut incoming, &Xlsx::file_ids(&live));
    for edit in Xlsx::compare(&live, &incoming) {
        change(&mut live, edit);
    }
    assert_eq!(live.sheet("2").unwrap().name, "Agent");
    assert_eq!(live.named("External").unwrap().number, 2);
}

#[test]
fn concurrent_local_and_external_sheet_additions_cannot_collide_or_corrupt_workbook() {
    use document::{Effect, Input, ToDocument, contract};

    let original = xlsx_file();
    let mut live = with_local_tab(&original);

    // Concurrently, an external program adds a sheet with sheetId="2".
    let mut external_model = read(&original);
    change(
        &mut external_model,
        Change::AddSheet {
            id: "2".into(),
            name: "OutsideTab".into(),
            index: None,
            source: None,
        },
    );
    let external_file = saved(&external_model, &original);
    let effects = live.step(Input::FileChanged {
        file: external_file.clone(),
        writer: "Excel".into(),
    });
    assert!(!effects.contains(&Effect::FileTaken));
    assert_eq!(live.model().sheets.len(), 2);

    // Direct apply also refuses a duplicate sheet.number.
    let mut copy = live.model().clone();
    let colliding = Xlsx::compare(&read(&original), &read(&external_file));
    assert!(
        colliding
            .into_iter()
            .try_for_each(|c| Xlsx::apply(&mut copy, c, &[], &mut Assets::default()).map(drop))
            .is_err()
    );

    // Local sheet and its cell survive save intact without duplicate sheetId entries.
    let written = saved(live.model(), &original);
    let reopened = read(&written);
    assert_eq!(reopened.sheets.len(), 2);
    assert_eq!(reopened.sheets[1].name, "LocalTab");
    assert_eq!(
        reopened.sheets[1].cells[&(0, 0)].value,
        Some(Value::Number(99.0))
    );
    live.step(Input::Saved { rev: live.rev() });
    let mut outside = reopened;
    ops(&mut outside, vec![set("A1", Value::Number(27.0))]).unwrap();
    let from_disk = |model: &Model| Input::FileChanged {
        file: saved(model, &written),
        writer: "Excel".into(),
    };
    assert!(live.step(from_disk(&outside)).contains(&Effect::FileTaken));
    assert_eq!(cell_value(live.model(), "A1"), 27.0);
    assert!(live.model().sheet("k9a8s7d6").is_some());
    ops(
        &mut outside,
        vec![Op::SetCell {
            sheet: "LocalTab".into(),
            cell: "B2".into(),
            value: Some(Value::Number(42.0)),
            formula: None,
        }],
    )
    .unwrap();
    assert!(live.step(from_disk(&outside)).contains(&Effect::FileTaken));
    let tab = live.model().sheet("k9a8s7d6").unwrap();
    assert_eq!(tab.cells[&(0, 0)].value, Some(Value::Number(99.0)));
    assert_eq!(tab.cells[&(1, 1)].value, Some(Value::Number(42.0)));
    live.step(Input::Saved { rev: live.rev() });
    live.step(Input::Message {
        pipe: 1,
        frame: contract::encode_message(&ToDocument::Change {
            seq: 2,
            base: live.rev(),
            body: json!({"kind":"removeSheet","sheet":"k9a8s7d6"}),
        }),
    });
    ops(&mut outside, vec![set("A1", Value::Number(33.0))]).unwrap();
    assert!(live.step(from_disk(&outside)).contains(&Effect::FileTaken));
    assert_eq!(cell_value(live.model(), "A1"), 33.0);
    assert_eq!(live.model().sheets.len(), 1);
}

#[test]
fn outside_writes_cannot_overwrite_conflicting_local_edits_or_misalign_shifted_sheets() {
    use document::{Effect, Input};

    let original = xlsx_file();
    let open_with = |body| edited(&original, body);

    let mut outside_b2 = read(&original);
    ops(&mut outside_b2, vec![set("B2", Value::Number(77.0))]).unwrap();
    let outside_b2_file = saved(&outside_b2, &original);

    // 1. Local row shift + external cell edit on the same sheet -> refused.
    let mut shifted = open_with(json!({ "kind": "rows", "sheet": "1", "at": 0, "count": 2 }));
    assert!(
        !shifted
            .step(Input::FileChanged {
                file: outside_b2_file.clone(),
                writer: "Excel".into(),
            })
            .contains(&Effect::FileTaken)
    );

    // 2. Local cell edit on B2 + external cell edit on B2 -> refused.
    let mut conflicting = open_with(json!({
        "kind": "cells",
        "sheet": "1",
        "cells": [{ "row": 1, "column": 1, "value": 11 }]
    }));
    assert!(
        !conflicting
            .step(Input::FileChanged {
                file: outside_b2_file.clone(),
                writer: "Excel".into(),
            })
            .contains(&Effect::FileTaken)
    );
    assert_eq!(cell_value(conflicting.model(), "B2"), 11.0);

    // 3. Disjoint local edit on C1 + external edit on B2 -> merges cleanly.
    let mut disjoint = open_with(json!({
        "kind": "cells",
        "sheet": "1",
        "cells": [{ "row": 0, "column": 2, "value": 55 }]
    }));
    assert!(
        disjoint
            .step(Input::FileChanged {
                file: outside_b2_file,
                writer: "Excel".into(),
            })
            .contains(&Effect::FileTaken)
    );
    assert_eq!(cell_value(disjoint.model(), "C1"), 55.0);
    assert_eq!(cell_value(disjoint.model(), "B2"), 77.0);
}

#[test]
fn format_and_column_style_broadcast_their_assigned_style_index() {
    let mut model = read(&xlsx_file());
    let look = crate::model::Look {
        bold: true,
        color: Some("112233".into()),
        ..Default::default()
    };
    let formatted = Xlsx::apply(
        &mut model,
        Change::Format {
            sheet: "1".into(),
            range: [0, 0, 0, 0],
            look: look.clone(),
            style: None,
        },
        &[],
        &mut Assets::default(),
    )
    .unwrap();
    let Change::Format {
        style: Some(fmt_idx),
        ..
    } = formatted
    else {
        panic!("expected assigned style index on Format: {formatted:?}");
    };
    assert_eq!(model.looks[fmt_idx as usize], look);

    let col_look = crate::model::Look {
        italic: true,
        ..Default::default()
    };
    let col = Xlsx::apply(
        &mut model,
        Change::ColumnStyle {
            sheet: "1".into(),
            column: 2,
            look: Some(col_look.clone()),
            style: None,
        },
        &[],
        &mut Assets::default(),
    )
    .unwrap();
    let Change::ColumnStyle {
        style: Some(col_idx),
        ..
    } = col
    else {
        panic!("expected assigned style index on ColumnStyle: {col:?}");
    };
    assert_eq!(model.looks[col_idx as usize], col_look);
}
