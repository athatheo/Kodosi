use std::collections::{BTreeMap, BTreeSet, HashSet};

use document::{Ordered, Refused};

use crate::{
    formula::{
        MOST_COLUMNS, MOST_ROWS, SheetEdits, Shift, edit_sheets, parse_range, shift_formula,
        shift_ranges,
    },
    model::{Cell, CellChange, Change, Frozen, Look, Model, Sheet, SheetSource, Value},
    ops,
};

fn no_sheet(id: &str) -> Refused {
    Refused::Invalid(format!("There is no sheet {id}."))
}

fn not_there() -> Refused {
    Refused::Invalid("Those rows or columns are not there.".to_owned())
}

fn within(lines: impl IntoIterator<Item = u32>, rows: bool) -> Result<(), Refused> {
    let most = if rows { MOST_ROWS } else { MOST_COLUMNS };
    if lines.into_iter().any(|line| line >= most) {
        return Err(not_there());
    }
    Ok(())
}

fn sheet_with_cells<'m>(sheets: &'m mut [Sheet], id: &str) -> Result<&'m mut Sheet, Refused> {
    let sheet = sheets
        .iter_mut()
        .find(|sheet| sheet.id == id)
        .ok_or_else(|| no_sheet(id))?;
    if sheet.chart {
        return Err(Refused::Invalid(format!(
            "The sheet {} is a chart and has no cells.",
            sheet.name
        )));
    }
    Ok(sheet)
}

fn moves_lines(change: &Change, sheet: &str) -> bool {
    match change {
        Change::Rows { sheet: moved, .. } | Change::Columns { sheet: moved, .. } => moved == sheet,
        Change::Group { changes } => changes.iter().any(|change| moves_lines(change, sheet)),
        _ => false,
    }
}

fn moved_lines(since: &[Ordered<Change>], sheet: &str) -> bool {
    since
        .iter()
        .any(|ordered| moves_lines(&ordered.change, sheet))
}

fn is_behind(change: &Change, since: &[Ordered<Change>]) -> bool {
    match change {
        Change::Cells { sheet, .. }
        | Change::Clear { sheet, .. }
        | Change::Format { sheet, .. }
        | Change::ColumnStyle { sheet, .. }
        | Change::Rows { sheet, .. }
        | Change::Columns { sheet, .. }
        | Change::Merges { sheet, .. }
        | Change::Size { sheet, .. }
        | Change::Hidden { sheet, .. }
        | Change::Freeze { sheet, .. } => moved_lines(since, sheet),
        Change::Group { changes } => changes.iter().any(|change| is_behind(change, since)),
        _ => false,
    }
}

fn refers_to_style(change: &Change) -> bool {
    match change {
        Change::Cells { cells, .. } => cells
            .iter()
            .any(|cell| cell.style.flatten().is_some() && cell.look.is_none()),
        Change::Group { changes } => changes.iter().any(refers_to_style),
        _ => false,
    }
}

pub(crate) fn submission(model: &Model, change: &Change) -> Result<(), String> {
    let mut edited = BTreeMap::new();
    tab_edits(change, &mut edited)?;
    if edited.is_empty() {
        return Ok(());
    }
    let mut taken: HashSet<_> = model
        .sheets
        .iter()
        .filter(|s| !edited.contains_key(s.id.as_str()))
        .map(|s| s.name.to_uppercase())
        .collect();
    for name in edited.into_values().flatten() {
        if !taken.insert(name.to_uppercase()) {
            return Err(format!("The sheet {name} is there already."));
        }
    }
    Ok(())
}

