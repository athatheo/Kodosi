use std::{collections::BTreeMap, fmt::Write as _};

pub(crate) const MOST_ROWS: u32 = 1_048_576;
pub(crate) const MOST_COLUMNS: u32 = 16_384;

pub(crate) fn column_name(mut column: u32) -> String {
    let mut letters = Vec::new();
    loop {
        letters.push(char::from(b'A' + u8::try_from(column % 26).unwrap_or(0)));
        if column < 26 {
            break;
        }
        column = column / 26 - 1;
    }
    letters.iter().rev().collect()
}

pub(crate) fn column_number(letters: &str) -> Option<u32> {
    let mut column = 0_u32;
    for letter in letters.bytes() {
        if !letter.is_ascii_alphabetic() {
            return None;
        }
        column = column
            .checked_mul(26)?
            .checked_add(u32::from(letter.to_ascii_uppercase() - b'A') + 1)?;
    }
    column.checked_sub(1)
}

pub(crate) fn cell_name(row: u32, column: u32) -> String {
    format!("{}{}", column_name(column), row + 1)
}

pub(crate) fn parse_cell(name: &str) -> Option<(u32, u32)> {
    let split = name.find(|letter: char| letter.is_ascii_digit())?;
    let (letters, digits) = name.split_at(split);
    let row: u32 = digits.parse().ok()?;
    Some((row.checked_sub(1)?, column_number(letters)?))
}

pub(crate) fn parse_range(name: &str) -> Option<[u32; 4]> {
    let (first, last) = name.split_once(':').unwrap_or((name, name));
    let (top, left) = parse_cell(first)?;
    let (bottom, right) = parse_cell(last)?;
    Some([top, left, bottom, right])
}

pub(crate) fn grid_range(name: &str) -> Option<[u32; 4]> {
    let [top, left, bottom, right] = parse_range(name)?;
    (top <= bottom && left <= right && bottom < MOST_ROWS && right < MOST_COLUMNS)
        .then_some([top, left, bottom, right])
}

