use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fmt::Write as _,
    time::{Duration, Instant},
};

use document::Unwritable;
use package::{Package, Parts, RELATIONSHIPS, escape, rewrite, spliced};
use roxmltree::{Document, Node as Xml};

use crate::{
    calculate::{calculated, without_results},
    formats,
    formula::{cell_name, column_name, parse_cell, parse_range, range_name},
    model::{Cell, Frozen, Look, Model, Sheet, Value},
    read::{
        self, ANCHORS, STYLES_PART, WORKBOOK_PART, cell_of, column_styles_of, formula_of,
        frozen_of, hidden_columns_of, is_on, local, locals, merges_of, widths_of,
    },
};

const CONTENT_TYPES: &str = "[Content_Types].xml";
const WORKBOOK_RELATIONS: &str = "xl/_rels/workbook.xml.rels";
const SHEET_KIND: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet";
const SHEET_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml";
const SHEET_MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const AFTER_MERGES: [&str; 22] = [
    "phoneticPr",
    "conditionalFormatting",
    "dataValidations",
    "hyperlinks",
    "printOptions",
    "pageMargins",
    "pageSetup",
    "headerFooter",
    "rowBreaks",
    "colBreaks",
    "customProperties",
    "cellWatches",
    "ignoredErrors",
    "smartTags",
    "drawing",
    "legacyDrawing",
    "legacyDrawingHF",
    "picture",
    "oleObjects",
    "controls",
    "tableParts",
    "extLst",
];

const AFTER_VIEWS: [&str; 3] = ["sheetFormatPr", "cols", "sheetData"];

const AFTER_CALCULATION: [&str; 9] = [
    "oleSize",
    "customWorkbookViews",
    "pivotCaches",
    "smartTagPr",
    "smartTagTypes",
    "webPublishing",
    "fileRecoveryPr",
    "webPublishObjects",
    "extLst",
];

type Edit = (std::ops::Range<usize>, String);

fn failed(error: impl std::fmt::Display) -> Unwritable {
    Unwritable(error.to_string())
}

