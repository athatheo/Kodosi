mod contents;
mod files;
mod forget;
mod place;

use std::collections::HashSet;

use contents::{forget_names, forget_titles};
pub(crate) use files::take_files;
use forget::{
    forget_copies, forget_description, forget_pages, forget_undrawn, forget_values, forget_words,
    remove_notes,
};
use lopdf::{
    DEFAULT_MAX_DECOMPRESSED_SIZE, Dictionary, Document, Object, ObjectId, Stream,
    content::{Content, Operation},
};
use place::{
    Graphics, IDENTITY, Matrix, State, box_of, hits, is_path_paint, landing, multiply,
    path_points_of,
};

use crate::read::{inherited, numbers};

const DEEPEST_FORM: usize = 16;

fn unsure(name: &[u8]) -> String {
    format!(
        "Cannot inspect {} on this page. No content was redacted.",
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

fn with_forms(
    document: &Document,
    resources: &Dictionary,
    forms: &[(Vec<u8>, ObjectId)],
) -> Dictionary {
    let mut resources = resources.clone();
    let mut listed = resources
        .get(b"XObject")
        .ok()
        .and_then(|object| dictionary_of(document, object))
        .unwrap_or_default();
    for (name, id) in forms {
        listed.set(name.clone(), Object::Reference(*id));
    }
    resources.set("XObject", Object::Dictionary(listed));
    resources
}

fn resources_of(document: &Document, page: ObjectId) -> Dictionary {
    document
        .get_dictionary(page)
        .ok()
        .and_then(|dictionary| inherited(document, dictionary, b"Resources"))
        .and_then(|resources| dictionary_of(document, resources))
        .unwrap_or_default()
}

struct OperationsResult {
    kept: Vec<Operation>,
    modified: bool,
    forms: Vec<(Vec<u8>, ObjectId)>,
    unclosed_q: usize,
}

/// A path from its first point until something paints it.
#[derive(Default)]
struct Path {
    operations: Vec<Operation>,
    points: Vec<(f64, f64)>,
    clips: bool,
}

impl Path {
    /// Gives an operation back that does not belong to a path.
    fn takes(&mut self, operation: Operation, graphics: Matrix) -> Option<Operation> {
        let clips = matches!(operation.operator.as_str(), "W" | "W*");
        if !clips && !path_points_of(&operation, graphics, &mut self.points) {
            return Some(operation);
        }
        self.clips |= clips;
        self.operations.push(operation);
        None
    }

    fn hits(&self, rects: &[[f64; 4]]) -> bool {
        !self.points.is_empty() && hits(box_of(&self.points), rects)
    }

    fn goes_to(&mut self, kept: &mut Vec<Operation>) {
        kept.append(&mut self.operations);
        self.points.clear();
        self.clips = false;
    }
}

/// The marks of a drawing, by their place among what stays. A mark can repeat the words of what it is
/// around.
#[derive(Default)]
struct Marks {
    open: Vec<usize>,
    points: Vec<usize>,
    /// The ones that lose their words.
    empty: HashSet<usize>,
}

impl Marks {
    fn meets(&mut self, operation: &Operation, place: usize) {
        match operation.operator.as_str() {
            "BMC" | "BDC" => self.open.push(place),
            "DP" => self.points.push(place),
            "EMC" => _ = self.open.pop(),
            _ => {}
        }
    }

    /// Something is gone that the open marks were around.
    fn lose(&mut self) {
        self.empty.extend(&self.open);
    }
}

struct Redaction<'r> {
    document: &'r mut Document,
    rects: &'r [[f64; 4]],
    /// The pictures and forms that this page no longer draws as they were.
    replaced: HashSet<ObjectId>,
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
        let mut forms = Vec::new();
        let mut names = xobject_names(self.document, resources);
        let mut next_name = 0;
        let mut path = Path::default();
        let mut marks = Marks::default();
        let mut modified = false;
        for operation in operations {
            let Some(operation) = path.takes(operation, state.now.matrix) else {
                continue;
            };
            let paints = is_path_paint(&operation.operator);
            let removed = if paints && path.hits(self.rects) {
                if path.clips {
                    path.goes_to(&mut kept);
                    kept.push(Operation::new("n", Vec::new()));
                } else {
                    path = Path::default();
                }
                true
            } else {
                path.goes_to(&mut kept);
                marks.meets(&operation, kept.len());
                if operation.operator == "Do" {
                    match self.object(&operation, resources, &state, depth)? {
                        ObjectOutcome::Keep => {
                            kept.push(operation);
                            false
                        }
                        ObjectOutcome::Remove => true,
                        ObjectOutcome::ReplaceForm { new_id } => {
                            let fresh = fresh_xobject_name(&mut names, &mut next_name);
                            kept.push(Operation::new("Do", vec![Object::Name(fresh.clone())]));
                            forms.push((fresh, new_id));
                            true
                        }
                    }
                } else if !paints && operation.operator != "n" && state.step(&operation, self.rects)
                {
                    true
                } else {
                    kept.push(operation);
                    false
                }
            };
            if removed {
                modified = true;
                marks.lose();
            }
        }
        path.goes_to(&mut kept);
        if modified {
            // A point does not say what it describes.
            marks.empty.extend(&marks.points);
        }
        for mark in marks.empty {
            forget_words(self.document, resources, &mut kept[mark])?;
        }
        Ok(OperationsResult {
            kept,
            modified,
            forms,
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
        let outcome = match kind {
            b"Image" if hits(state.image_box(), self.rects) => ObjectOutcome::Remove,
            b"Image" => ObjectOutcome::Keep,
            b"Form" if depth < DEEPEST_FORM => self
                .form(id, resources, state, depth + 1)?
                .map_or(ObjectOutcome::Keep, |new_id| ObjectOutcome::ReplaceForm {
                    new_id,
                }),
            _ => return Err(unsure(name)),
        };
        if !matches!(outcome, ObjectOutcome::Keep) {
            self.replaced.insert(id);
        }
        Ok(outcome)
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
        let graphics = multiply(matrix, state.now.matrix);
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
        let start = State::new(Graphics {
            matrix: graphics,
            ..state.now
        });
        let result = self.operations(operations, &resources, start, depth)?;
        if !result.modified {
            return Ok(None);
        }
        let content = Content {
            operations: result.kept,
        }
        .encode()
        .map_err(failed)?;
        let mut cloned = stream;
        forget_copies(&mut cloned.dict);
        let resources = with_forms(self.document, &resources, &result.forms);
        cloned.dict.set("Resources", resources);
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
    let resources = resources_of(&document, page);
    let content = document
        .get_page_content_with_limit(page, DEFAULT_MAX_DECOMPRESSED_SIZE)
        .map_err(failed)?;
    let operations = Content::decode(&content).map_err(failed)?.operations;
    let mut redaction = Redaction {
        document: &mut document,
        rects,
        replaced: HashSet::new(),
    };
    let start = State::new(Graphics {
        matrix: IDENTITY,
        font_size: 12.0,
        leading: 0.0,
        char_space: 0.0,
        word_space: 0.0,
        h_scale: 1.0,
        rise: 0.0,
    });
    let result = redaction.operations(operations, &resources, start, 0)?;
    let replaced = redaction.replaced;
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
    let content = document.add_object(Stream::new(Dictionary::new(), content));
    let resources = with_forms(&document, &resources, &result.forms);
    let dictionary = document.get_dictionary_mut(page).map_err(failed)?;
    forget_copies(dictionary);
    dictionary.set("Resources", resources);
    dictionary.set("Contents", content);
    let covered = |document: &Document, note: &Dictionary| {
        let bounds = note.get(b"Rect").ok();
        let bounds = bounds.and_then(|bounds| numbers(document, bounds));
        let bounds = bounds.and_then(|bounds| <[f64; 4]>::try_from(bounds).ok());
        bounds.is_some_and(|bounds| hits(bounds, rects))
    };
    if let Some(notes) = remove_notes(&mut document, page, covered).map_err(failed)? {
        forget_values(&mut document, &notes);
    }
    take_files(&mut document).map_err(failed)?;
    forget_pages(&mut document);
    forget_names(&mut document);
    forget_titles(&mut document, page);
    forget_description(&mut document);
    document.prune_objects();
    forget_undrawn(&mut document, &replaced)?;
    let mut bytes = Vec::with_capacity(file.len());
    document.save_to(&mut bytes).map_err(failed)?;
    Ok(bytes)
}
