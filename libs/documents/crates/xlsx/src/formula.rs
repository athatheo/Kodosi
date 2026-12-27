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

pub(crate) fn is_name_letter(letter: char) -> bool {
    letter.is_alphanumeric() || matches!(letter, '_' | '.' | '$')
}

type ReferenceEnds = (Reference, Option<Reference>);
type MapReference<'a> =
    dyn Fn(Option<&str>, Reference, Option<Reference>) -> Option<ReferenceEnds> + 'a;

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

/// The end of what stands in brackets, which can hold others. A quote takes its meaning from the next sign.
/// None if they stay open.
pub(crate) fn bracket_end(letters: &[char], start: usize) -> Option<usize> {
    let mut depth = 0;
    let mut index = start;
    while index < letters.len() {
        match letters[index] {
            '[' => depth += 1,
            ']' => depth -= 1,
            '\'' => index += 1,
            _ => {}
        }
        index += 1;
        if depth == 0 {
            return Some(index);
        }
    }
    None
}

pub(crate) fn quoted_end(letters: &[char], start: usize) -> usize {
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

pub(crate) fn sheet_name(token: &str) -> String {
    token
        .strip_circumfix('\'', '\'')
        .map_or_else(|| token.to_owned(), |s| s.replace("''", "'"))
}

/// How a formula says that the cells behind this are on another sheet.
pub(crate) fn sheet_token(name: &str) -> String {
    format!("'{}'!", name.replace('\'', "''"))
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
            '[' => {
                index = bracket_end(&letters, start).unwrap_or(letters.len());
                // Keep the workbook qualifier attached to prevent a local shift from moving [2]Data!A1.
                while index < letters.len() && is_name_letter(letters[index]) {
                    index += 1;
                }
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
            let named = |token: &[char]| sheet_name(&token.iter().collect::<String>());
            let sheet = match split {
                Some(colon) => format!(
                    "{}:{}",
                    named(&letters[start..colon]),
                    named(&letters[colon + 1..index])
                ),
                None => named(&letters[start..index]),
            };
            index += 1;
            match edit {
                Edit::Cells(change) => {
                    let prefix: String = letters[start..index].iter().collect();
                    index =
                        copy_reference(&letters, index, Some(&sheet), &prefix, change, &mut out);
                }
                Edit::Sheets(names) => {
                    if sheet.contains('[') || (start > 0 && matches!(letters[start - 1], ']' | '#'))
                    {
                        out.extend(&letters[start..index]);
                        continue;
                    }
                    match renamed_sheet(&sheet, names) {
                        Some(name) if name == sheet => out.extend(&letters[start..index]),
                        Some(name) => out.push_str(&sheet_token(&name)),
                        None => {
                            out.push_str(GONE);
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

pub(crate) fn word_at(letters: &[char], start: usize) -> (String, usize) {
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
        None => out.push_str(GONE),
    }
    last
}

/// Rows or columns that come or go, from this one on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Shift {
    pub rows: bool,
    pub at: u32,
    pub count: i32,
}

impl Shift {
    /// The move that takes this one back.
    pub(crate) fn back(self) -> Self {
        let count = -self.count;
        Self { count, ..self }
    }

    fn last(self) -> u32 {
        (if self.rows { MOST_ROWS } else { MOST_COLUMNS }) - 1
    }

    /// Where a line goes. None if it goes away or falls off the end of the sheet.
    pub(crate) fn line(self, line: u32) -> Option<u32> {
        let lines = self.count.unsigned_abs();
        if line < self.at {
            Some(line)
        } else if self.count < 0 {
            (line >= self.at + lines).then(|| line - lines)
        } else {
            Some(line + lines).filter(|line| *line <= self.last())
        }
    }

    /// What is left of some lines. A whole column stays a whole column.
    pub(crate) fn span(self, first: u32, last: u32) -> Option<(u32, u32)> {
        if first == 0 && last == self.last() {
            return Some((first, last));
        }
        if self.count >= 0 {
            let start = self.line(first)?;
            return Some((start, self.line(last).unwrap_or_else(|| self.last())));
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

    /// What is left of a range, which shrinks when some of its lines go.
    pub(crate) fn range(self, [top, left, bottom, right]: [u32; 4]) -> Option<[u32; 4]> {
        if self.rows {
            let (top, bottom) = self.span(top, bottom)?;
            return Some([top, left, bottom, right]);
        }
        let (left, right) = self.span(left, right)?;
        Some([top, left, bottom, right])
    }

    /// What is left of a list of ranges, as the file writes it.
    pub(crate) fn ranges(self, ranges: &str) -> String {
        ranges
            .split_whitespace()
            .map(|range| shift_formula(range, true, "", self))
            .filter(|range| range != GONE)
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// What Excel writes for cells that are no more.
pub(crate) const GONE: &str = "#REF!";

pub(crate) fn shift_formula(formula: &str, own_sheet: bool, sheet: &str, shift: Shift) -> String {
    map_references(formula, &|named, first, second| {
        let here = named.map_or(own_sheet, |named| named.eq_ignore_ascii_case(sheet));
        if !here {
            return Some((first, second));
        }
        let line = |reference: Reference| {
            if shift.rows {
                reference.row
            } else {
                reference.column
            }
        };
        let at = |mut reference: Reference, line: u32| {
            if shift.rows {
                reference.row = Some(line);
            } else {
                reference.column = Some(line);
            }
            reference
        };
        let Some(start) = line(first) else {
            return Some((first, second));
        };
        let Some(second) = second else {
            return Some((at(first, shift.line(start)?), None));
        };
        let (start, end) = shift.span(start, line(second)?)?;
        Some((at(first, start), Some(at(second, end))))
    })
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

    #[test]
    fn references_follow_the_rows_that_come_and_go() {
        for (formula, at, count, expected) in [
            ("A1+A5", 2, 3, "A1+A8"),
            ("SUM($B$2:B9)", 3, 1, "SUM($B$2:B10)"),
            (
                "sheet1!A5+[2]Sheet1!A5+Table[A5]",
                2,
                3,
                "sheet1!A8+[2]Sheet1!A5+Table[A5]",
            ),
            ("SUM(A1:A9)", 2, -2, "SUM(A1:A7)"),
            ("A3*2", 2, -1, "#REF!*2"),
            ("SUM(A3:A4)", 2, -2, "SUM(#REF!)"),
            ("SUM(C2:C1048576)", 0, 2, "SUM(C4:C1048576)"),
            ("SUM(C1:C1048576)", 4, -2, "SUM(C1:C1048576)"),
        ] {
            let rows = true;
            let moved = shift_formula(formula, true, "Sheet1", Shift { rows, at, count });
            assert_eq!(moved, expected);
        }
        assert_eq!(translate_shared("A1*$B$1+B$2", 2, 1), "B3*$B$1+C$2");
    }

    #[test]
    fn a_rename_reaches_only_the_references_to_that_sheet() {
        let mut formula = r#"SUM(Jan!B1,Jan:Mar!A1,'Jan:End Month'!B2,'First Month:Jan'!C3,[2]Jan:Mar!D4,[2]Jan!A1,Tab[Jan!A1])&"Jan!A1""#
            .to_owned();
        let names = BTreeMap::from([("JAN".to_owned(), Some("New Year".to_owned()))]);
        edit_sheets(&mut formula, &names);
        assert_eq!(
            formula,
            r#"SUM('New Year'!B1,'New Year:Mar'!A1,'New Year:End Month'!B2,'First Month:New Year'!C3,[2]Jan:Mar!D4,[2]Jan!A1,Tab[Jan!A1])&"Jan!A1""#
        );
    }
}
