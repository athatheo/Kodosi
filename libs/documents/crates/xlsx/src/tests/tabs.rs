use document::RefusedReason;

use super::*;

#[test]
fn a_renamed_sheet_keeps_its_references_and_a_removed_one_lends_them_to_no_other() {
    let file = book();
    let quoted = part(&file, WORKBOOK).replace(r#"name="Data""#, "name = 'D&#97;ta'");
    let cells = CELLS.replace("A1+A2", "data!A1+'Data'!A2");
    let file = with(&file, &[(WORKBOOK, &quoted), (SHEET, &cells)]);
    let mut open = Open::<Xlsx>::new(&file);
    let rename = |name: &str| json!({ "op": "renameSheet", "sheet": "Data", "name": name });
    let long = "x".repeat(32);
    for name in ["cHART", "  ", "Bad/Name", "'End", "History", &*long] {
        let refused = open.refused(0, ops(json!([rename(name)])));
        assert_eq!(refused, RefusedReason::Invalid);
    }
    let budget = json!({ "op": "addSheet", "name": "Budget" });
    open.edit(ops(json!([budget])));
    open.edit(ops(json!([
        calculate("C1", "SUM(Budget!A1:B2)+Budget!B3"),
        rename("O'Neil & Co"),
    ])));
    let new = save(&mut open, &file);
    let model = read(&new);
    let ours = "O'Neil & Co";
    assert_eq!(names(&model), [ours, "Chart", "Budget"]);
    assert_eq!(model.names[0].text, "'O''Neil & Co'!$A$2:$A$3");
    let sum = "'O''Neil & Co'!A1+'O''Neil & Co'!A2";
    assert_eq!(formula(&model, ours, "A3"), sum);
    open.edit(ops(json!([{ "op": "removeSheet", "sheet": "Budget" }])));
    open.edit(ops(json!([budget])));
    let model = read(&save(&mut open, &new));
    assert_eq!(formula(&model, ours, "C1"), "SUM(#REF!)+#REF!");
}

#[test]
fn a_removed_sheet_leaves_no_part_and_a_local_name_stays_with_its_sheet() {
    let file = tabs(&[(1, "Data", 1.0)]);
    let defined = r#"</sheets><definedNames><definedName name="Top" localSheetId="0">Data!$A$2</definedName><definedName name="All">Data!$A$1</definedName></definedNames>"#;
    let workbook = part(&file, WORKBOOK).replace("</sheets>", defined);
    let file = with(&file, &[(WORKBOOK, &workbook)]);
    let mut open = Open::<Xlsx>::new(&file);
    open.edit(json!({ "kind": "addSheet", "id": "new", "index": 0, "name": "Overview" }));
    let new = save(&mut open, &file);
    let added = "xl/worksheets/sheetN2.xml";
    assert_eq!(changed_parts(&file, &new), [TYPES, LINKS, WORKBOOK, added]);
    let model = read(&new);
    assert_eq!(names(&model), ["Overview", "Data"]);
    assert_eq!(model.names[0].sheet_number, Some(1));
    open.edit(ops(json!([{ "op": "removeSheet", "sheet": "Data" }])));
    let gone = open.save(&new);
    assert_eq!(changed_parts(&new, &gone), [TYPES, LINKS, WORKBOOK, SHEET]);
    let left = read(&gone).names;
    assert_eq!(left.len(), 1);
    assert_eq!((&*left[0].name, &*left[0].text), ("All", "#REF!"));
}

#[test]
fn a_tab_keeps_its_own_cells_whatever_numbers_excel_and_the_editor_give_it() {
    let three = [(1, "First", 10.0), (2, "Data", 20.0), (3, "Third", 30.0)];
    for outside in [&[three[1], three[0], three[2]][..], &three[1..]] {
        let mut open = Open::<Xlsx>::new(&tabs(&three));
        open.edit(ops(json!([set("A5", 7)])));
        let file = tabs(outside);
        assert!(open.outside(&file));
        let model = read(&open.save(&file));
        let sheets = model.sheets.iter();
        let found = sheets.map(|sheet| (&*sheet.name, number(&model, &sheet.name, "A1")));
        let expected = outside.iter().map(|(_, name, value)| (*name, Some(*value)));
        assert!(found.eq(expected));
        assert_eq!(number(&model, "Data", "A5"), Some(7.0));
    }

    // The editor made the tab, so it knows it by another id than the number in the file.
    let file = tabs(&[(1, "Data", 1.0)]);
    let mut open = Open::<Xlsx>::new(&file);
    open.edit(json!({ "kind": "addSheet", "id": "k9a8s7d6", "name": "Mine" }));
    open.edit(put("k9a8s7d6", 0, 0, 99));
    let new = save(&mut open, &file);
    open.rotate(&new);
    let renumbered = tabs(&[(1, "Data", 1.0), (2, "Mine", 98.0)]);
    assert!(open.outside(&renumbered));
    open.edit(put("k9a8s7d6", 4, 0, 7));
    let new = save(&mut open, &renumbered);
    assert_eq!(number(&read(&new), "Mine", "A1"), Some(98.0));
    assert_eq!(number(&read(&new), "Mine", "A5"), Some(7.0));

    // Another program can reuse the number of a removed tab it did not see.
    let mut open = Open::<Xlsx>::new(&file);
    open.edit(json!({ "kind": "addSheet", "id": "k9a8s7d6", "name": "Mine" }));
    open.edit(put("k9a8s7d6", 0, 0, 99));
    let new = save(&mut open, &file);
    open.edit(change("removeSheet", "k9a8s7d6", json!({})));
    open.save(&new);
    let theirs = ops(json!([{ "op": "addSheet", "name": "Theirs" }]));
    let mut other = Open::<Xlsx>::new(&file);
    other.edit(theirs.clone());
    assert!(open.outside(&other.save(&file)));
    assert_eq!(names(open.model()), ["Data", "Theirs"]);
    assert_eq!(open.model().sheets[1].id, "2");

    // An agent's tab has the id 2 and the number 3, and Excel gives the free number 2 to another one.
    let mut open = Open::<Xlsx>::new(&file);
    open.edit(json!({ "kind": "addSheet", "id": "short-lived", "name": "Mine" }));
    open.edit(change("removeSheet", "short-lived", json!({})));
    open.edit(theirs);
    let new = save(&mut open, &file);
    let entry = r#"<sheet name="Excel's" sheetId="2" r:id="rId9"/></sheets>"#;
    let workbook = part(&new, WORKBOOK).replace("</sheets>", entry);
    let links = part(&new, LINKS);
    let links = with_relationship(&links, "rId9", "worksheet", "worksheets/sheet9.xml");
    let parts = [
        (WORKBOOK, &*workbook),
        (LINKS, &links),
        (
            "xl/worksheets/sheet9.xml",
            "<worksheet><sheetData/></worksheet>",
        ),
    ];
    assert!(open.outside(&with(&new, &parts)));
    let sheets = open.model().sheets.iter();
    let sheets: Vec<_> = sheets.map(|sheet| (&*sheet.name, sheet.number)).collect();
    assert_eq!(sheets, [("Data", 1), ("Theirs", 3), ("Excel's", 2)]);
    assert_eq!(open.model().sheet("2").unwrap().name, "Theirs");
}

#[test]
fn a_file_can_have_names_that_an_edit_cannot_choose_but_no_sheet_that_cannot_be_read() {
    let long = "A sheet longer than thirty-one characters";
    let mut open = Open::<Xlsx>::new(&tabs(&[(1, "Data", 2.0)]));
    let file = tabs(&[
        (1, "Data", 2.0),
        (2, "History", 3.0),
        (3, "data", 4.0),
        (4, long, 5.0),
    ]);
    assert!(open.outside(&file));
    open.edit(ops(json!([
        { "op": "addSheet", "name": "Notes" },
        { "op": "setCell", "sheet": "History", "cell": "A1", "value": 42 },
    ])));
    let model = read(&open.save(&file));
    assert_eq!(names(&model), ["Data", "History", "data", long, "Notes"]);
    assert_eq!(number(&model, "History", "A1"), Some(42.0));

    // A sheet without its part is not a deleted one.
    let entry = r#"<sheet name="Other" sheetId="9" r:id="rId9"/></sheets>"#;
    let workbook = part(&file, WORKBOOK).replace("</sheets>", entry);
    let unlinked = with(&file, &[(WORKBOOK, &workbook)]);
    let links = part(&file, LINKS);
    let links = with_relationship(&links, "rId9", "worksheet", "worksheets/sheet9.xml");
    let linked = with(&unlinked, &[(LINKS, &links)]);
    for broken in [unlinked, linked] {
        assert!(Xlsx::read(&broken, &mut Assets::default()).is_err());
    }
}
