//! The controls of a window as the agent may see them: without secrets, and each under a name that
//! only the same native control keeps.

use std::collections::{HashMap, HashSet};

use desktop::{Control, Failure, MAX_CONTROLS, MAX_TEXT, Rect, control_ref, is_toggle};
use serde_json::Value;

pub(super) struct Element {
    pub(super) control: Control,
    pub(super) token: String,
    identifier: Option<String>,
}

#[derive(Hash, PartialEq, Eq)]
pub(super) struct Identity<'a> {
    role: &'a str,
    read_only: bool,
    key: &'a str,
    frame: Option<[u64; 4]>,
}

impl Element {
    /// Its name and its parent come once all are read.
    fn read(row: &Value, read_only: bool, token: &str) -> Self {
        let role = text(&row["role"]).unwrap_or_default();
        let value = text(&row["value"])
            .or_else(|| is_toggle(&role).then(|| text(&row["selected"])).flatten());
        let actions = row["actions"].as_array().into_iter().flatten();
        let actions = actions
            .filter_map(Value::as_str)
            .filter(|name| name.len() <= 64);
        Self {
            control: Control {
                reference: String::new(),
                read_only,
                role,
                label: text(&row["label"]).unwrap_or_default(),
                enabled: row["enabled"].as_bool(),
                selected: row["selected"].as_bool(),
                parent: None,
                actions: actions.take(16).map(str::to_owned).collect(),
                value,
                frame: rect(&row["frame"]),
            },
            token: token.to_owned(),
            identifier: text(&row["automation_id"]).filter(|id| !id.trim().is_empty()),
        }
    }

    pub(super) fn identity(&self) -> Option<Identity<'_>> {
        let control = &self.control;
        if control.role.trim().is_empty() {
            return None;
        }
        let (key, frame) = match &self.identifier {
            Some(id) => (id, None),
            None if !control.label.trim().is_empty() => {
                let f = control.frame?;
                (
                    &control.label,
                    Some([f.x, f.y, f.width, f.height].map(f64::to_bits)),
                )
            }
            None => return None,
        };
        Some(Identity {
            role: &control.role,
            read_only: control.read_only,
            key,
            frame,
        })
    }
}

#[derive(PartialEq)]
pub(super) struct Surface {
    title: Option<String>,
    total: Option<u64>,
    off_space: bool,
    pub(super) protected: bool,
    pub(super) partial: bool,
    pub(super) truncated: bool,
}

pub(super) struct Projection {
    pub(super) elements: Vec<Element>,
    pub(super) surface: Surface,
}

impl Projection {
    pub(super) fn matches(&self, surface: &Surface, previous: &[Element]) -> bool {
        &self.surface == surface
            && self.elements.len() == previous.len()
            && self
                .elements
                .iter()
                .zip(previous)
                .all(|(a, b)| a.identifier == b.identifier && a.control == b.control)
    }
}

pub(super) fn unique(elements: &[Element]) -> HashMap<Identity<'_>, Option<usize>> {
    let mut positions = HashMap::new();
    for (index, element) in elements.iter().enumerate() {
        if let Some(id) = element.identity() {
            positions
                .entry(id)
                .and_modify(|i| *i = None)
                .or_insert(Some(index));
        }
    }
    positions
}