pub(crate) fn range_name([top, left, bottom, right]: [u32; 4]) -> String {
    if (top, left) == (bottom, right) {
        return cell_name(top, left);
    }
    format!("{}:{}", cell_name(top, left), cell_name(bottom, right))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Reference {
    pub row: Option<u32>,
    pub column: Option<u32>,
    pub row_fixed: bool,
    pub column_fixed: bool,
}

impl Reference {
    fn write(self, out: &mut String) {
        if let Some(column) = self.column {
            if self.column_fixed {
                out.push('$');
            }
            out.push_str(&column_name(column));
        }
        if let Some(row) = self.row {
            if self.row_fixed {
                out.push('$');
            }
            let _ = write!(out, "{}", row + 1);
        }
    }
}

fn parse_reference(text: &str) -> Option<Reference> {
    let bytes = text.as_bytes();
    let mut index = 0;
    let column_fixed = bytes.first() == Some(&b'$');
    index += usize::from(column_fixed);
    let letters = bytes[index..]
        .iter()
        .take_while(|byte| byte.is_ascii_alphabetic())
        .count();
    let column = if letters > 0 {
        let column = column_number(&text[index..index + letters])?;
        (column < 18_278).then_some(column)?;
        Some(column)
    } else {
        None
    };
    index += letters;
    let row_fixed = bytes.get(index) == Some(&b'$');
    index += usize::from(row_fixed);
    let digits = &text[index..];
    let row = if digits.is_empty() {
        None
    } else {
        if !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        Some(digits.parse::<u32>().ok()?.checked_sub(1)?)
    };
    (column.is_some() || row.is_some()).then_some(Reference {
        row,
        column,
        row_fixed,
        column_fixed,
    })
}

fn is_name_letter(letter: char) -> bool {
    letter.is_alphanumeric() || matches!(letter, '_' | '.' | '$')
}

type ReferenceEnds = (Reference, Option<Reference>);
type MapReference<'a> =
    dyn Fn(Option<&str>, Reference, Option<Reference>) -> Option<ReferenceEnds> + 'a;

// A removed sheet invalidates its references even when a later tab reuses the name.
pub(crate) type SheetEdits = BTreeMap<String, Option<String>>;

enum Edit<'a> {
    Cells(&'a MapReference<'a>),
    Sheets(&'a SheetEdits),
}

fn map_references(formula: &str, change: &MapReference<'_>) -> String {
    rewrite(formula, Edit::Cells(change))
}

pub(crate) fn edit_sheets(formula: &mut String, names: &SheetEdits) {
    if formula.contains('!') {
        *formula = rewrite(formula, Edit::Sheets(names));
    }
}

fn quoted_end(letters: &[char], start: usize) -> usize {
    let quote = letters[start];
    let mut index = start + 1;
    while index < letters.len() {
        if letters[index] == quote {
            if letters.get(index + 1) != Some(&quote) {
                return index + 1;
            }
            index += 1;
        }
        index += 1;
    }
    index
}

fn sheet_token(token: &[char]) -> String {
    match token {
        ['\'', name @ .., '\''] => name.iter().collect::<String>().replace("''", "'"),
        _ => token.iter().collect(),
    }
}

fn renamed_sheet(sheet: &str, names: &SheetEdits) -> Option<String> {
    let renamed = |name: &str| {
        names
            .get(&name.to_uppercase())
            .cloned()
            .unwrap_or_else(|| Some(name.to_owned()))
    };
    if let Some((first, last)) = sheet.split_once(':') {
        Some(format!("{}:{}", renamed(first)?, renamed(last)?))
    } else {
        renamed(sheet)
    }
}

fn rewrite(formula: &str, edit: Edit<'_>) -> String {
    let letters: Vec<char> = formula.chars().collect();
    let mut out = String::with_capacity(formula.len());
    let mut index = 0;
    while index < letters.len() {
        let start = index;
        let first = letters[index];
        match first {
            '"' | '\'' => index = quoted_end(&letters, start),
            '[' if matches!(edit, Edit::Sheets(_)) => {
                // Structured references can contain headings like [Data!A1].
                while index < letters.len() {
                    let c = letters[index];
                    index += 1;
                    if c == ']' {
                        break;
                    }
                }
                out.extend(&letters[start..index]);
                continue;
            }
            c if is_name_letter(c) => {
                while index < letters.len() && is_name_letter(letters[index]) {
                    index += 1;
                }
            }
            c => {
                index += 1;
                out.push(c);
                continue;
            }
        }
        let mut split = None;
        if first != '"'
            && letters.get(index) == Some(&':')
            && (start == 0 || letters[start - 1] != '!')
        {
            let next = index + 1;
            let end = if letters.get(next) == Some(&'\'') {
                quoted_end(&letters, next)
            } else {
                word_at(&letters, next).1
            };
            if end > next && letters.get(end) == Some(&'!') {
                split = Some(index);
                index = end;
            }
        }
        if first != '"' && letters.get(index) == Some(&'!') {
            let sheet = match split {
                Some(colon) => format!(
                    "{}:{}",
                    sheet_token(&letters[start..colon]),
                    sheet_token(&letters[colon + 1..index])
                ),
                None => sheet_token(&letters[start..index]),
            };
            index += 1;
            match edit {
                Edit::Cells(change) => {
                    let prefix: String = letters[start..index].iter().collect();
                    index =
                        copy_reference(&letters, index, Some(&sheet), &prefix, change, &mut out);
                }
                Edit::Sheets(names) => {
                    // [Book]Data!A1 belongs to another workbook.
                    if sheet.contains('[') || (start > 0 && matches!(letters[start - 1], ']' | '#'))
                    {
                        out.extend(&letters[start..index]);
                        continue;
                    }
                    match renamed_sheet(&sheet, names) {
                        Some(name) if name == sheet => out.extend(&letters[start..index]),
                        Some(name) => {
                            let _ = write!(out, "'{}'!", name.replace('\'', "''"));
                        }
                        None => {
                            out.push_str("#REF!");
                            let (_, end) = word_at(&letters, index);
                            index = end;
                            if letters.get(end) == Some(&':') {
                                let (_, next) = word_at(&letters, end + 1);
                                if letters.get(next) != Some(&'!') {
                                    index = next;
                                }
                            }
                        }
                    }
                }
            }
        } else if let Edit::Cells(change) = edit
            && is_name_letter(first)
            && letters.get(index) != Some(&'(')
        {
            index = copy_reference(&letters, start, None, "", change, &mut out);
        } else {
            out.extend(&letters[start..index]);
        }
    }
    out
}

fn word_at(letters: &[char], start: usize) -> (String, usize) {
    let mut end = start;
    while end < letters.len() && is_name_letter(letters[end]) {
        end += 1;
    }
    (letters[start..end].iter().collect(), end)
}

fn copy_reference(
    letters: &[char],
    start: usize,
    sheet: Option<&str>,
    prefix: &str,
    change: &MapReference<'_>,
    out: &mut String,
) -> usize {
    let (word, end) = word_at(letters, start);
    let Some(first) = parse_reference(&word) else {
        out.push_str(prefix);
        out.push_str(&word);
        return end;
    };
    let mut second = None;
    let mut last = end;
    if letters.get(end) == Some(&':') {
        let (next, after) = word_at(letters, end + 1);
        if let Some(reference) = parse_reference(&next) {
            second = Some(reference);
            last = after;
        }
    }
    let whole_line = first.row.is_none() || first.column.is_none();
    if whole_line && second.is_none() {
        out.push_str(prefix);
        out.push_str(&word);
        return end;
    }
    out.push_str(prefix);
    match change(sheet, first, second) {
        Some((first, second)) => {
            first.write(out);
            if let Some(second) = second {
                out.push(':');
                second.write(out);
            }
        }
        None => out.push_str("#REF!"),
    }
    last
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Shift {
    pub at: u32,
    pub count: i32,
}

impl Shift {
    pub(crate) fn line(self, line: u32) -> Option<u32> {
        if self.count >= 0 {
            return Some(if line >= self.at {
                line + self.count.unsigned_abs()
            } else {
                line
            });
        }
        let removed = self.count.unsigned_abs();
        if line < self.at {
            Some(line)
        } else if line < self.at + removed {
            None
        } else {
            Some(line - removed)
        }
    }

    pub(crate) fn span(self, first: u32, last: u32) -> Option<(u32, u32)> {
        if self.count >= 0 {
            return Some((self.line(first)?, self.line(last)?));
        }
        let removed = self.count.unsigned_abs();
        let start = self
            .line(first)
            .or_else(|| (last >= self.at + removed).then_some(self.at))?;
        let end = self
            .line(last)
            .or_else(|| (first < self.at).then(|| self.at.saturating_sub(1)))?;
        Some((start, end))
    }
}

pub(crate) fn shift_formula(
    formula: &str,
    own_sheet: bool,
    sheet: &str,
    rows: Option<Shift>,
    columns: Option<Shift>,
) -> String {
    map_references(formula, &|named, first, second| {
        let here = named.map_or(own_sheet, |named| named == sheet);
        if !here {
            return Some((first, second));
        }
        let (mut first, mut second) = (first, second);
        if let Some(shift) = rows {
            move_axis(
                shift,
                &mut first,
                &mut second,
                |reference| reference.row,
                |reference, value| reference.row = value,
            )?;
        }
        if let Some(shift) = columns {
            move_axis(
                shift,
                &mut first,
                &mut second,
                |reference| reference.column,
                |reference, value| reference.column = value,
            )?;
        }
        Some((first, second))
    })
}

pub(crate) fn shift_ranges(ranges: &str, shift: Shift, rows: bool) -> String {
    ranges
        .split_whitespace()
        .filter_map(|range| {
            let [top, left, bottom, right] = parse_range(range)?;
            if rows {
                let (top, bottom) = shift.span(top, bottom)?;
                Some(range_name([top, left, bottom, right]))
            } else {
                let (left, right) = shift.span(left, right)?;
                Some(range_name([top, left, bottom, right]))
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn move_axis(
    shift: Shift,
    first: &mut Reference,
    second: &mut Option<Reference>,
    get: impl Fn(&Reference) -> Option<u32>,
    set: impl Fn(&mut Reference, Option<u32>),
) -> Option<()> {
    let Some(start) = get(first) else {
        return Some(());
    };
    match second {
        Some(end) => {
            let last = get(end)?;
            let (start, last) = shift.span(start, last)?;
            set(first, Some(start));
            set(end, Some(last));
        }
        None => set(first, Some(shift.line(start)?)),
    }
    Some(())
}

pub(crate) fn translate_shared(formula: &str, rows: i64, columns: i64) -> String {
    map_references(formula, &|_, first, second| {
        let moved = |mut reference: Reference| {
            if !reference.row_fixed
                && let Some(row) = reference.row
            {
                reference.row = Some(u32::try_from(i64::from(row) + rows).ok()?);
            }
            if !reference.column_fixed
                && let Some(column) = reference.column
            {
                reference.column = Some(u32::try_from(i64::from(column) + columns).ok()?);
            }
            Some(reference)
        };
        let first = moved(first)?;
        match second {
            Some(second) => Some((first, Some(moved(second)?))),
            None => Some((first, None)),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(formula: &str, at: u32, count: i32) -> String {
        shift_formula(formula, true, "Sheet1", Some(Shift { at, count }), None)
    }

    #[test]
    fn a_rename_preserves_both_ends_of_a_three_dimensional_reference() {
        let mut text =
            r#"SUM(Jan:Mar!A1,'Jan:End Month'!B2,'First Month:Jan'!C3,[2]Jan:Mar!D4)&"Jan:Mar!A1""#
                .to_owned();
        edit_sheets(
            &mut text,
            &BTreeMap::from([("JAN".into(), Some("New Year".into()))]),
        );
        assert_eq!(
            text,
            r#"SUM('New Year:Mar'!A1,'New Year:End Month'!B2,'First Month:New Year'!C3,[2]Jan:Mar!D4)&"Jan:Mar!A1""#
        );
    }

    #[test]
    fn only_local_sheet_references_follow_a_rename() {
        let mut text = r#"SUM(Data!B1,[2]Data!A1,Tab[Data!A1])&"Data!A1""#.to_owned();
        edit_sheets(
            &mut text,
            &BTreeMap::from([("DATA".into(), Some("June".into()))]),
        );
        assert_eq!(text, r#"SUM('June'!B1,[2]Data!A1,Tab[Data!A1])&"Data!A1""#);
    }

    #[test]
    fn inserted_rows_move_references_below_them() {
        assert_eq!(rows("A1+A5", 2, 3), "A1+A8");
        assert_eq!(rows("SUM($B$2:B9)", 3, 1), "SUM($B$2:B10)");
    }

    #[test]
    fn deleted_rows_shrink_ranges_and_break_single_cells() {
        assert_eq!(rows("SUM(A1:A9)", 2, -2), "SUM(A1:A7)");
        assert_eq!(rows("A3*2", 2, -1), "#REF!*2");
        assert_eq!(rows("SUM(A3:A4)", 2, -2), "SUM(#REF!)");
    }

    #[test]
    fn a_shared_formula_moves_its_relative_references() {
        assert_eq!(translate_shared("A1*$B$1+B$2", 2, 1), "B3*$B$1+C$2");
    }
}