fn tab_edits<'a>(
    change: &'a Change,
    names: &mut BTreeMap<&'a str, Option<&'a str>>,
) -> Result<(), String> {
    match change {
        Change::DateSystem { .. } | Change::Styles { .. } => {
            return Err("Only the workbook can replace its date system or style table.".into());
        }
        Change::AddSheet {
            source: Some(_), ..
        } => {
            return Err("Only the workbook can supply a worksheet part.".into());
        }
        Change::AddSheet { id, name, .. } | Change::RenameSheet { sheet: id, name } => {
            valid_name(name)?;
            names.insert(id, Some(name));
        }
        Change::RemoveSheet { sheet } => {
            names.insert(sheet, None);
        }
        Change::Group { changes } => {
            for change in changes {
                tab_edits(change, names)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn valid_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty()
        || name.encode_utf16().count() > 31
        || name.starts_with('\'')
        || name.ends_with('\'')
        || name.contains([':', '/', '\\', '?', '*', '[', ']'])
        || name.chars().any(char::is_control)
        || name.eq_ignore_ascii_case("History")
    {
        return Err("Choose a valid Excel sheet name of up to 31 characters.".into());
    }
    Ok(())
}

fn sheet_edits(model: &Model, change: &Change, names: &mut SheetEdits) {
    match change {
        Change::RenameSheet { sheet, name } => {
            if let Some(old) = model.sheet(sheet) {
                names.insert(old.name.to_uppercase(), Some(name.clone()));
            }
        }
        Change::RemoveSheet { sheet } => {
            if let Some(old) = model.sheet(sheet) {
                names.insert(old.name.to_uppercase(), None);
            }
        }
        Change::Group { changes } => {
            for change in changes {
                sheet_edits(model, change, names);
            }
        }
        _ => {}
    }
}

fn update_references(model: &mut Model, names: &SheetEdits) {
    if names.is_empty() {
        return;
    }
    for defined in &mut model.names {
        edit_sheets(&mut defined.text, names);
    }
    for sheet in &mut model.sheets {
        for cell in sheet.cells.values_mut() {
            if let Some(formula) = &mut cell.formula {
                edit_sheets(formula, names);
            }
        }
    }
}

pub(crate) fn apply(
    model: &mut Model,
    change: Change,
    since: &[Ordered<Change>],
) -> Result<Change, Refused> {
    let mut change = if let Change::Ops { ops } = change {
        let changes = ops::to_changes(model, &ops, since)?;
        ops::check_conflicts(&changes, model, since)?;
        let expanded = Change::Group { changes };
        submission(model, &expanded).map_err(Refused::Invalid)?;
        expanded
    } else {
        change
    };
    if is_behind(&change, since) {
        return Err(Refused::Behind(
            "Rows or columns moved. Read the sheet again and retry with the current cell addresses.".to_owned(),
        ));
    }

    if since
        .iter()
        .any(|entry| matches!(entry.change, Change::Styles { .. }))
        && refers_to_style(&change)
    {
        return Err(Refused::Behind(
            "The workbook styles changed. Read the sheet again.".to_owned(),
        ));
    }
    let mut remaining = MOST_ROWS;
    check_ranges(&change, &mut remaining, model.looks.len())?;

    let mut names = SheetEdits::new();
    sheet_edits(model, &change, &mut names);
    if let Change::Group { changes } = &change
        && !validate_cell_batch(model, changes)?
    {
        let mut copy = model.clone();
        apply_one(&mut copy, &mut change)?;
        *model = copy;
    } else {
        apply_one(model, &mut change)?;
    }
    update_references(model, &names);
    Ok(change)
}

fn whole_columns([top, _, bottom, _]: [u32; 4]) -> bool {
    top == 0 && bottom == MOST_ROWS - 1
}

fn check_range([top, left, bottom, right]: [u32; 4]) -> Result<(), Refused> {
    if top > bottom || left > right || bottom >= MOST_ROWS || right >= MOST_COLUMNS {
        return Err(not_there());
    }
    Ok(())
}

fn check_ranges(change: &Change, remaining: &mut u32, styles: usize) -> Result<(), Refused> {
    match change {
        Change::Cells { cells, .. }
            if cells.iter().any(|cell| {
                cell.look.is_none() && cell.style.flatten().is_some_and(|id| id as usize >= styles)
            }) =>
        {
            return Err(Refused::Invalid(
                "The cell refers to a missing style.".into(),
            ));
        }
        Change::Size {
            widths, heights, ..
        } => {
            within(widths.keys().copied(), false)?;
            within(heights.keys().copied(), true)?;
        }
        Change::Merges { add, remove, .. } => {
            for range in add.iter().chain(remove) {
                check_range(*range)?;
            }
        }
        Change::Clear { range, .. } | Change::Format { range, .. } => {
            check_range(*range)?;
            let [top, left, bottom, right] = *range;
            if matches!(change, Change::Format { .. }) && !whole_columns(*range) {
                *remaining = (bottom - top + 1)
                    .checked_mul(right - left + 1)
                    .and_then(|area| remaining.checked_sub(area))
                    .ok_or_else(|| {
                        Refused::Invalid(format!("Format whole columns or at most {MOST_ROWS} individual cells at a time."))
                    })?;
            }
        }
        Change::Group { changes } => {
            for inner in changes {
                check_ranges(inner, remaining, styles)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn validate_cell_batch(model: &mut Model, changes: &[Change]) -> Result<bool, Refused> {
    for change in changes {
        match change {
            Change::Cells { sheet, cells } => {
                cell_target(&mut model.sheets, sheet, cells)?;
            }
            Change::Clear { sheet, .. } | Change::Format { sheet, .. } => {
                sheet_with_cells(&mut model.sheets, sheet)?;
            }
            _ => return Ok(false),
        }
    }
    Ok(true)
}

fn cell_target<'m>(
    sheets: &'m mut [Sheet],
    id: &str,
    cells: &[CellChange],
) -> Result<&'m mut Sheet, Refused> {
    if cells
        .iter()
        .any(|cell| cell.row >= MOST_ROWS || cell.column >= MOST_COLUMNS)
    {
        return Err(not_there());
    }
    sheet_with_cells(sheets, id)
}

fn apply_one(model: &mut Model, change: &mut Change) -> Result<(), Refused> {
    match change {
        Change::Cells { sheet, cells } => {
            let target = cell_target(&mut model.sheets, sheet, cells)?;
            for cell in cells {
                if let Some(look) = &cell.look {
                    cell.style = Some(Some(look_index(&mut model.looks, look)));
                }
                set_cell(target, cell);
            }
        }
        Change::Clear { sheet, range } => {
            let cells = &mut sheet_with_cells(&mut model.sheets, sheet)?.cells;
            let [top, left, bottom, right] = *range;
            cells
                .extract_if((top, left)..=(bottom, right), |&(_, column), cell| {
                    if !(left..=right).contains(&column) {
                        return false;
                    }
                    cell.value = None;
                    cell.formula = None;
                    cell.style.is_none()
                })
                .for_each(drop);
        }
        Change::Format {
            sheet,
            range,
            look,
            style: assigned,
        } => {
            let target = sheet_with_cells(&mut model.sheets, sheet)?;
            let style = look_index(&mut model.looks, look);
            *assigned = Some(style);
            let [top, left, bottom, right] = *range;
            if whole_columns(*range) {
                target
                    .column_styles
                    .extend((left..=right).map(|col| (col, style)));
                for (&(_, column), cell) in &mut target.cells {
                    if (left..=right).contains(&column) {
                        cell.style = Some(style);
                    }
                }
            } else {
                for row in top..=bottom {
                    for column in left..=right {
                        target.cells.entry((row, column)).or_default().style = Some(style);
                    }
                }
            }
        }
        Change::ColumnStyle {
            sheet,
            column,
            look,
            style: assigned,
        } => {
            within([*column], false)?;
            let target = sheet_with_cells(&mut model.sheets, sheet)?;
            if let Some(look) = look {
                let style = look_index(&mut model.looks, look);
                *assigned = Some(style);
                target.column_styles.insert(*column, style);
            } else {
                *assigned = None;
                target.column_styles.remove(column);
            }
        }
        Change::Rows { sheet, at, count } => move_lines(model, sheet, *at, *count, true)?,
        Change::Columns { sheet, at, count } => move_lines(model, sheet, *at, *count, false)?,
        Change::AddSheet {
            id,
            name,
            index,
            source,
        } => {
            if model.sheet(id).is_some() {
                return Err(Refused::Invalid(format!(
                    "The sheet {name} is there already."
                )));
            }
            let mut sheet = Sheet {
                id: id.clone(),
                name: name.clone(),
                ..Sheet::default()
            };
            if let Some(source) = source {
                if model
                    .sheets
                    .iter()
                    .any(|known| known.number == source.number)
                {
                    return Err(Refused::Invalid(format!(
                        "The sheet number {} is already in use.",
                        source.number
                    )));
                }
                sheet.number = source.number;
                sheet.part = Some(source.part.clone());
                sheet.chart = source.chart;
            } else {
                sheet.number = model
                    .last_number
                    .checked_add(1)
                    .ok_or_else(|| Refused::Invalid("No sheet number is available.".into()))?;
            }
            model.last_number = model.last_number.max(sheet.number);
            let end = model.sheets.len();
            model.sheets.insert(index.unwrap_or(end).min(end), sheet);
        }
        Change::RenameSheet { sheet, name } => {
            model
                .sheet_mut(sheet)
                .ok_or_else(|| no_sheet(sheet))?
                .name
                .clone_from(name);
        }
        Change::RemoveSheet { sheet } => {
            if model.sheets.len() == 1 {
                return Err(Refused::Invalid(
                    "A workbook keeps its last sheet.".to_owned(),
                ));
            }
            if let Some(index) = model.sheets.iter().position(|known| known.id == *sheet) {
                let removed = model.sheets.remove(index);
                model
                    .names
                    .retain(|name| name.sheet_number != Some(removed.number));
            }
        }
        Change::Size {
            sheet,
            widths,
            heights,
        } => {
            let target = sheet_with_cells(&mut model.sheets, sheet)?;
            for (sizes, changes) in [(&mut target.widths, widths), (&mut target.heights, heights)] {
                for (&at, &size) in changes.iter() {
                    match size {
                        Some(size) => sizes.insert(at, size),
                        None => sizes.remove(&at),
                    };
                }
            }
        }
        Change::Merges { sheet, add, remove } => {
            let target = sheet_with_cells(&mut model.sheets, sheet)?;
            target.merges.retain(|merge| !remove.contains(merge));
            for merge in add.iter() {
                if !target.merges.contains(merge) {
                    target.merges.push(*merge);
                }
            }
        }
        Change::Hidden {
            sheet,
            rows,
            columns,
        } => hide(sheet_with_cells(&mut model.sheets, sheet)?, rows, columns)?,
        Change::Freeze {
            sheet,
            top,
            left,
            rows,
            columns,
        } => {
            let frozen = Frozen::new(*top, *left, *rows, *columns);
            within([frozen.top.saturating_add(frozen.rows)], true)?;
            within([frozen.left.saturating_add(frozen.columns)], false)?;
            sheet_with_cells(&mut model.sheets, sheet)?.frozen = frozen;
        }
        Change::DateSystem { date1904 } => model.dates_from_1904 = *date1904,
        Change::Styles { first, end, looks } => replace_styles(model, *first, *end, looks)?,
        Change::Group { changes } => {
            for change in changes {
                apply_one(model, change)?;
            }
        }
        Change::Ops { .. } => {
            return Err(Refused::Invalid("Ops cannot hold ops.".to_owned()));
        }
    }
    Ok(())
}

fn hide(
    sheet: &mut Sheet,
    rows: &BTreeMap<u32, bool>,
    columns: &BTreeMap<u32, bool>,
) -> Result<(), Refused> {
    within(rows.keys().copied(), true)?;
    within(columns.keys().copied(), false)?;
    for (lines, hidden) in [
        (&mut sheet.hidden_rows, rows),
        (&mut sheet.hidden_columns, columns),
    ] {
        for (line, hide) in hidden {
            if *hide {
                lines.insert(*line);
            } else {
                lines.remove(line);
            }
        }
    }
    Ok(())
}

fn replace_styles(
    model: &mut Model,
    first: usize,
    end: usize,
    looks: &[Look],
) -> Result<(), Refused> {
    if first > end || end > model.looks.len() {
        return Err(Refused::Invalid("The workbook style table changed.".into()));
    }
    let previous = model.looks.len();
    let next = first.checked_add(looks.len()).ok_or_else(not_there)?;
    if next.saturating_add(previous - end) > u32::MAX as usize {
        return Err(not_there());
    }
    if next != end && previous > end {
        for sheet in &mut model.sheets {
            let cells = sheet
                .cells
                .values_mut()
                .filter_map(|cell| cell.style.as_mut());
            for index in cells.chain(sheet.column_styles.values_mut()) {
                let slot = *index as usize;
                if (end..previous).contains(&slot) {
                    *index = u32::try_from(next + (slot - end)).map_err(|_| not_there())?;
                }
            }
        }
    }
    model.looks.splice(first..end, looks.iter().cloned());
    Ok(())
}

fn look_index(looks: &mut Vec<Look>, look: &Look) -> u32 {
    let found = looks.iter().position(|known| known == look);
    let index = found.unwrap_or_else(|| {
        looks.push(look.clone());
        looks.len() - 1
    });
    u32::try_from(index).unwrap_or(0)
}

fn set_cell(sheet: &mut Sheet, change: &CellChange) {
    let key = (change.row, change.column);
    let cell = sheet.cells.entry(key).or_default();
    let new = cell.is_empty();
    if let Some(value) = &change.value {
        cell.value.clone_from(value);
    }
    if let Some(formula) = &change.formula {
        cell.formula.clone_from(formula);
    }
    if let Some(style) = change.style {
        cell.style = style;
    } else if new && !cell.is_empty() {
        cell.style = sheet.column_styles.get(&change.column).copied();
    }
    if cell.is_empty() {
        sheet.cells.remove(&key);
    }
}

fn would_overflow(sheet: &Sheet, rows: bool, limit: u32) -> bool {
    let (sizes, looks, hidden) = if rows {
        (&sheet.heights, &sheet.row_looks, &sheet.hidden_rows)
    } else {
        (&sheet.widths, &sheet.column_looks, &sheet.hidden_columns)
    };
    let outside = |[_, _, bottom, right]: [u32; 4]| (if rows { bottom } else { right }) >= limit;
    sizes.range(limit..).next().is_some()
        || looks.range(limit..).next().is_some()
        || hidden.range(limit..).next().is_some()
        || (!rows && sheet.column_styles.range(limit..).next().is_some())
        || sheet
            .cells
            .keys()
            .any(|&(r, c)| (if rows { r } else { c }) >= limit)
        || sheet.merges.iter().copied().any(outside)
        || sheet
            .anchors
            .iter()
            .flat_map(|anchor| anchor.ranges.split_whitespace())
            .filter_map(parse_range)
            .any(outside)
}

fn move_lines(model: &mut Model, id: &str, at: u32, count: i32, rows: bool) -> Result<(), Refused> {
    let limit = if rows { MOST_ROWS } else { MOST_COLUMNS };
    if count == 0 || at.saturating_add(count.unsigned_abs()) > limit {
        return Err(not_there());
    }
    let shift = Shift { at, count };
    let target = sheet_with_cells(&mut model.sheets, id)?;
    if count > 0 && would_overflow(target, rows, limit - count.unsigned_abs()) {
        return Err(not_there());
    }
    let frozen = target.frozen.moved(shift, rows);
    within([frozen.top.saturating_add(frozen.rows)], true)?;
    within([frozen.left.saturating_add(frozen.columns)], false)?;
    let name = target.name.clone();
    let (row_shift, column_shift) = (rows.then_some(shift), (!rows).then_some(shift));
    for defined in &mut model.names {
        defined.text = shift_formula(&defined.text, false, &name, row_shift, column_shift);
    }
    for sheet in &mut model.sheets {
        let own = sheet.id == id;
        for cell in sheet.cells.values_mut() {
            if let Some(formula) = &cell.formula {
                cell.formula = Some(shift_formula(formula, own, &name, row_shift, column_shift));
            }
        }
    }
    let sheet = model.sheet_mut(id).ok_or_else(|| no_sheet(id))?;
    sheet.moved = true;
    let cells = std::mem::take(&mut sheet.cells);
    sheet.cells = cells
        .into_iter()
        .filter_map(|((row, column), cell)| {
            let key = if rows {
                (shift.line(row)?, column)
            } else {
                (row, shift.line(column)?)
            };
            Some((key, cell))
        })
        .collect();
    sheet.merges = std::mem::take(&mut sheet.merges)
        .into_iter()
        .filter_map(|[top, left, bottom, right]| {
            if rows {
                Some([shift.line(top)?, left, shift.line(bottom)?, right])
            } else {
                Some([top, shift.line(left)?, bottom, shift.line(right)?])
            }
        })
        .collect();
    let (sizes, looks, hidden) = if rows {
        (
            &mut sheet.heights,
            &mut sheet.row_looks,
            &mut sheet.hidden_rows,
        )
    } else {
        (
            &mut sheet.widths,
            &mut sheet.column_looks,
            &mut sheet.hidden_columns,
        )
    };
    *sizes = moved_keys(sizes, shift);
    *looks = moved_keys(looks, shift);
    if !rows {
        sheet.column_styles = moved_keys(&sheet.column_styles, shift);
    }
    *hidden = hidden.iter().filter_map(|line| shift.line(*line)).collect();
    sheet.frozen = frozen;
    for anchor in &mut sheet.anchors {
        anchor.ranges = shift_ranges(&anchor.ranges, shift, rows);
    }
    Ok(())
}

fn moved_keys<Value: Clone>(lines: &BTreeMap<u32, Value>, shift: Shift) -> BTreeMap<u32, Value> {
    lines
        .iter()
        .filter_map(|(line, value)| Some((shift.line(*line)?, value.clone())))
        .collect()
}

fn styles_safe(base: &Model, live: &Model, outside: &Model) -> bool {
    let changed = |id: u32| {
        let slot = id as usize;
        slot < base.looks.len() && base.looks.get(slot) != outside.looks.get(slot)
    };
    for sheet in &live.sheets {
        let saved = base.sheet(&sheet.id);
        for (key, cell) in &sheet.cells {
            if cell.style.is_some_and(changed)
                && cell.style
                    != saved
                        .and_then(|s| s.cells.get(key))
                        .and_then(|cell| cell.style)
            {
                return false;
            }
        }
        for (column, index) in &sheet.column_styles {
            if changed(*index) && saved.and_then(|s| s.column_styles.get(column)) != Some(index) {
                return false;
            }
        }
    }
    true
}

fn is_tab_edit(change: &Change) -> bool {
    matches!(
        change,
        Change::AddSheet { .. } | Change::RenameSheet { .. } | Change::RemoveSheet { .. }
    )
}

fn sheet_of(change: &Change) -> Option<&str> {
    match change {
        Change::Cells { sheet, .. }
        | Change::Clear { sheet, .. }
        | Change::Format { sheet, .. }
        | Change::ColumnStyle { sheet, .. }
        | Change::Rows { sheet, .. }
        | Change::Columns { sheet, .. }
        | Change::RenameSheet { sheet, .. }
        | Change::RemoveSheet { sheet }
        | Change::Size { sheet, .. }
        | Change::Merges { sheet, .. }
        | Change::Hidden { sheet, .. }
        | Change::Freeze { sheet, .. } => Some(sheet),
        Change::AddSheet { id, .. } => Some(id),
        _ => None,
    }
}

fn has_formula(change: &Change) -> bool {
    matches!(change, Change::Cells { cells, .. } if cells.iter().any(|cell| matches!(cell.formula, Some(Some(_)))))
}

#[derive(Default)]
struct LocalEdits<'a> {
    targets: ops::Targets<'a>,
    sheets: HashSet<&'a str>,
    widths: HashSet<(&'a str, u32)>,
    heights: HashSet<(&'a str, u32)>,
    hidden_rows: HashSet<(&'a str, u32)>,
    hidden_columns: HashSet<(&'a str, u32)>,
    frozen: HashSet<&'a str>,
    shifted: HashSet<&'a str>,
    renamed_or_removed: HashSet<&'a str>,
    has_tab_edit: bool,
    has_formula: bool,
    has_number: bool,
}

impl<'a> LocalEdits<'a> {
    fn add(&mut self, change: &'a Change) {
        self.has_tab_edit |= is_tab_edit(change);
        self.has_formula |= has_formula(change);
        self.has_number |= matches!(change, Change::Cells { cells, .. }
            if cells.iter().any(|cell| matches!(cell.value, Some(Some(Value::Number(_))))));
        self.sheets.extend(sheet_of(change));
        match change {
            Change::Group { changes } => {
                for inner in changes {
                    self.add(inner);
                }
            }
            Change::Rows { sheet, .. } | Change::Columns { sheet, .. } => {
                self.shifted.insert(sheet);
            }
            Change::RenameSheet { sheet, .. } | Change::RemoveSheet { sheet } => {
                self.renamed_or_removed.insert(sheet);
            }
            Change::Size {
                sheet,
                widths,
                heights,
            } => {
                self.widths
                    .extend(widths.keys().map(|col| (sheet.as_str(), *col)));
                self.heights
                    .extend(heights.keys().map(|row| (sheet.as_str(), *row)));
            }
            Change::Hidden {
                sheet,
                rows,
                columns,
            } => {
                self.hidden_rows
                    .extend(rows.keys().map(|row| (sheet.as_str(), *row)));
                self.hidden_columns
                    .extend(columns.keys().map(|col| (sheet.as_str(), *col)));
            }
            Change::Freeze { sheet, .. } => {
                self.frozen.insert(sheet);
            }
            _ => self.targets.add(change),
        }
    }

    fn conflicts(&self, change: &Change) -> bool {
        if is_tab_edit(change) && self.has_tab_edit {
            return true;
        }
        if matches!(
            change,
            Change::RenameSheet { .. } | Change::RemoveSheet { .. }
        ) {
            if self.has_formula {
                return true;
            }
            if let Some(sheet) = sheet_of(change)
                && self.sheets.contains(sheet)
            {
                return true;
            }
        }
        if let Some(sheet) = sheet_of(change)
            && (self.shifted.contains(sheet) || self.renamed_or_removed.contains(sheet))
        {
            return true;
        }
        if has_formula(change) && (!self.shifted.is_empty() || !self.renamed_or_removed.is_empty())
        {
            return true;
        }
        match change {
            Change::Group { changes } => changes.iter().any(|inner| self.conflicts(inner)),
            // Excel stores dates as numbers relative to the workbook calendar.
            Change::DateSystem { .. } => self.has_number || self.has_formula,
            Change::Size {
                sheet,
                widths,
                heights,
            } => {
                widths
                    .keys()
                    .any(|col| self.widths.contains(&(sheet.as_str(), *col)))
                    || heights
                        .keys()
                        .any(|row| self.heights.contains(&(sheet.as_str(), *row)))
            }
            Change::Hidden {
                sheet,
                rows,
                columns,
            } => {
                rows.keys()
                    .any(|row| self.hidden_rows.contains(&(sheet.as_str(), *row)))
                    || columns
                        .keys()
                        .any(|col| self.hidden_columns.contains(&(sheet.as_str(), *col)))
            }
            Change::Freeze { sheet, .. } => self.frozen.contains(sheet.as_str()),
            _ => self.targets.overlap(change).is_some(),
        }
    }
}

pub(crate) fn can_merge(
    base: &Model,
    live: &Model,
    outside: &Model,
    changes: &[Change],
    since: &[Ordered<Change>],
) -> bool {
    if !outside.looks.starts_with(&base.looks) && !styles_safe(base, live, outside) {
        return false;
    }
    let mut local = LocalEdits::default();
    for ordered in since {
        if !ordered.from_file() {
            local.add(&ordered.change);
        }
    }
    !changes.iter().any(|change| local.conflicts(change))
}

pub(crate) fn compare(from: &Model, to: &Model) -> Vec<Change> {
    let mut changes = Vec::new();
    if from.dates_from_1904 != to.dates_from_1904 {
        changes.push(Change::DateSystem {
            date1904: to.dates_from_1904,
        });
    }
    let first = from
        .looks
        .iter()
        .zip(&to.looks)
        .take_while(|(a, b)| a == b)
        .count();
    if first != from.looks.len() || first != to.looks.len() {
        changes.push(Change::Styles {
            first,
            end: from.looks.len(),
            looks: to.looks[first..].to_vec(),
        });
    }
    let mut tabs = Vec::new();
    for (index, sheet) in to.sheets.iter().enumerate() {
        let blank = Sheet::default();
        let old = if let Some(old) = from.sheet(&sheet.id) {
            if old.name != sheet.name {
                tabs.push(Change::RenameSheet {
                    sheet: sheet.id.clone(),
                    name: sheet.name.clone(),
                });
            }
            old
        } else {
            tabs.push(Change::AddSheet {
                id: sheet.id.clone(),
                name: sheet.name.clone(),
                index: Some(index),
                source: sheet.part.as_ref().map(|part| SheetSource {
                    number: sheet.number,
                    part: part.clone(),
                    chart: sheet.chart,
                }),
            });
            &blank
        };
        let columns: BTreeSet<_> = old
            .column_styles
            .keys()
            .chain(sheet.column_styles.keys())
            .copied()
            .collect();
        for column in columns {
            let before = old
                .column_styles
                .get(&column)
                .and_then(|index| from.looks.get(*index as usize));
            let look = sheet
                .column_styles
                .get(&column)
                .and_then(|index| to.looks.get(*index as usize));
            if look != before {
                changes.push(Change::ColumnStyle {
                    sheet: sheet.id.clone(),
                    column,
                    look: look.cloned(),
                    style: None,
                });
            }
        }
        changes.extend(cells_change(old, sheet));
        changes.extend(layout_changes(old, sheet));
    }
    for sheet in &from.sheets {
        if to.sheet(&sheet.id).is_none() {
            tabs.push(Change::RemoveSheet {
                sheet: sheet.id.clone(),
            });
        }
    }
    if tabs.len() > 1 {
        changes.insert(0, Change::Group { changes: tabs });
    } else if let Some(tab) = tabs.pop() {
        changes.insert(0, tab);
    }
    changes
}

fn sizes_change(old: &BTreeMap<u32, f64>, new: &BTreeMap<u32, f64>) -> BTreeMap<u32, Option<f64>> {
    old.keys()
        .chain(new.keys())
        .filter(|line| old.get(line) != new.get(line))
        .map(|line| (*line, new.get(line).copied()))
        .collect()
}

fn layout_changes(old: &Sheet, new: &Sheet) -> Vec<Change> {
    let mut changes = Vec::new();
    let widths = sizes_change(&old.widths, &new.widths);
    let heights = sizes_change(&old.heights, &new.heights);
    if !widths.is_empty() || !heights.is_empty() {
        changes.push(Change::Size {
            sheet: new.id.clone(),
            widths,
            heights,
        });
    }
    let others = |from: &[[u32; 4]], to: &[[u32; 4]]| -> Vec<[u32; 4]> {
        from.iter()
            .filter(|merge| !to.contains(merge))
            .copied()
            .collect()
    };
    let add = others(&new.merges, &old.merges);
    let remove = others(&old.merges, &new.merges);
    if !add.is_empty() || !remove.is_empty() {
        changes.push(Change::Merges {
            sheet: new.id.clone(),
            add,
            remove,
        });
    }
    let rows = hidden_change(&old.hidden_rows, &new.hidden_rows);
    let columns = hidden_change(&old.hidden_columns, &new.hidden_columns);
    if !rows.is_empty() || !columns.is_empty() {
        changes.push(Change::Hidden {
            sheet: new.id.clone(),
            rows,
            columns,
        });
    }
    if old.frozen != new.frozen {
        let Frozen {
            top,
            left,
            rows,
            columns,
        } = new.frozen;
        changes.push(Change::Freeze {
            sheet: new.id.clone(),
            top,
            left,
            rows,
            columns,
        });
    }
    changes
}

fn hidden_change(old: &BTreeSet<u32>, new: &BTreeSet<u32>) -> BTreeMap<u32, bool> {
    old.symmetric_difference(new)
        .map(|line| (*line, new.contains(line)))
        .collect()
}

fn cells_change(old: &Sheet, new: &Sheet) -> Option<Change> {
    let keys: BTreeSet<(u32, u32)> = old.cells.keys().chain(new.cells.keys()).copied().collect();
    let mut cells = Vec::new();
    for key in keys {
        let (before, after) = (old.cells.get(&key), new.cells.get(&key));
        if before == after {
            continue;
        }
        let empty = Cell::default();
        let before = before.unwrap_or(&empty);
        let after = after.unwrap_or(&empty);
        let formula_changed = before.formula != after.formula;
        cells.push(CellChange {
            row: key.0,
            column: key.1,
            value: (formula_changed || before.value != after.value).then(|| after.value.clone()),
            formula: formula_changed.then(|| after.formula.clone()),
            style: (before.style != after.style).then_some(after.style),
            look: None,
        });
    }
    (!cells.is_empty()).then(|| Change::Cells {
        sheet: new.id.clone(),
        cells,
    })
}