pub(super) fn project(
    body: &Value,
    view: &str,
    previous: &[Element],
) -> Result<Projection, Failure> {
    let rows = body["elements"].as_array().ok_or(Failure::Refused)?;
    let labels = body["observations"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    let mut protected = rows.len() > MAX_CONTROLS || labels.iter().any(sensitive);
    let truncated = body["truncated"] == true
        || body["observations_truncated"] == true
        || rows.len() + labels.len() > MAX_CONTROLS;
    let mut partial = truncated || body["elements_complete"] != true;

    let hidden = secret_places(rows);
    let mut elements = Vec::new();
    let mut indices = HashMap::new();
    let mut parents = Vec::new();
    for (index, row) in rows.iter().chain(labels).take(MAX_CONTROLS).enumerate() {
        let parent = row["parent_index"].as_u64();
        let native = row["element_index"].as_u64();
        if sensitive(row)
            || [parent, native]
                .into_iter()
                .flatten()
                .any(|i| hidden.contains(&i))
        {
            protected = true;
            partial = true;
            continue;
        }
        let read_only = index >= rows.len();
        let token = if read_only {
            ""
        } else if let Some(token) = row["element_token"].as_str().filter(|s| !s.is_empty()) {
            token
        } else {
            partial = true;
            continue;
        };
        if !read_only
            && let Some(native) = native
            && indices.insert(native, elements.len()).is_some()
        {
            return Err(Failure::Refused);
        }
        parents.push(parent);
        elements.push(Element::read(row, read_only, token));
    }

    let origins = origins(&elements, if truncated { &[] } else { previous });
    for (index, e) in elements.iter_mut().enumerate() {
        e.control.reference = control_ref(view, index, origins[index]);
    }
    for (index, parent) in parents.into_iter().enumerate() {
        if let Some(&p) = parent.and_then(|p| indices.get(&p))
            && p != index
        {
            elements[index].control.parent = Some(elements[p].control.reference.clone());
        }
    }
    Ok(Projection {
        elements,
        surface: Surface {
            title: text(&body["window_title"]),
            total: body["total_element_count"].as_u64(),
            off_space: body["on_current_space"] == false,
            protected,
            partial,
            truncated,
        },
    })
}

/// The secure fields and all below them, because their value can also stand in a part that only shows
/// it. Native indices have gaps, so they are no places in `rows`.
fn secret_places(rows: &[Value]) -> HashSet<u64> {
    let mut hidden: HashSet<_> = rows
        .iter()
        .filter(|r| sensitive(r))
        .filter_map(|r| r["element_index"].as_u64())
        .collect();
    while !hidden.is_empty() {
        let count = hidden.len();
        for row in rows.iter().take(MAX_CONTROLS) {
            if let Some(index) = row["element_index"].as_u64()
                && row["parent_index"]
                    .as_u64()
                    .is_some_and(|p| hidden.contains(&p))
            {
                hidden.insert(index);
            }
        }
        if count == hidden.len() {
            break;
        }
    }
    hidden
}

/// Match controls across walks only when each match is unique in both. Use fresh SDK tokens.
fn origins<'a>(elements: &[Element], previous: &'a [Element]) -> Vec<Option<&'a Control>> {
    let mut origins = vec![None; elements.len()];
    let old = unique(previous);
    for (id, index) in unique(elements) {
        if let Some(index) = index
            && let Some(Some(prior)) = old.get(&id)
        {
            origins[index] = Some(&previous[*prior].control);
        }
    }
    origins
}

fn sensitive(row: &Value) -> bool {
    ["role", "subrole"]
        .iter()
        .filter_map(|key| row[*key].as_str())
        .any(|role| {
            let role = role.to_ascii_lowercase();
            role.contains("password") || role.contains("secure")
        })
        || ["protected", "secure", "is_password"]
            .iter()
            .any(|key| row[*key] == true)
}

fn text(value: &Value) -> Option<String> {
    match value {
        Value::String(s) if s.len() <= MAX_TEXT => Some(s.clone()),
        Value::Number(_) | Value::Bool(_) => Some(value.to_string()),
        _ => None,
    }
}

pub(super) fn rect(value: &Value) -> Option<Rect> {
    let frame = Rect {
        x: value["x"].as_f64()?,
        y: value["y"].as_f64()?,
        width: value["w"].as_f64().or_else(|| value["width"].as_f64())?,
        height: value["h"].as_f64().or_else(|| value["height"].as_f64())?,
    };
    (frame.width > 0.0 && frame.height > 0.0).then_some(frame)
}

pub(super) fn checked(s: &str) -> Option<bool> {
    match s {
        "1" | "true" | "checked" | "on" => Some(true),
        "0" | "false" | "unchecked" | "off" => Some(false),
        _ => None,
    }
}

