use std::collections::HashSet;

use lopdf::{
    DEFAULT_MAX_DECOMPRESSED_SIZE, Dictionary, Document, Object, ObjectId, Stream,
    content::{Content, Operation},
};

use crate::read::{inherited, number_of, numbers};

const NARROWEST_LETTER: f64 = 0.25;
const WIDEST_LETTER: f64 = 1.1;
const DEEPEST_FORM: usize = 16;

type Matrix = [f64; 6];

fn multiply(left: Matrix, right: Matrix) -> Matrix {
    [
        left[1].mul_add(right[2], left[0] * right[0]),
        left[1].mul_add(right[3], left[0] * right[1]),
        left[3].mul_add(right[2], left[2] * right[0]),
        left[3].mul_add(right[3], left[2] * right[1]),
        left[5].mul_add(right[2], left[4] * right[0]) + right[4],
        left[5].mul_add(right[3], left[4] * right[1]) + right[5],
    ]
}

const IDENTITY: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

fn matrix_of(operands: &[Object]) -> Option<Matrix> {
    let numbers: Vec<f64> = operands.iter().map(number_of).collect::<Option<_>>()?;
    <[f64; 6]>::try_from(numbers).ok()
}

fn apply(matrix: Matrix, x: f64, y: f64) -> (f64, f64) {
    (
        matrix[2].mul_add(y, matrix[0] * x) + matrix[4],
        matrix[3].mul_add(y, matrix[1] * x) + matrix[5],
    )
}

fn hits(bounds: [f64; 4], rects: &[[f64; 4]]) -> bool {
    rects.iter().any(|rect| {
        bounds[0] < rect[2] && bounds[2] > rect[0] && bounds[1] < rect[3] && bounds[3] > rect[1]
    })
}

fn box_of(points: &[(f64, f64)]) -> [f64; 4] {
    let xs = points.iter().map(|point| point.0);
    let ys = points.iter().map(|point| point.1);
    [
        xs.clone().fold(f64::INFINITY, f64::min),
        ys.clone().fold(f64::INFINITY, f64::min),
        xs.fold(f64::NEG_INFINITY, f64::max),
        ys.fold(f64::NEG_INFINITY, f64::max),
    ]
}

fn landing([left, bottom, right, top]: [f64; 4], matrix: Matrix) -> [f64; 4] {
    box_of(&[
        apply(matrix, left, bottom),
        apply(matrix, right, bottom),
        apply(matrix, left, top),
        apply(matrix, right, top),
    ])
}

#[derive(Clone, Copy)]
struct SavedState {
    graphics: Matrix,
    font_size: f64,
    leading: f64,
    char_space: f64,
    word_space: f64,
    h_scale: f64,
}

struct State {
    graphics: Matrix,
    stack: Vec<SavedState>,
    text: Matrix,
    line: Matrix,
    x_min: f64,
    x_max: f64,
    font_size: f64,
    leading: f64,
    char_space: f64,
    word_space: f64,
    h_scale: f64,
}

impl State {
    fn new(
        graphics: Matrix,
        font_size: f64,
        leading: f64,
        char_space: f64,
        word_space: f64,
        h_scale: f64,
    ) -> Self {
        Self {
            graphics,
            stack: Vec::new(),
            text: IDENTITY,
            line: IDENTITY,
            x_min: 0.0,
            x_max: 0.0,
            font_size,
            leading,
            char_space,
            word_space,
            h_scale,
        }
    }

    fn move_line(&mut self, x: f64, y: f64) {
        self.line = multiply([1.0, 0.0, 0.0, 1.0, x, y], self.line);
        self.text = self.line;
        self.x_min = 0.0;
        self.x_max = 0.0;
    }

