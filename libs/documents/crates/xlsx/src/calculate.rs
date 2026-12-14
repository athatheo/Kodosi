use std::{
    borrow::Cow,
    collections::HashSet,
    time::{Duration, Instant},
};

use formualizer::{
    DateSystem, ReferenceType,
    common::{ExcelError, ExcelErrorKind, LiteralValue, RangeAddress},
    parse::parse,
    workbook::{NamedRangeScope, Workbook, WorkbookConfig},
};

use crate::{
    formula::parse_range,
    model::{Model, Value},
};

pub(crate) const CALCULATION_TIME: Duration = Duration::from_secs(5);

pub(crate) struct Calculation<'a> {
    pub(crate) model: Cow<'a, Model>,
    pub(crate) every_formula: bool,
}

pub(crate) fn calculated(model: &Model, time: Duration) -> Option<Calculation<'_>> {
    let formulas = model
        .sheets
        .iter()
        .any(|sheet| sheet.cells.values().any(|cell| cell.formula.is_some()));
    if !formulas {
        return Some(Calculation {
            model: Cow::Borrowed(model),
            every_formula: true,
        });
    }
    let (book, unreadable) = workbook(model, time)?;
    let mut current = model.clone();
    let dates = date_system(model);
    let mut every_formula = unreadable.is_empty();
    for (index, sheet) in current.sheets.iter_mut().enumerate() {
        for (&(row, column), cell) in &mut sheet.cells {
            if cell.formula.is_none() || unreadable.contains(&(index, row, column)) {
                continue;
            }
            match book
                .get_value(&sheet.name, row + 1, column + 1)
                .and_then(|value| value_of(value, dates))
            {
                Some(value) => cell.value = Some(value),
                None => every_formula = false,
            }
        }
    }
    Some(Calculation {
        model: Cow::Owned(current),
        every_formula,
    })
}

pub(crate) fn without_results(model: &Model) -> Model {
    let mut model = model.clone();
    for sheet in &mut model.sheets {
        for cell in sheet.cells.values_mut() {
            if cell.formula.is_some() {
                cell.value = None;
            }
        }
    }
    model
}

const fn date_system(model: &Model) -> DateSystem {
    if model.dates_from_1904 {
        DateSystem::Excel1904
    } else {
        DateSystem::Excel1900
    }
}

fn readable(formula: &str) -> bool {
    parse(format!("={formula}")).is_ok_and(|ast| {
        !ast.get_dependencies()
            .iter()
            .any(|reference| matches!(reference, ReferenceType::External(_)))
    })
}

fn workbook(model: &Model, time: Duration) -> Option<(Workbook, HashSet<(usize, u32, u32)>)> {
    let deadline = Instant::now().checked_add(time)?;
    let mut config = WorkbookConfig::ephemeral();
    config.eval = config.eval.with_date_system(date_system(model));
    config.eval.defer_graph_building = true;
    let mut budgets = config.eval.resolved_evaluation_budgets();
    let mut book = Workbook::new_with_config(config);
    for sheet in &model.sheets {
        book.add_sheet(&sheet.name).ok()?;
    }
    for name in &model.names {
        if let Some(address) = address(&name.text) {
            let scope = if name.sheet_number.is_some() {
                NamedRangeScope::Sheet
            } else {
                NamedRangeScope::Workbook
            };
            drop(book.define_named_range(&name.name, &address, scope));
        }
    }
    let mut unreadable = HashSet::new();
    for (index, sheet) in model.sheets.iter().enumerate() {
        for (&(row, column), cell) in sheet.cells.iter().rev() {
            if Instant::now() >= deadline {
                return None;
            }
            if let Some(formula) = cell.formula.as_deref().filter(|formula| readable(formula)) {
                book.set_formula(&sheet.name, row + 1, column + 1, formula)
                    .ok()?;
                continue;
            }
            if cell.formula.is_some() {
                unreadable.insert((index, row, column));
            }
            if let Some(value) = &cell.value {
                book.set_value(&sheet.name, row + 1, column + 1, literal(value))
                    .ok()?;
            }
        }
    }
    // The engine checks its own deadline during graph construction and within
    // long-running functions. Only give it the time left after loading the cells.
    budgets.deadline.max_elapsed = Some(deadline.checked_duration_since(Instant::now())?);
    book.set_evaluation_resource_budgets(budgets);
    book.evaluate_all().ok()?;
    (Instant::now() < deadline).then_some((book, unreadable))
}

fn address(text: &str) -> Option<RangeAddress> {
    let (sheet, cells) = text.trim_start_matches('=').rsplit_once('!')?;
    let sheet = sheet
        .strip_circumfix('\'', '\'')
        .map_or_else(|| sheet.to_owned(), |quoted| quoted.replace("''", "'"));
    let [top, left, bottom, right] = parse_range(&cells.replace('$', ""))?;
    RangeAddress::new(sheet, top + 1, left + 1, bottom + 1, right + 1).ok()
}

fn literal(value: &Value) -> LiteralValue {
    match value {
        Value::Number(number) => LiteralValue::Number(*number),
        Value::Bool(on) => LiteralValue::Boolean(*on),
        Value::Text(text) => LiteralValue::Text(text.clone()),
        Value::Error { error } => LiteralValue::Error(ExcelError::from_error_string(error)),
    }
}

fn value_of(value: LiteralValue, dates: DateSystem) -> Option<Value> {
    Some(match value.finite_or_num_error() {
        LiteralValue::Int(number) => Value::Number(number as f64),
        LiteralValue::Number(number) => Value::Number(number),
        LiteralValue::Text(text) => Value::Text(text),
        LiteralValue::Boolean(on) => Value::Bool(on),
        LiteralValue::Empty => Value::Number(0.0),
        LiteralValue::Array(rows) => {
            return rows
                .into_iter()
                .next()?
                .into_iter()
                .next()
                .and_then(|value| value_of(value, dates));
        }
        LiteralValue::Error(error)
            if matches!(
                error.kind,
                ExcelErrorKind::Name | ExcelErrorKind::NImpl | ExcelErrorKind::Circ
            ) =>
        {
            return None;
        }
        LiteralValue::Error(error) => Value::Error {
            error: error.kind.to_string(),
        },
        LiteralValue::Pending => return None,
        temporal => Value::Number(temporal.as_serial_number_for(dates)?),
    })
}