pub(super) fn matches_value(control: &Control, expected: &str) -> bool {
    let Some(value) = control.value.as_deref() else {
        return false;
    };
    if is_toggle(&control.role)
        && let Some(next) = checked(expected)
    {
        return checked(value) == Some(next);
    }
    value == expected
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn private_checks_accept_fresh_tokens_but_not_changed_targets_or_dialogs_outside_a_filter() {
        let mut body = json!({
            "window_title":"Editor", "total_element_count":8,
            "elements":[{"element_token":"first","automation_id":"save","role":"AXButton",
                "label":"Save","enabled":true,"frame":{"x":5,"y":7,"w":40,"h":30}}]
        });
        let first = project(&body, "grant-1", &[]).unwrap();
        let current = project(&body, "grant-2", &first.elements).unwrap();
        let same = |state: &Value| {
            project(state, "grant-2", &current.elements)
                .unwrap()
                .matches(&current.surface, &current.elements)
        };
        body["elements"][0]["element_token"] = json!("fresh");
        assert!(same(&body));
        for (field, value) in [
            ("label", json!("Delete")),
            ("automation_id", json!("other")),
            ("enabled", json!(false)),
            ("value", json!("changed")),
            ("frame", json!({"x":55,"y":7,"w":40,"h":30})),
        ] {
            let mut changed = body.clone();
            changed["elements"][0][field] = value;
            assert!(!same(&changed));
        }
        body["total_element_count"] = json!(10);
        assert!(!same(&body));
    }

    #[test]
    fn projected_parents_are_public_refs_and_secure_subtrees_never_escape() {
        let state = json!({
            "elements_complete":true,
            "elements":[
                {"element_index":40,"element_token":"private","role":"AXGroup","parent_index":29},
                {"element_index":29,"element_token":"private","subrole":"AXSecureTextField","value":"hidden"},
                {"element_index":7,"element_token":"private","role":"AXGroup","automation_id":"private"},
                {"element_index":31,"element_token":"private","role":"AXCheckBox","parent_index":7,
                 "enabled":false,"selected":true}
            ],
            "observations":[
                {"parent_index":40,"role":"AXStaticText","label":"hidden"},
                {"parent_index":7,"role":"AXStaticText","label":"Total"}
            ]
        });
        let projected = project(&state, "grant-1", &[]).unwrap();
        assert!(projected.surface.partial && projected.surface.protected);
        let visible: Vec<_> = projected.elements.iter().map(|e| &e.control).collect();
        assert_eq!(visible.len(), 3);
        assert_eq!(visible[1].enabled, Some(false));
        assert_eq!(visible[1].selected, Some(true));
        assert!(visible[2].read_only);
        for row in &visible[1..] {
            assert_eq!(row.parent.as_ref(), Some(&visible[0].reference));
        }
        let public = serde_json::to_string(&visible).unwrap();
        assert!(!public.contains("hidden") && !public.contains("private"));
    }

    #[test]
    fn fresh_tokens_follow_unique_native_controls_not_recycled_rows() {
        let button = |id: &str, token: &str| {
            json!({
                "role":"button","label":"Apply","automation_id":id,"element_token":token
            })
        };
        let first = project(
            &json!({"elements":[button("A","a"),button("B","b")]}),
            "grant-1",
            &[],
        )
        .unwrap();
        let second = project(
            &json!({"elements":[button("B","new"),button("C","c")]}),
            "grant-2",
            &first.elements,
        )
        .unwrap();
        assert_eq!(second.elements[0].token, "new");
        let original = &first.elements[1].control.reference;
        assert!(second.elements[0].control.follows(original));
        assert!(!second.elements[1].control.follows(original));
        let ambiguous = project(
            &json!({"elements":[button("B","x"),button("B","y")]}),
            "grant-3",
            &second.elements,
        )
        .unwrap();
        assert!(
            ambiguous
                .elements
                .iter()
                .all(|e| !e.control.follows(original))
        );
        let later = project(
            &json!({"elements":[button("B","z")]}),
            "grant-4",
            &ambiguous.elements,
        )
        .unwrap();
        assert!(
            ambiguous
                .elements
                .iter()
                .all(|e| !later.elements[0].control.follows(&e.control.reference))
        );
    }
}