    fn take_text_bytes(&mut self, bytes: &[u8], size: f64, span_min: &mut f64, span_max: &mut f64) {
        let scale = self.h_scale;
        let count = bytes.len() as f64;
        let spaces = bytes.iter().filter(|&&b| b == b' ').count() as f64;
        let low = (count * (size * NARROWEST_LETTER + self.char_space) + spaces * self.word_space)
            * scale;
        let high =
            (count * (size * WIDEST_LETTER + self.char_space) + spaces * self.word_space) * scale;
        let (step_min, step_max) = if low <= high {
            (low, high)
        } else {
            (high, low)
        };
        let start = self.x_min.min(self.x_max);
        let end = self.x_max.max(self.x_min);
        *span_min = span_min.min(start).min(start + step_min);
        *span_max = span_max.max(end).max(end + step_max);
        self.x_min += step_min;
        self.x_max += step_max;
    }

    fn advance_text(&mut self, operation: &Operation) -> [f64; 4] {
        let size = self.font_size.abs().max(1.0);
        let scale = self.h_scale;
        let mut span_min = f64::INFINITY;
        let mut span_max = f64::NEG_INFINITY;

        let items: &[Object] = match operation.operator.as_str() {
            "\"" => operation.operands.get(2..3).unwrap_or_default(),
            _ => &operation.operands,
        };
        for operand in items {
            match operand {
                Object::String(bytes, _) => {
                    self.take_text_bytes(bytes, size, &mut span_min, &mut span_max);
                }
                Object::Array(parts) => {
                    for part in parts {
                        match part {
                            Object::String(bytes, _) => {
                                self.take_text_bytes(bytes, size, &mut span_min, &mut span_max);
                            }
                            other => {
                                if let Some(adjust) = number_of(other) {
                                    let dx = (-adjust / 1000.0) * size * scale;
                                    self.x_min += dx;
                                    self.x_max += dx;
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        if !span_min.is_finite() || !span_max.is_finite() {
            span_min = self.x_min.min(self.x_max);
            span_max = self.x_max.max(self.x_min);
        }
        let matrix = multiply(self.text, self.graphics);
        box_of(&[
            apply(matrix, span_min, -size * 0.3),
            apply(matrix, span_max, -size * 0.3),
            apply(matrix, span_min, size * 1.1),
            apply(matrix, span_max, size * 1.1),
        ])
    }

    fn image_box(&self) -> [f64; 4] {
        landing([0.0, 0.0, 1.0, 1.0], self.graphics)
    }

    fn step(&mut self, operation: &Operation, rects: &[[f64; 4]]) -> bool {
        let number = |index: usize| {
            operation
                .operands
                .get(index)
                .and_then(number_of)
                .unwrap_or(0.0)
        };
        match operation.operator.as_str() {
            "q" => self.stack.push(SavedState {
                graphics: self.graphics,
                font_size: self.font_size,
                leading: self.leading,
                char_space: self.char_space,
                word_space: self.word_space,
                h_scale: self.h_scale,
            }),
            "Q" => {
                if let Some(saved) = self.stack.pop() {
                    self.graphics = saved.graphics;
                    self.font_size = saved.font_size;
                    self.leading = saved.leading;
                    self.char_space = saved.char_space;
                    self.word_space = saved.word_space;
                    self.h_scale = saved.h_scale;
                } else {
                    return true;
                }
            }
            "cm" => {
                if let Some(matrix) = matrix_of(&operation.operands) {
                    self.graphics = multiply(matrix, self.graphics);
                }
            }
            "BT" => {
                self.text = IDENTITY;
                self.line = IDENTITY;
                self.x_min = 0.0;
                self.x_max = 0.0;
            }
            "Tf" => self.font_size = number(1),
            "TL" => self.leading = number(0),
            "Tc" => self.char_space = number(0),
            "Tw" => self.word_space = number(0),
            "Tz" => self.h_scale = number(0) / 100.0,
            "Tm" => {
                if let Some(matrix) = matrix_of(&operation.operands) {
                    self.text = matrix;
                    self.line = matrix;
                    self.x_min = 0.0;
                    self.x_max = 0.0;
                }
            }
            "Td" => self.move_line(number(0), number(1)),
            "TD" => {
                self.leading = -number(1);
                self.move_line(number(0), number(1));
            }
            "T*" => self.move_line(0.0, -self.leading),
            "Tj" | "TJ" => return hits(self.advance_text(operation), rects),
            "'" => {
                self.move_line(0.0, -self.leading);
                return hits(self.advance_text(operation), rects);
            }
            "\"" => {
                self.word_space = number(0);
                self.char_space = number(1);
                self.move_line(0.0, -self.leading);
                return hits(self.advance_text(operation), rects);
            }
            "BI" => return hits(self.image_box(), rects),
            _ => {}
        }
        false
    }
}

fn path_points_of(operation: &Operation, graphics: Matrix, out: &mut Vec<(f64, f64)>) -> bool {
    let num = |i: usize| operation.operands.get(i).and_then(number_of);
    match operation.operator.as_str() {
        "m" | "l" => {
            if let (Some(x), Some(y)) = (num(0), num(1)) {
                out.push(apply(graphics, x, y));
            }
            true
        }
        "c" => {
            for pair in [(0, 1), (2, 3), (4, 5)] {
                if let (Some(x), Some(y)) = (num(pair.0), num(pair.1)) {
                    out.push(apply(graphics, x, y));
                }
            }
            true
        }
        "v" | "y" => {
            for pair in [(0, 1), (2, 3)] {
                if let (Some(x), Some(y)) = (num(pair.0), num(pair.1)) {
                    out.push(apply(graphics, x, y));
                }
            }
            true
        }
        "re" => {
            if let (Some(x), Some(y), Some(w), Some(h)) = (num(0), num(1), num(2), num(3)) {
                out.push(apply(graphics, x, y));
                out.push(apply(graphics, x + w, y));
                out.push(apply(graphics, x, y + h));
                out.push(apply(graphics, x + w, y + h));
            }
            true
        }
        "h" => true,
        _ => false,
    }
}

fn is_path_paint(operator: &str) -> bool {
    matches!(
        operator,
        "S" | "s" | "f" | "F" | "f*" | "B" | "B*" | "b" | "b*"
    )
}

fn unsure(name: &[u8]) -> String {
    format!(
        "The page draws {}, which a redaction cannot look into, so it redacts nothing.",
        String::from_utf8_lossy(name)
    )
}

fn failed(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn dictionary_of(document: &Document, object: &Object) -> Option<Dictionary> {
    let (_, object) = document.dereference(object).ok()?;
    object.as_dict().ok().cloned()
}

fn xobject(document: &Document, resources: &Dictionary, name: &[u8]) -> Option<ObjectId> {
    let (_, objects) = document.dereference(resources.get(b"XObject").ok()?).ok()?;
    objects.as_dict().ok()?.get(name).ok()?.as_reference().ok()
}

fn xobject_names(document: &Document, resources: &Dictionary) -> HashSet<Vec<u8>> {
    resources
        .get(b"XObject")
        .ok()
        .and_then(|object| dictionary_of(document, object))
        .map(|dict| dict.iter().map(|(name, _)| name.clone()).collect())
        .unwrap_or_default()
}

fn fresh_xobject_name(used: &mut HashSet<Vec<u8>>, counter: &mut usize) -> Vec<u8> {
    loop {
        let candidate = format!("FmR{}", *counter).into_bytes();
        *counter += 1;
        if used.insert(candidate.clone()) {
            return candidate;
        }
    }
}

fn with_replaced_xobjects(
    document: &mut Document,
    resources: &Dictionary,
    replacements: &[(Vec<u8>, ObjectId)],
    removed: &[Vec<u8>],
) -> Dictionary {
    let mut next_resources = resources.clone();
    let mut xobjects = resources
        .get(b"XObject")
        .ok()
        .and_then(|object| dictionary_of(document, object))
        .unwrap_or_default();
    for name in removed {
        xobjects.remove(name);
    }
    for (name, new_id) in replacements {
        xobjects.set(name.clone(), Object::Reference(*new_id));
    }
    next_resources.set("XObject", Object::Dictionary(xobjects));
    next_resources
}

struct OperationsResult {
    kept: Vec<Operation>,
    modified: bool,
    replacements: Vec<(Vec<u8>, ObjectId)>,
    removed_xobjects: Vec<Vec<u8>>,
    unclosed_q: usize,
}

struct Redaction<'r> {
    document: &'r mut Document,
    rects: &'r [[f64; 4]],
}

impl Redaction<'_> {
    fn operations(
        &mut self,
        operations: Vec<Operation>,
        resources: &Dictionary,
        mut state: State,
        depth: usize,
    ) -> Result<OperationsResult, String> {
        let mut kept = Vec::with_capacity(operations.len());
        let mut modified = false;
        let mut replacements: Vec<(Vec<u8>, ObjectId)> = Vec::new();
        let mut used_xobjects = xobject_names(self.document, resources);
        let mut kept_xobjects: HashSet<Vec<u8>> = HashSet::new();
        let mut dropped_xobjects: HashSet<Vec<u8>> = HashSet::new();
        let mut next_xobject = 0usize;
        let mut path_ops: Vec<Operation> = Vec::new();
        let mut path_points: Vec<(f64, f64)> = Vec::new();
        let mut path_has_clip = false;

        for operation in operations {
            if path_points_of(&operation, state.graphics, &mut path_points) {
                path_ops.push(operation);
                continue;
            }
            if matches!(operation.operator.as_str(), "W" | "W*") {
                path_has_clip = true;
                path_ops.push(operation);
                continue;
            }
            if operation.operator == "n" {
                kept.append(&mut path_ops);
                kept.push(operation);
                path_points.clear();
                path_has_clip = false;
                continue;
            }
            if is_path_paint(&operation.operator) {
                let hit = !path_points.is_empty() && hits(box_of(&path_points), self.rects);
                if hit {
                    modified = true;
                    if path_has_clip {
                        kept.append(&mut path_ops);
                        kept.push(Operation::new("n", Vec::new()));
                    } else {
                        path_ops.clear();
                    }
                } else {
                    kept.append(&mut path_ops);
                    kept.push(operation);
                }
                path_points.clear();
                path_has_clip = false;
                continue;
            }
            if !path_ops.is_empty() {
                kept.append(&mut path_ops);
                path_points.clear();
                path_has_clip = false;
            }

            if operation.operator == "Do" {
                let original_name = operation
                    .operands
                    .first()
                    .and_then(|name| name.as_name().ok())
                    .map(ToOwned::to_owned);
                match self.object(&operation, resources, &state, depth)? {
                    ObjectOutcome::Keep => {
                        if let Some(name) = original_name {
                            kept_xobjects.insert(name);
                        }
                        kept.push(operation);
                    }
                    ObjectOutcome::Remove => {
                        if let Some(name) = original_name {
                            dropped_xobjects.insert(name);
                        }
                        modified = true;
                    }
                    ObjectOutcome::ReplaceForm { new_id } => {
                        if let Some(name) = original_name {
                            dropped_xobjects.insert(name);
                        }
                        modified = true;
                        let fresh = fresh_xobject_name(&mut used_xobjects, &mut next_xobject);
                        replacements.push((fresh.clone(), new_id));
                        let mut rewritten = operation;
                        if let Some(first) = rewritten.operands.first_mut() {
                            *first = Object::Name(fresh);
                        }
                        kept.push(rewritten);
                    }
                }
            } else if state.step(&operation, self.rects) {
                modified = true;
            } else {
                kept.push(operation);
            }
        }
        if !path_ops.is_empty() {
            kept.append(&mut path_ops);
        }
        let removed_xobjects = dropped_xobjects
            .into_iter()
            .filter(|name| !kept_xobjects.contains(name))
            .collect();
        Ok(OperationsResult {
            kept,
            modified,
            replacements,
            removed_xobjects,
            unclosed_q: state.stack.len(),
        })
    }

    fn object(
        &mut self,
        operation: &Operation,
        resources: &Dictionary,
        state: &State,
        depth: usize,
    ) -> Result<ObjectOutcome, String> {
        let name = operation
            .operands
            .first()
            .and_then(|name| name.as_name().ok())
            .unwrap_or_default();
        let id = xobject(self.document, resources, name).ok_or_else(|| unsure(name))?;
        let kind = self
            .document
            .get_object(id)
            .and_then(Object::as_stream)
            .and_then(|stream| stream.dict.get(b"Subtype"))
            .and_then(Object::as_name)
            .map_err(|_| unsure(name))?;
        match kind {
            b"Image" => Ok(if hits(state.image_box(), self.rects) {
                ObjectOutcome::Remove
            } else {
                ObjectOutcome::Keep
            }),
            b"Form" if depth < DEEPEST_FORM => {
                if let Some(new_id) = self.form(id, resources, state, depth + 1)? {
                    Ok(ObjectOutcome::ReplaceForm { new_id })
                } else {
                    Ok(ObjectOutcome::Keep)
                }
            }
            _ => Err(unsure(name)),
        }
    }

    fn form(
        &mut self,
        id: ObjectId,
        outer: &Dictionary,
        state: &State,
        depth: usize,
    ) -> Result<Option<ObjectId>, String> {
        let stream = self
            .document
            .get_object(id)
            .and_then(Object::as_stream)
            .map_err(failed)?
            .clone();
        let matrix = stream
            .dict
            .get(b"Matrix")
            .ok()
            .and_then(|matrix| numbers(self.document, matrix))
            .and_then(|numbers| <[f64; 6]>::try_from(numbers).ok())
            .unwrap_or(IDENTITY);
        let graphics = multiply(matrix, state.graphics);
        let bounds = stream
            .dict
            .get(b"BBox")
            .ok()
            .and_then(|bounds| numbers(self.document, bounds))
            .and_then(|numbers| <[f64; 4]>::try_from(numbers).ok());
        if bounds.is_some_and(|bounds| !hits(landing(bounds, graphics), self.rects)) {
            return Ok(None);
        }
        let resources = match stream.dict.get(b"Resources") {
            Ok(resources) => dictionary_of(self.document, resources)
                .ok_or_else(|| "A form has broken resources.".to_owned())?,
            Err(_) => outer.clone(),
        };
        let content = stream
            .decompressed_content_with_limit(DEFAULT_MAX_DECOMPRESSED_SIZE)
            .map_err(failed)?;
        let operations = Content::decode(&content).map_err(failed)?.operations;
        let start = State::new(
            graphics,
            state.font_size,
            state.leading,
            state.char_space,
            state.word_space,
            state.h_scale,
        );
        let result = self.operations(operations, &resources, start, depth)?;
        if !result.modified && result.replacements.is_empty() {
            return Ok(None);
        }
        let content = Content {
            operations: result.kept,
        }
        .encode()
        .map_err(failed)?;
        let mut cloned = stream;
        if !result.replacements.is_empty() || !result.removed_xobjects.is_empty() {
            let updated = with_replaced_xobjects(
                self.document,
                &resources,
                &result.replacements,
                &result.removed_xobjects,
            );
            cloned.dict.set("Resources", Object::Dictionary(updated));
        }
        cloned.set_plain_content(content);
        Ok(Some(self.document.add_object(cloned)))
    }
}

enum ObjectOutcome {
    Keep,
    Remove,
    ReplaceForm { new_id: ObjectId },
}

fn black_boxes(operations: &mut Vec<Operation>, rects: &[[f64; 4]]) {
    operations.push(Operation::new("q", Vec::new()));
    operations.push(Operation::new("rg", vec![0.into(), 0.into(), 0.into()]));
    for &[left, bottom, right, top] in rects {
        let bounds = [left, bottom, right - left, top - bottom];
        operations.push(Operation::new("re", bounds.map(Object::Real).into()));
        operations.push(Operation::new("f", Vec::new()));
    }
    operations.push(Operation::new("Q", Vec::new()));
}

/// Rewrites the whole file, so redacted content cannot survive in an earlier revision.
pub(crate) fn redact(file: &[u8], page: ObjectId, rects: &[[f64; 4]]) -> Result<Vec<u8>, String> {
    if rects.is_empty()
        || rects.iter().any(|&[left, bottom, right, top]| {
            let width = right - left;
            let height = top - bottom;
            !width.is_finite() || !height.is_finite() || width <= 0. || height <= 0.
        })
    {
        return Err(
            "A redaction needs a finite rectangle with positive width and height.".to_owned(),
        );
    }
    let mut document = Document::load_mem(file).map_err(failed)?;
    let resources = document
        .get_dictionary(page)
        .ok()
        .and_then(|dictionary| inherited(&document, dictionary, b"Resources"))
        .and_then(|resources| dictionary_of(&document, resources))
        .unwrap_or_default();
    let content = document
        .get_page_content_with_limit(page, DEFAULT_MAX_DECOMPRESSED_SIZE)
        .map_err(failed)?;
    let operations = Content::decode(&content).map_err(failed)?.operations;
    let mut redaction = Redaction {
        document: &mut document,
        rects,
    };
    let start = State::new(IDENTITY, 12.0, 0.0, 0.0, 0.0, 1.0);
    let result = redaction.operations(operations, &resources, start, 0)?;
    let mut wrapped =
        Vec::with_capacity(result.kept.len() + result.unclosed_q + 2 + rects.len() * 2 + 3);
    wrapped.push(Operation::new("q", Vec::new()));
    wrapped.extend(result.kept);
    for _ in 0..=result.unclosed_q {
        wrapped.push(Operation::new("Q", Vec::new()));
    }
    black_boxes(&mut wrapped, rects);
    let content = Content {
        operations: wrapped,
    }
    .encode()
    .map_err(failed)?;
    let added = document.add_object(Stream::new(Dictionary::new(), content));
    if !result.replacements.is_empty() || !result.removed_xobjects.is_empty() {
        let updated = with_replaced_xobjects(
            &mut document,
            &resources,
            &result.replacements,
            &result.removed_xobjects,
        );
        let dictionary = document.get_dictionary_mut(page).map_err(failed)?;
        dictionary.set("Resources", Object::Dictionary(updated));
    }
    let dictionary = document.get_dictionary_mut(page).map_err(failed)?;
    dictionary.set("Contents", Object::Reference(added));
    let removed_annots = remove_notes(&mut document, page, rects).map_err(failed)?;
    strip_redacted_metadata(&mut document, &removed_annots);
    document.prune_objects();
    let mut bytes = Vec::with_capacity(file.len());
    document.save_to(&mut bytes).map_err(failed)?;
    Ok(bytes)
}

fn remove_notes(
    document: &mut Document,
    page: ObjectId,
    rects: &[[f64; 4]],
) -> Result<HashSet<ObjectId>, lopdf::Error> {
    let Ok(annotations) = document.get_dictionary(page)?.get(b"Annots") else {
        return Ok(HashSet::new());
    };
    let (_, annotations) = document.dereference(annotations)?;
    let mut removed = HashSet::new();
    let mut kept = Vec::new();
    for annotation in annotations.as_array()? {
        let bounds = document
            .dereference(annotation)
            .ok()
            .and_then(|(_, annotation)| annotation.as_dict().ok())
            .and_then(|annotation| annotation.get(b"Rect").ok())
            .and_then(|rect| numbers(document, rect))
            .and_then(|rect| <[f64; 4]>::try_from(rect).ok());
        if bounds.is_some_and(|bounds| hits(bounds, rects)) {
            if let Ok(id) = annotation.as_reference() {
                removed.insert(id);
            }
        } else {
            kept.push(annotation.clone());
        }
    }
    document
        .get_dictionary_mut(page)?
        .set("Annots", Object::Array(kept));
    Ok(removed)
}

fn strip_redacted_metadata(document: &mut Document, removed_annots: &HashSet<ObjectId>) {
    let Ok(catalog_id) = document.trailer.get(b"Root").and_then(Object::as_reference) else {
        return;
    };
    // Tagged-PDF structure trees can carry verbatim `/ActualText` or `/Alt` copies of redacted text.
    if let Ok(catalog) = document.get_dictionary_mut(catalog_id) {
        catalog.remove(b"StructTreeRoot");
    }
    if removed_annots.is_empty() {
        return;
    }
    let acro_entry = document
        .get_dictionary(catalog_id)
        .ok()
        .and_then(|catalog| catalog.get(b"AcroForm").ok().cloned());
    let acro_id = acro_entry
        .as_ref()
        .and_then(|form| form.as_reference().ok());
    let fields_entry = acro_entry
        .as_ref()
        .and_then(|form| dictionary_of(document, form))
        .and_then(|form| form.get(b"Fields").ok().cloned());
    let fields_id = fields_entry
        .as_ref()
        .and_then(|fields| fields.as_reference().ok());
    let mut field_ids = Vec::new();
    if let Some(fields) = fields_entry.as_ref()
        && let Ok((_, Object::Array(entries))) = document.dereference(fields)
    {
        for entry in entries {
            if let Ok(id) = entry.as_reference() {
                field_ids.push(id);
            }
        }
    }
    let mut stack = field_ids;
    let mut visited = HashSet::new();
    while let Some(id) = stack.pop() {
        if !visited.insert(id) {
            continue;
        }
        let kids: Vec<ObjectId> = document
            .get_dictionary(id)
            .ok()
            .and_then(|dict| dict.get(b"Kids").ok())
            .and_then(|kids| document.dereference(kids).ok())
            .and_then(|(_, obj)| obj.as_array().ok())
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_reference().ok())
                    .collect()
            })
            .unwrap_or_default();
        let has_removed_kid = kids.iter().any(|kid| removed_annots.contains(kid));
        if removed_annots.contains(&id) || has_removed_kid {
            if let Ok(dict) = document.get_dictionary_mut(id) {
                dict.remove(b"V");
                dict.remove(b"DV");
                dict.remove(b"RV");
                dict.remove(b"AP");
                if has_removed_kid {
                    let kept_kids: Vec<Object> = kids
                        .iter()
                        .filter(|kid| !removed_annots.contains(kid))
                        .map(|kid| Object::Reference(*kid))
                        .collect();
                    dict.set("Kids", Object::Array(kept_kids));
                }
            }
        }
        stack.extend(kids);
    }
    let filter_fields = |entries: Vec<Object>| -> Vec<Object> {
        entries
            .into_iter()
            .filter(|entry| {
                entry
                    .as_reference()
                    .ok()
                    .is_none_or(|id| !removed_annots.contains(&id))
            })
            .collect()
    };
    if let Some(fields_id) = fields_id {
        if let Ok(Object::Array(entries)) = document.get_object_mut(fields_id) {
            *entries = filter_fields(std::mem::take(entries));
        }
    } else if let Some(acro_id) = acro_id {
        if let Ok(form) = document.get_dictionary_mut(acro_id)
            && let Ok(Object::Array(entries)) = form.get(b"Fields").cloned()
        {
            form.set("Fields", Object::Array(filter_fields(entries)));
        }
    } else if let Ok(catalog) = document.get_dictionary_mut(catalog_id)
        && let Ok(Object::Dictionary(form)) = catalog.get_mut(b"AcroForm")
        && let Ok(Object::Array(entries)) = form.get(b"Fields").cloned()
    {
        form.set("Fields", Object::Array(filter_fields(entries)));
    }
}