fn value_xml(value: Option<&Value>, formula: &str) -> (Option<&'static str>, String) {
    match value {
        None => (None, formula.to_owned()),
        Some(Value::Number(number)) => (None, format!("{formula}<v>{number}</v>")),
        Some(Value::Bool(on)) => (Some("b"), format!("{formula}<v>{}</v>", u8::from(*on))),
        Some(Value::Error { error }) => (Some("e"), format!("{formula}<v>{}</v>", escape(error))),
        Some(Value::Text(text)) if formula.is_empty() => (
            Some("inlineStr"),
            format!(r#"<is><t xml:space="preserve">{}</t></is>"#, escape(text)),
        ),
        Some(Value::Text(text)) => (Some("str"), format!("{formula}<v>{}</v>", escape(text))),
    }
}

fn cell_xml(row: u32, column: u32, cell: &Cell) -> String {
    let formula = cell.formula.as_deref().map_or_else(String::new, |formula| {
        format!("<f>{}</f>", escape(formula.trim_start_matches('=')))
    });
    let (kind, inner) = value_xml(cell.value.as_ref(), &formula);
    let mut xml = format!(r#"<c r="{}""#, cell_name(row, column));
    if let Some(style) = cell.style {
        let _ = write!(xml, r#" s="{style}""#);
    }
    if let Some(kind) = kind {
        let _ = write!(xml, r#" t="{kind}""#);
    }
    if inner.is_empty() {
        xml.push_str("/>");
    } else {
        let _ = write!(xml, ">{inner}</c>");
    }
    xml
}

fn kept_formula_cell(xml: &str, element: Xml<'_, '_>, formula: Xml<'_, '_>, cell: &Cell) -> String {
    let (kind, inner) = value_xml(cell.value.as_ref(), &xml[formula.range()]);
    let mut text = String::from("<c");
    for attribute in element
        .attributes()
        .filter(|attribute| attribute.namespace().is_none())
        .filter(|attribute| !matches!(attribute.name(), "s" | "t"))
    {
        let _ = write!(
            text,
            r#" {}="{}""#,
            attribute.name(),
            escape(attribute.value())
        );
    }
    if let Some(style) = cell.style {
        let _ = write!(text, r#" s="{style}""#);
    }
    if let Some(kind) = kind {
        let _ = write!(text, r#" t="{kind}""#);
    }
    let others: String = element
        .children()
        .filter(|child| child.is_element() && !matches!(child.tag_name().name(), "f" | "v" | "is"))
        .map(|child| &xml[child.range()])
        .collect();
    let _ = write!(text, ">{inner}{others}</c>");
    text
}

fn strings_of(package: &mut Package<'_>) -> Vec<String> {
    package
        .text("xl/sharedStrings.xml")
        .and_then(|text| {
            let parsed = Document::parse(&text).ok()?;
            Some(
                locals(parsed.root_element(), "si")
                    .map(|item| {
                        item.descendants()
                            .filter(|node| node.is_element() && node.tag_name().name() == "t")
                            .filter(|node| {
                                node.parent()
                                    .is_none_or(|parent| parent.tag_name().name() != "rPh")
                            })
                            .filter_map(|node| node.text())
                            .collect()
                    })
                    .collect(),
            )
        })
        .unwrap_or_default()
}

#[derive(Default)]
struct Shared {
    groups: HashMap<String, (String, u32, u32)>,
    lost: HashSet<String>,
}

fn cell_edit(
    xml: &str,
    element: Xml<'_, '_>,
    (row, column): (u32, u32),
    model: Option<&Cell>,
    strings: &[String],
    shared: &mut Shared,
) -> Option<String> {
    let file = cell_of(element, strings);
    let formula = local(element, "f");
    let text = formula
        .and_then(|formula| formula_of(formula, row, column, &mut shared.groups))
        .filter(|text| !text.is_empty());
    let group = formula
        .filter(|formula| formula.attribute("t") == Some("shared"))
        .and_then(|formula| formula.attribute("si"));
    let holds_group = group.is_some() && formula.is_some_and(|formula| formula.text().is_some());
    let lost = !holds_group && group.is_some_and(|group| shared.lost.contains(group));
    match (model, formula) {
        (Some(cell), Some(formula))
            if !lost
                && cell
                    .formula
                    .as_deref()
                    .map(|text| text.trim_start_matches('='))
                    == text.as_deref() =>
        {
            (file.value != cell.value || file.style != cell.style)
                .then(|| kept_formula_cell(xml, element, formula, cell))
        }
        (Some(cell), None) if cell.formula.is_none() => {
            (file != *cell).then(|| cell_xml(row, column, cell))
        }
        _ => {
            if holds_group && let Some(group) = group {
                shared.lost.insert(group.to_owned());
            }
            Some(model.map_or_else(String::new, |cell| cell_xml(row, column, cell)))
        }
    }
}

fn patch_sheet(xml: &str, sheet: &Sheet, strings: &[String]) -> Result<Option<String>, String> {
    let parsed = Document::parse(xml).map_err(|error| error.to_string())?;
    let data = local(parsed.root_element(), "sheetData").ok_or("the sheet has no data")?;
    let mut waiting: BTreeMap<u32, BTreeMap<u32, &Cell>> = BTreeMap::new();
    for ((row, column), cell) in &sheet.cells {
        waiting.entry(*row).or_default().insert(*column, cell);
    }
    let mut edits: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    let mut shared = Shared::default();
    for row_element in locals(data, "row") {
        let Some(row) = row_element
            .attribute("r")
            .and_then(|row| row.parse::<u32>().ok())
            .and_then(|row| row.checked_sub(1))
        else {
            continue;
        };
        let mut wanted = waiting.remove(&row).unwrap_or_default();
        let mut last_end = None;
        for element in locals(row_element, "c") {
            let Some((_, column)) = element.attribute("r").and_then(parse_cell) else {
                continue;
            };
            let before: Vec<u32> = wanted.range(..column).map(|(column, _)| *column).collect();
            let mut added = String::new();
            for earlier in before {
                if let Some(cell) = wanted.remove(&earlier) {
                    added.push_str(&cell_xml(row, earlier, cell));
                }
            }
            if !added.is_empty() {
                edits.push((element.range().start..element.range().start, added));
            }
            let model = wanted.remove(&column);
            if let Some(new) = cell_edit(xml, element, (row, column), model, strings, &mut shared) {
                edits.push((element.range(), new));
            }
            last_end = Some(element.range().end);
        }
        if !wanted.is_empty() {
            let added: String = wanted
                .iter()
                .map(|(column, cell)| cell_xml(row, *column, cell))
                .collect();
            edits.push(close_row_edit(xml, row_element, last_end, added));
        }
    }
    if !waiting.is_empty() {
        add_rows(xml, data, sheet, &waiting, &mut edits);
    }
    if edits.is_empty() {
        return Ok(None);
    }
    edits.extend(dimension_edit(xml, parsed.root_element(), sheet));
    Ok(Some(spliced(xml, edits)))
}

fn dimension_edit(
    xml: &str,
    root: Xml<'_, '_>,
    sheet: &Sheet,
) -> Option<(std::ops::Range<usize>, String)> {
    let dimension = local(root, "dimension")?;
    let stated = dimension.attribute("ref")?;
    let [top, left, bottom, right] = parse_range(stated)?;
    let (rows, columns) = sheet.size();
    if rows <= bottom + 1 && columns <= right + 1 {
        return None;
    }
    let grown = format!(
        "{}:{}",
        cell_name(top, left),
        cell_name(rows.max(bottom + 1) - 1, columns.max(right + 1) - 1)
    );
    let text = xml[dimension.range()].replacen(stated, &grown, 1);
    Some((dimension.range(), text))
}

fn appended(xml: &str, element: Xml<'_, '_>, added: String) -> Edit {
    let range = element.range();
    let text = &xml[range.clone()];
    if let Some(open) = text.strip_suffix("/>") {
        (
            range,
            format!("{open}>{added}</{}>", tag_name(xml, element)),
        )
    } else {
        let closing = range.start + text.rfind("</").unwrap_or(text.len());
        (closing..closing, added)
    }
}

fn close_row_edit(xml: &str, row: Xml<'_, '_>, last_end: Option<usize>, added: String) -> Edit {
    match last_end {
        Some(end) => (end..end, added),
        None => appended(xml, row, added),
    }
}

fn add_rows(
    xml: &str,
    data: Xml<'_, '_>,
    sheet: &Sheet,
    waiting: &BTreeMap<u32, BTreeMap<u32, &Cell>>,
    edits: &mut Vec<Edit>,
) {
    let rows: Vec<(u32, Xml<'_, '_>)> = locals(data, "row")
        .filter_map(|row| {
            let number = row.attribute("r")?.parse::<u32>().ok()?.checked_sub(1)?;
            Some((number, row))
        })
        .collect();
    let mut last = String::new();
    for (row, cells) in waiting {
        let mut text = format!("{}>", row_tag(sheet, *row));
        for (column, cell) in cells {
            text.push_str(&cell_xml(*row, *column, cell));
        }
        text.push_str("</row>");
        match rows.iter().find(|(number, _)| number > row) {
            Some((_, next)) => edits.push((next.range().start..next.range().start, text)),
            None => last.push_str(&text),
        }
    }
    if last.is_empty() {
        return;
    }
    edits.push(match rows.last() {
        Some((_, element)) => (element.range().end..element.range().end, last),
        None => appended(xml, data, last),
    });
}

fn anchor_edits(xml: &str, root: Xml<'_, '_>, sheet: &Sheet) -> Vec<Edit> {
    let elements = root
        .descendants()
        .filter(Xml::is_element)
        .filter(|element| {
            ANCHORS.iter().any(|(tag, attribute)| {
                *tag == element.tag_name().name() && element.has_attribute(*attribute)
            })
        });
    elements
        .zip(&sheet.anchors)
        .filter_map(|(element, anchor)| {
            let old = element.attribute(anchor.attribute)?;
            if old == anchor.ranges {
                return None;
            }
            if anchor.ranges.is_empty() {
                return Some((element.range(), String::new()));
            }
            let text = &xml[element.range()];
            let new = text.replacen(
                &format!(r#"{}="{old}""#, anchor.attribute),
                &format!(r#"{}="{}""#, anchor.attribute, anchor.ranges),
                1,
            );
            Some((element.range(), new))
        })
        .collect()
}

fn whole_sheet(xml: &str, sheet: &Sheet) -> Result<String, String> {
    let parsed = Document::parse(xml).map_err(|error| error.to_string())?;
    let root = parsed.root_element();
    let data = local(root, "sheetData").ok_or("the sheet has no data")?;
    let mut edits = anchor_edits(xml, root, sheet);
    edits.push((
        data.range(),
        format!("<sheetData>{}</sheetData>", rows_xml(sheet)),
    ));
    if let Some(dimension) = local(root, "dimension") {
        let (rows, columns) = sheet.size();
        let name = format!(
            r#"<dimension ref="A1:{}{}"/>"#,
            column_name(columns.saturating_sub(1)),
            rows.max(1)
        );
        edits.push((dimension.range(), name));
    }
    Ok(spliced(xml, edits))
}

fn row_tag(sheet: &Sheet, row: u32) -> String {
    let mut tag = format!(r#"<row r="{}""#, row + 1);
    if let Some(look) = sheet.row_looks.get(&row) {
        let _ = write!(tag, " {look}");
    }
    if sheet.hidden_rows.contains(&row) {
        tag.push_str(r#" hidden="1""#);
    }
    if let Some(height) = sheet.heights.get(&row) {
        let _ = write!(tag, r#" ht="{height}" customHeight="1""#);
    }
    tag
}

fn rows_xml(sheet: &Sheet) -> String {
    let mut rows: BTreeMap<u32, String> = sheet
        .heights
        .keys()
        .chain(sheet.row_looks.keys())
        .chain(&sheet.hidden_rows)
        .map(|row| (*row, String::new()))
        .collect();
    for ((row, column), cell) in &sheet.cells {
        rows.entry(*row)
            .or_default()
            .push_str(&cell_xml(*row, *column, cell));
    }
    let mut text = String::new();
    for (row, cells) in rows {
        let tag = row_tag(sheet, row);
        if cells.is_empty() {
            let _ = write!(text, "{tag}/>");
        } else {
            let _ = write!(text, "{tag}>{cells}</row>");
        }
    }
    text
}

fn columns_edit(root: Xml<'_, '_>, data_start: usize, sheet: &Sheet) -> Option<Edit> {
    if widths_of(root) == sheet.widths
        && hidden_columns_of(root) == sheet.hidden_columns
        && column_styles_of(root) == sheet.column_styles
    {
        return None;
    }
    let lines: BTreeSet<u32> = sheet
        .widths
        .keys()
        .chain(sheet.column_looks.keys())
        .chain(sheet.column_styles.keys())
        .chain(&sheet.hidden_columns)
        .copied()
        .collect();
    let mut text = String::new();
    for line in lines {
        let number = line + 1;
        let _ = write!(text, r#"<col min="{number}" max="{number}""#);
        if let Some(width) = sheet.widths.get(&line) {
            let _ = write!(text, r#" width="{width}" customWidth="1""#);
        }
        if let Some(look) = sheet.column_looks.get(&line) {
            let _ = write!(text, " {look}");
        }
        if let Some(style) = sheet.column_styles.get(&line) {
            let _ = write!(text, r#" style="{style}""#);
        }
        if sheet.hidden_columns.contains(&line) {
            text.push_str(r#" hidden="1""#);
        }
        text.push_str("/>");
    }
    let columns = local(root, "cols");
    if text.is_empty() {
        return columns.map(|columns| (columns.range(), String::new()));
    }
    let text = format!("<cols>{text}</cols>");
    Some(columns.map_or_else(
        || (data_start..data_start, text.clone()),
        |columns| (columns.range(), text.clone()),
    ))
}

fn pane_xml(frozen: Frozen, prefix: &str) -> String {
    if !frozen.is_frozen() {
        return String::new();
    }
    let mut text = format!("<{prefix}pane");
    if frozen.columns > 0 {
        let _ = write!(text, r#" xSplit="{}""#, frozen.columns);
    }
    if frozen.rows > 0 {
        let _ = write!(text, r#" ySplit="{}""#, frozen.rows);
    }
    let active = match (frozen.rows > 0, frozen.columns > 0) {
        (true, true) => "bottomRight",
        (true, false) => "bottomLeft",
        _ => "topRight",
    };
    let _ = write!(
        text,
        r#" topLeftCell="{}" activePane="{active}" state="frozen"/>"#,
        cell_name(frozen.top + frozen.rows, frozen.left + frozen.columns)
    );
    text
}

fn sheet_view_xml(xml: &str, view: Xml<'_, '_>, frozen: Frozen) -> String {
    let name = tag_name(xml, view);
    let prefix = name
        .rsplit_once(':')
        .map_or_else(String::new, |(prefix, _)| format!("{prefix}:"));
    let mut text = format!("<{name}");
    for attribute in view.attributes() {
        let place = attribute.namespace().is_none() && attribute.name() == "topLeftCell";
        if place && frozen.is_frozen() {
            continue;
        }
        let own = attribute
            .namespace()
            .and_then(|space| view.lookup_prefix(space))
            .map_or_else(String::new, |prefix| format!("{prefix}:"));
        let _ = write!(
            text,
            r#" {own}{}="{}""#,
            attribute.name(),
            escape(attribute.value())
        );
    }
    if frozen.is_frozen() && (frozen.top, frozen.left) != (0, 0) {
        let _ = write!(
            text,
            r#" topLeftCell="{}""#,
            cell_name(frozen.top, frozen.left)
        );
    }
    text.push('>');
    text.push_str(&pane_xml(frozen, &prefix));
    for child in view.children().filter(|child| {
        child.is_element() && !matches!(child.tag_name().name(), "pane" | "selection")
    }) {
        text.push_str(&xml[child.range()]);
    }
    let _ = write!(text, "</{name}>");
    text
}

fn panes_edit(xml: &str, root: Xml<'_, '_>, sheet: &Sheet) -> Option<Edit> {
    if frozen_of(root) == sheet.frozen {
        return None;
    }
    let views = local(root, "sheetViews");
    if let Some(view) = views.and_then(|views| local(views, "sheetView")) {
        return Some((view.range(), sheet_view_xml(xml, view, sheet.frozen)));
    }
    let text = format!(
        r#"<sheetViews><sheetView workbookViewId="0">{}</sheetView></sheetViews>"#,
        pane_xml(sheet.frozen, "")
    );
    if let Some(views) = views {
        return Some((views.range(), text));
    }
    let at = root
        .children()
        .filter(Xml::is_element)
        .find(|element| AFTER_VIEWS.contains(&element.tag_name().name()))?
        .range()
        .start;
    Some((at..at, text))
}

fn merges_edit(root: Xml<'_, '_>, xml: &str, sheet: &Sheet) -> Option<Edit> {
    if merges_of(root) == sheet.merges {
        return None;
    }
    let mut cells = String::new();
    for merge in &sheet.merges {
        let _ = write!(cells, r#"<mergeCell ref="{}"/>"#, range_name(*merge));
    }
    let text = if cells.is_empty() {
        String::new()
    } else {
        format!(
            r#"<mergeCells count="{}">{cells}</mergeCells>"#,
            sheet.merges.len()
        )
    };
    if let Some(merges) = local(root, "mergeCells") {
        return Some((merges.range(), text));
    }
    let at = root
        .children()
        .filter(Xml::is_element)
        .find(|element| AFTER_MERGES.contains(&element.tag_name().name()))
        .map_or_else(
            || root.range().start + xml[root.range()].rfind("</").unwrap_or(0),
            |element| element.range().start,
        );
    Some((at..at, text))
}

fn row_edit(xml: &str, row: Xml<'_, '_>, sheet: &Sheet, line: u32) -> Option<Edit> {
    let wanted = sheet.heights.get(&line).copied();
    let stated = row.attribute("ht").and_then(|height| height.parse().ok());
    let hidden = sheet.hidden_rows.contains(&line);
    if wanted == stated && hidden == is_on(row.attribute("hidden")) {
        return None;
    }
    let start = row.range().start;
    let end = start + xml[start..].find('>')?;
    let closed = xml[..end].ends_with('/');
    let mut tag = format!("<{} ", tag_name(xml, row));
    let kept: Vec<String> = row
        .attributes()
        .filter(|attribute| !matches!(attribute.name(), "ht" | "customHeight" | "hidden"))
        .map(|attribute| {
            let prefix = attribute
                .namespace()
                .and_then(|space| row.lookup_prefix(space))
                .map_or_else(String::new, |prefix| format!("{prefix}:"));
            format!(
                r#"{prefix}{}="{}""#,
                attribute.name(),
                escape(attribute.value())
            )
        })
        .collect();
    tag.push_str(&kept.join(" "));
    if hidden {
        tag.push_str(r#" hidden="1""#);
    }
    if let Some(height) = wanted {
        let _ = write!(tag, r#" ht="{height}" customHeight="1""#);
    }
    Some((start..end - usize::from(closed), tag))
}

fn tag_name<'x>(xml: &'x str, element: Xml<'_, '_>) -> &'x str {
    xml[element.range().start + 1..]
        .split([' ', '/', '>'])
        .next()
        .unwrap_or_default()
}

fn layout_edits(xml: &str, sheet: &Sheet) -> Result<Vec<Edit>, String> {
    let parsed = Document::parse(xml).map_err(|error| error.to_string())?;
    let root = parsed.root_element();
    let data = local(root, "sheetData").ok_or("the sheet has no data")?;
    let mut edits: Vec<Edit> = Vec::new();
    edits.extend(panes_edit(xml, root, sheet));
    edits.extend(columns_edit(root, data.range().start, sheet));
    edits.extend(merges_edit(root, xml, sheet));
    let mut known = BTreeSet::new();
    for row in locals(data, "row") {
        let Some(line) = row
            .attribute("r")
            .and_then(|row| row.parse::<u32>().ok())
            .and_then(|row| row.checked_sub(1))
        else {
            continue;
        };
        known.insert(line);
        edits.extend(row_edit(xml, row, sheet, line));
    }
    let missing: BTreeMap<u32, BTreeMap<u32, &Cell>> = sheet
        .heights
        .keys()
        .chain(&sheet.hidden_rows)
        .filter(|line| !known.contains(line))
        .map(|line| (*line, BTreeMap::new()))
        .collect();
    if !missing.is_empty() {
        add_rows(xml, data, sheet, &missing, &mut edits);
    }
    Ok(edits)
}

fn write_sheet(xml: &str, sheet: &Sheet, strings: &[String]) -> Result<Option<String>, String> {
    let cells = if sheet.moved {
        Some(whole_sheet(xml, sheet)?)
    } else {
        patch_sheet(xml, sheet, strings)?
    };
    let current = cells.as_deref().unwrap_or(xml);
    let edits = layout_edits(current, sheet)?;
    if edits.is_empty() {
        return Ok(cells);
    }
    Ok(Some(spliced(current, edits)))
}

fn new_sheet_xml(sheet: &Sheet) -> Result<String, String> {
    let blank = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet xmlns="{SHEET_MAIN}"><sheetData/></worksheet>"#
    );
    Ok(write_sheet(&blank, sheet, &[])?.unwrap_or(blank))
}

fn without(xml: &str, gone: impl Fn(Xml<'_, '_>) -> bool) -> Result<String, String> {
    let parsed = Document::parse(xml).map_err(|error| error.to_string())?;
    let edits = parsed
        .root_element()
        .children()
        .filter(|node| node.is_element() && gone(*node))
        .map(|node| (node.range(), String::new()))
        .collect();
    Ok(spliced(xml, edits))
}

fn with_added(xml: &str, added: &str) -> Result<String, String> {
    let closing = xml.rfind("</").ok_or("the package is broken")?;
    Ok(format!("{}{added}{}", &xml[..closing], &xml[closing..]))
}

fn removed_sheets(
    model: &Model,
    list: Xml<'_, '_>,
    package: &mut Package<'_>,
    parts: &mut Parts,
) -> Result<(String, String, bool), String> {
    let removed: Vec<&str> = locals(list, "sheet")
        .filter(|entry| {
            entry
                .attribute("sheetId")
                .and_then(|id| id.parse::<u32>().ok())
                .is_some_and(|number| model.sheets.iter().all(|sheet| sheet.number != number))
        })
        .filter_map(|entry| entry.attribute((RELATIONSHIPS, "id")))
        .collect();
    let relations = package.relations(WORKBOOK_PART);
    let gone_parts: Vec<String> = removed
        .iter()
        .filter_map(|id| relations.get(*id))
        .map(|relation| relation.target.clone())
        .collect();
    for part in &gone_parts {
        let (folder, file) = part.rsplit_once('/').unwrap_or(("", part));
        let own_relations = format!("{folder}/_rels/{file}.rels");
        if package.has(&own_relations) {
            parts.insert(own_relations, None);
        }
        parts.insert(part.clone(), None);
    }
    let relations_xml = without(
        &package
            .text(WORKBOOK_RELATIONS)
            .ok_or("the workbook relationships are missing")?,
        |node| node.attribute("Id").is_some_and(|id| removed.contains(&id)),
    )?;
    let types_xml = without(
        &package
            .text(CONTENT_TYPES)
            .ok_or("the content types are missing")?,
        |node| {
            node.attribute("PartName")
                .and_then(|name| name.strip_prefix('/'))
                .is_some_and(|name| gone_parts.iter().any(|part| part == name))
        },
    )?;
    Ok((relations_xml, types_xml, !removed.is_empty()))
}

fn workbook_edits(
    model: &Model,
    package: &mut Package<'_>,
    parts: &mut Parts,
) -> Result<(), String> {
    let xml = package
        .text(WORKBOOK_PART)
        .ok_or("the workbook is missing")?;
    let parsed = Document::parse(&xml).map_err(|error| error.to_string())?;
    let list = local(parsed.root_element(), "sheets").ok_or("the workbook has no sheets")?;
    let known: Vec<_> = locals(list, "sheet")
        .filter_map(|sheet| {
            let number = sheet.attribute("sheetId")?.parse::<u32>().ok()?;
            Some((number, sheet.attribute_node("name")?, sheet.range()))
        })
        .collect();
    let mut edits = name_edits(
        model,
        parsed.root_element(),
        known.iter().map(|entry| entry.0),
    );
    let same = known.len() == model.sheets.len()
        && known
            .iter()
            .zip(&model.sheets)
            .all(|((number, name, _), sheet)| {
                *number == sheet.number && name.value() == sheet.name
            });
    if same {
        if !edits.is_empty() {
            parts.insert(
                WORKBOOK_PART.to_owned(),
                Some(spliced(&xml, edits).into_bytes()),
            );
        }
        return Ok(());
    }
    let (relations_xml, types_xml, removed) = removed_sheets(model, list, package, parts)?;
    let mut relations_added = String::new();
    let mut types_added = String::new();
    let mut entries = String::new();
    for sheet in &model.sheets {
        if let Some((_, name, range)) = known.iter().find(|(number, ..)| *number == sheet.number) {
            if name.value() == sheet.name {
                entries.push_str(&xml[range.clone()]);
            } else {
                // The original may use single quotes, whitespace or entity references.
                let value = name.range_value();
                entries.push_str(&xml[range.start..value.start]);
                entries.push_str(&escape(&sheet.name).replace('\'', "&apos;"));
                entries.push_str(&xml[value.end..range.end]);
            }
            continue;
        }
        let number = sheet.number;
        let part = sheet.part_name();
        let relation = format!("rIdSheet{number}");
        parts.insert(part.clone(), Some(new_sheet_xml(sheet)?.into_bytes()));
        let _ = write!(
            relations_added,
            r#"<Relationship Id="{relation}" Type="{SHEET_KIND}" Target="worksheets/sheetN{number}.xml"/>"#
        );
        let _ = write!(
            types_added,
            r#"<Override PartName="/{part}" ContentType="{SHEET_TYPE}"/>"#
        );
        let _ = write!(
            entries,
            r#"<sheet xmlns:r="{RELATIONSHIPS}" name="{}" sheetId="{number}" r:id="{relation}"/>"#,
            escape(&sheet.name)
        );
    }
    let start = known
        .first()
        .map_or_else(|| list.range().end, |(_, _, range)| range.start);
    let end = known
        .last()
        .map_or_else(|| list.range().end, |(_, _, range)| range.end);
    edits.push((start..end, entries));
    parts.insert(
        WORKBOOK_PART.to_owned(),
        Some(spliced(&xml, edits).into_bytes()),
    );
    if !relations_added.is_empty() || removed {
        let relations = with_added(&relations_xml, &relations_added)?;
        parts.insert(WORKBOOK_RELATIONS.to_owned(), Some(relations.into_bytes()));
        let types = with_added(&types_xml, &types_added)?;
        parts.insert(CONTENT_TYPES.to_owned(), Some(types.into_bytes()));
    }
    Ok(())
}

fn workbook_so_far(package: &mut Package<'_>, parts: &Parts) -> Result<String, String> {
    if let Some(bytes) = parts.get(WORKBOOK_PART).and_then(Option::as_ref) {
        return Ok(String::from_utf8_lossy(bytes).into_owned());
    }
    package
        .text(WORKBOOK_PART)
        .ok_or_else(|| "the workbook is missing".to_owned())
}

fn name_edits(model: &Model, root: Xml<'_, '_>, original: impl Iterator<Item = u32>) -> Vec<Edit> {
    let Some(names) = local(root, "definedNames") else {
        return Vec::new();
    };
    let original: Vec<_> = original.collect();
    let positions: HashMap<_, _> = model
        .sheets
        .iter()
        .enumerate()
        .map(|(index, sheet)| (sheet.number, index))
        .collect();
    let definitions: HashMap<_, _> = model
        .names
        .iter()
        .map(|name| ((name.sheet_number, name.name.as_str()), &name.text))
        .collect();
    let mut edits = Vec::new();
    for name in locals(names, "definedName") {
        let scope = if let Some(attr) = name.attribute_node("localSheetId") {
            let Some(&number) = attr
                .value()
                .parse::<usize>()
                .ok()
                .and_then(|i| original.get(i))
            else {
                continue;
            };
            let Some(index) = positions.get(&number) else {
                edits.push((name.range(), String::new()));
                continue;
            };
            if attr.value() != index.to_string() {
                edits.push((attr.range_value(), index.to_string()));
            }
            Some(number)
        } else {
            None
        };
        let key = (scope, name.attribute("name").unwrap_or_default());
        if let Some(&text) = definitions.get(&key)
            && name.text().unwrap_or_default() != text
            && let Some(node) = name.first_child().filter(Xml::is_text)
        {
            edits.push((node.range(), escape(text)));
        }
    }
    edits
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Recalculation {
    Asked,
    NotAsked,
    AsTheFileHasIt,
}

fn recalculation_edit(
    package: &mut Package<'_>,
    parts: &mut Parts,
    recalculation: Recalculation,
) -> Result<(), String> {
    let asked = match recalculation {
        Recalculation::Asked => true,
        Recalculation::NotAsked => false,
        Recalculation::AsTheFileHasIt => return Ok(()),
    };
    let xml = workbook_so_far(package, parts)?;
    let parsed = Document::parse(&xml).map_err(|error| error.to_string())?;
    let root = parsed.root_element();
    let properties = local(root, "calcPr");
    let request = properties.and_then(|properties| {
        properties.attributes().find(|attribute| {
            attribute.namespace().is_none() && attribute.name() == "fullCalcOnLoad"
        })
    });
    if request.is_some_and(|request| matches!(request.value(), "1" | "true")) == asked {
        return Ok(());
    }
    let edit = match (properties, request) {
        (Some(_), Some(request)) if asked => (request.range_value(), "1".to_owned()),
        (Some(properties), Some(_)) if properties.attributes().len() == 1 => {
            (properties.range(), String::new())
        }
        (Some(_), Some(request)) => {
            let start = xml[..request.range().start].trim_end().len();
            (start..request.range().end, String::new())
        }
        (Some(properties), None) => {
            let at = properties.range().start + 1 + tag_name(&xml, properties).len();
            (at..at, r#" fullCalcOnLoad="1""#.to_owned())
        }
        (None, _) => {
            let at = root
                .children()
                .filter(Xml::is_element)
                .find(|element| AFTER_CALCULATION.contains(&element.tag_name().name()))
                .map_or_else(
                    || root.range().start + xml[root.range()].rfind("</").unwrap_or(0),
                    |element| element.range().start,
                );
            (at..at, r#"<calcPr fullCalcOnLoad="1"/>"#.to_owned())
        }
    };
    parts.insert(
        WORKBOOK_PART.to_owned(),
        Some(spliced(&xml, vec![edit]).into_bytes()),
    );
    Ok(())
}

fn font_xml(look: &Look) -> String {
    let mut xml = String::from("<font>");
    if look.bold {
        xml.push_str("<b/>");
    }
    if look.italic {
        xml.push_str("<i/>");
    }
    if look.strike {
        xml.push_str("<strike/>");
    }
    if look.underline {
        xml.push_str("<u/>");
    }
    let _ = write!(xml, r#"<sz val="{}"/>"#, look.size.unwrap_or(11.0));
    if let Some(color) = &look.color {
        let _ = write!(xml, r#"<color rgb="FF{}"/>"#, escape(color));
    }
    let _ = write!(
        xml,
        r#"<name val="{}"/></font>"#,
        escape(look.font.as_deref().unwrap_or("Calibri"))
    );
    xml
}

struct NumberFormats {
    codes: Vec<(u32, String)>,
    next: u32,
    added: String,
}

impl NumberFormats {
    fn of(root: Xml<'_, '_>) -> Self {
        let codes: Vec<(u32, String)> = local(root, "numFmts").map_or_else(Vec::new, |list| {
            locals(list, "numFmt")
                .filter_map(|format| {
                    let id = format.attribute("numFmtId")?.parse().ok()?;
                    Some((id, format.attribute("formatCode")?.to_owned()))
                })
                .collect()
        });
        let next = codes
            .iter()
            .map(|(id, _)| id + 1)
            .max()
            .unwrap_or(formats::FIRST_OWN)
            .max(formats::FIRST_OWN);
        Self {
            codes,
            next,
            added: String::new(),
        }
    }

    fn id(&mut self, code: &str) -> u32 {
        if let Some(id) = formats::built_in_id(code) {
            return id;
        }
        if let Some((id, _)) = self.codes.iter().find(|(_, known)| known == code) {
            return *id;
        }
        let id = self.next;
        self.next += 1;
        let _ = write!(
            self.added,
            r#"<numFmt numFmtId="{id}" formatCode="{}"/>"#,
            escape(code)
        );
        self.codes.push((id, code.to_owned()));
        id
    }
}

fn cell_format_xml(look: &Look, font: usize, fill: usize, format: u32) -> String {
    let mut xml = format!(
        r#"<xf numFmtId="{format}" fontId="{font}" fillId="{fill}" borderId="0" xfId="0" applyFont="1""#
    );
    if look.align.is_none() && look.vertical.is_none() && !look.wrap {
        xml.push_str("/>");
        return xml;
    }
    xml.push_str(r#" applyAlignment="1"><alignment"#);
    if let Some(align) = &look.align {
        let _ = write!(xml, r#" horizontal="{}""#, escape(align));
    }
    if let Some(vertical) = &look.vertical {
        let _ = write!(xml, r#" vertical="{}""#, escape(vertical));
    }
    if look.wrap {
        xml.push_str(r#" wrapText="1""#);
    }
    xml.push_str("/></xf>");
    xml
}

fn add_looks(model: &Model, package: &mut Package<'_>, parts: &mut Parts) -> Result<(), String> {
    let Some(xml) = package.text(STYLES_PART) else {
        return model
            .looks
            .is_empty()
            .ok_or_else(|| "the file has no styles".to_owned());
    };
    let parsed = Document::parse(&xml).map_err(|error| error.to_string())?;
    let root = parsed.root_element();
    let count =
        |name: &str, item: &str| local(root, name).map_or(0, |list| locals(list, item).count());
    let new_looks = &model.looks[count("cellXfs", "xf").min(model.looks.len())..];
    if new_looks.is_empty() {
        return Ok(());
    }
    let mut fonts = count("fonts", "font");
    let mut fills = count("fills", "fill");
    let mut formats = NumberFormats::of(root);
    let mut fonts_added = String::new();
    let mut fills_added = String::new();
    let mut cells_added = String::new();
    for look in new_looks {
        fonts_added.push_str(&font_xml(look));
        fonts += 1;
        let fill = look.fill.as_ref().map_or(0, |fill| {
            let _ = write!(
                fills_added,
                r#"<fill><patternFill patternType="solid"><fgColor rgb="FF{}"/></patternFill></fill>"#,
                escape(fill)
            );
            fills += 1;
            fills - 1
        });
        let format = look
            .number_format
            .as_ref()
            .map_or(0, |code| formats.id(code));
        cells_added.push_str(&cell_format_xml(look, fonts - 1, fill, format));
    }
    let formats = formats.added;
    let mut edits: Vec<(usize, String)> = Vec::new();
    for (name, added) in [
        ("fonts", &fonts_added),
        ("fills", &fills_added),
        ("cellXfs", &cells_added),
    ] {
        if added.is_empty() {
            continue;
        }
        let list = local(root, name).ok_or_else(|| format!("the styles have no {name}"))?;
        let text = &xml[list.range()];
        let closing = list.range().start + text.rfind("</").ok_or("the styles are broken")?;
        edits.push((closing, added.clone()));
    }
    if !formats.is_empty() {
        if let Some(list) = local(root, "numFmts") {
            let text = &xml[list.range()];
            let closing = list.range().start + text.rfind("</").ok_or("the styles are broken")?;
            edits.push((closing, formats));
        } else {
            let at = local(root, "fonts").map_or(0, |fonts| fonts.range().start);
            edits.push((at, format!("<numFmts>{formats}</numFmts>")));
        }
    }
    edits.sort_by_key(|(at, _)| *at);
    let mut new_xml = xml.clone();
    for (at, text) in edits.into_iter().rev() {
        new_xml.insert_str(at, &text);
    }
    new_xml = strip_counts(&new_xml)?;
    parts.insert(STYLES_PART.to_owned(), Some(new_xml.into_bytes()));
    Ok(())
}

fn strip_counts(xml: &str) -> Result<String, String> {
    let parsed = Document::parse(xml).map_err(|error| error.to_string())?;
    let mut edits = Vec::new();
    for name in ["numFmts", "fonts", "fills", "cellXfs"] {
        let Some(list) = local(parsed.root_element(), name) else {
            continue;
        };
        let start = list.range().start;
        let tag_end = xml[start..].find('>').map_or(start, |end| start + end);
        let tag = &xml[start..tag_end];
        if let Some(found) = tag.find(" count=\"")
            && let Some(close) = tag[found + 8..].find('"')
        {
            edits.push(start + found..start + found + 8 + close + 1);
        }
    }
    let mut new_xml = xml.to_owned();
    for range in edits.into_iter().rev() {
        new_xml.replace_range(range, "");
    }
    Ok(new_xml)
}

fn write_parts(
    model: &Model,
    file: &[u8],
    recalculation: Recalculation,
) -> Result<Option<Vec<u8>>, String> {
    let mut package = Package::open(file).map_err(|error| error.to_string())?;
    let strings = strings_of(&mut package);
    let mut parts = Parts::new();
    for sheet in model.sheets.iter().filter(|sheet| !sheet.chart) {
        let part = sheet.part_name();
        let Some(xml) = package.text(&part) else {
            continue;
        };
        if let Some(patched) = write_sheet(&xml, sheet, &strings)? {
            parts.insert(part, Some(patched.into_bytes()));
        }
    }
    workbook_edits(model, &mut package, &mut parts)?;
    recalculation_edit(&mut package, &mut parts, recalculation)?;
    add_looks(model, &mut package, &mut parts)?;
    if parts.is_empty() {
        return Ok(None);
    }
    rewrite(file, &parts)
        .map(Some)
        .map_err(|error| error.to_string())
}

/// `LibreOffice` ignores `fullCalcOnLoad`, so a timed-out evaluation also strips cached results.
pub(crate) fn write(model: &Model, file: &[u8], time: Duration) -> Result<Vec<u8>, Unwritable> {
    let started = Instant::now();
    let (current, recalculation) = match calculated(model, time) {
        Some(calculation) => {
            let mut current = calculation.model;
            if let Cow::Owned(ref mut evaluated) = current
                && let Ok(saved) = read::read(file)
            {
                let left = time.saturating_sub(started.elapsed());
                keep_saved_results(evaluated, &saved, left);
            }
            let recalculation = if calculation.every_formula {
                Recalculation::NotAsked
            } else {
                Recalculation::AsTheFileHasIt
            };
            (current, recalculation)
        }
        None => (Cow::Owned(without_results(model)), Recalculation::Asked),
    };
    Ok(write_parts(&current, file, recalculation)
        .map_err(failed)?
        .unwrap_or_else(|| file.to_vec()))
}

fn keep_saved_results(current: &mut Model, saved: &Model, time: Duration) {
    let Some(worked_out) = calculated(saved, time).map(|calculation| calculation.model) else {
        return;
    };
    for sheet in current.sheets.iter_mut().filter(|sheet| !sheet.moved) {
        let Some(index) = saved
            .sheets
            .iter()
            .position(|known| known.part_name() == sheet.part_name())
        else {
            continue;
        };
        let (stored, results) = (&saved.sheets[index], &worked_out.sheets[index]);
        for (place, cell) in &mut sheet.cells {
            if let (Some(stored), Some(result)) =
                (stored.cells.get(place), results.cells.get(place))
                && cell.formula.is_some()
                && cell.formula == stored.formula
                && stored.value.is_some()
                && cell.value == result.value
            {
                cell.value.clone_from(&stored.value);
            }
        }
    }
}
