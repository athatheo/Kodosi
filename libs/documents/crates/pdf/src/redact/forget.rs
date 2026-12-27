use std::collections::HashSet;

use lopdf::{
    DEFAULT_MAX_DECOMPRESSED_SIZE, Dictionary, Document, Object, ObjectId,
    content::{Content, Operation},
};

use super::{dictionary_of, failed, resources_of, unsure, xobject};

/// Takes the words out of a mark around something that a redaction removed, because they can repeat it.
pub(super) fn forget_words(
    document: &Document,
    resources: &Dictionary,
    mark: &mut Operation,
) -> Result<(), String> {
    match mark.operands.as_mut_slice() {
        [Object::Name(_)] => Ok(()),
        [Object::Name(_), Object::Dictionary(properties)] => {
            properties
                .as_hashmap_mut()
                .retain(|_, value| !holds_words(value));
            Ok(())
        }
        [Object::Name(_), Object::Name(name)] => {
            let properties = resources
                .get_deref(b"Properties", document)
                .and_then(Object::as_dict)
                .and_then(|names| names.get_deref(name, document))
                .and_then(Object::as_dict)
                .map_err(|_| unsure(b"marked content with unreadable properties"))?;
            // Other content can share these properties.
            let words: [&[u8]; 3] = [b"ActualText", b"Alt", b"E"];
            if words.iter().any(|key| properties.has(key)) {
                return Err(unsure(b"marked content with shared alternate text"));
            }
            Ok(())
        }
        _ => Err(unsure(b"marked content with unreadable properties")),
    }
}

fn holds_words(value: &Object) -> bool {
    match value {
        Object::Null
        | Object::Boolean(_)
        | Object::Integer(_)
        | Object::Real(_)
        | Object::Name(_) => false,
        Object::Array(items) => items.iter().any(holds_words),
        Object::Dictionary(entries) => entries.iter().any(|(_, value)| holds_words(value)),
        Object::String(..) | Object::Stream(_) | Object::Reference(_) => true,
    }
}

fn names_drawn(content: &[u8]) -> Result<Vec<Vec<u8>>, String> {
    let operations = Content::decode(content).map_err(failed)?.operations;
    Ok(operations
        .into_iter()
        .filter(|operation| operation.operator == "Do")
        .filter_map(|operation| Some(operation.operands.first()?.as_name().ok()?.to_owned()))
        .collect())
}

/// The pictures and forms that a file draws.
#[derive(Default)]
struct Drawn {
    ids: HashSet<ObjectId>,
    /// A form without a list of its own draws from the list of its page.
    names: HashSet<Vec<u8>>,
}

impl Drawn {
    fn by(document: &Document) -> Result<Self, String> {
        let mut drawn = Self::default();
        for page in document.page_iter() {
            let content = document
                .get_page_content_with_limit(page, DEFAULT_MAX_DECOMPRESSED_SIZE)
                .map_err(failed)?;
            let resources = resources_of(document, page);
            drawn.note(document, &content, Some(&resources))?;
        }
        for object in document.objects.values() {
            let Ok(dictionary) = object
                .as_dict()
                .or_else(|_| object.as_stream().map(|stream| &stream.dict))
            else {
                continue;
            };
            let resources = dictionary
                .get(b"Resources")
                .ok()
                .and_then(|resources| dictionary_of(document, resources));
            let mut contents = Vec::new();
            if let Ok(stream) = object.as_stream()
                && (is_kind(dictionary, b"Form") || resources.is_some())
            {
                contents.push(stream);
            }
            // The letters of a font can be drawings too.
            if let Ok(letters) = dictionary.get_deref(b"CharProcs", document) {
                let letters = letters.as_dict().map_err(failed)?;
                contents.extend(letters.iter().filter_map(|(_, letter)| {
                    let (_, letter) = document.dereference(letter).ok()?;
                    letter.as_stream().ok()
                }));
            }
            for stream in contents {
                let content = stream
                    .decompressed_content_with_limit(DEFAULT_MAX_DECOMPRESSED_SIZE)
                    .map_err(failed)?;
                drawn.note(document, &content, resources.as_ref())?;
            }
        }
        Ok(drawn)
    }

    fn note(
        &mut self,
        document: &Document,
        content: &[u8],
        resources: Option<&Dictionary>,
    ) -> Result<(), String> {
        for name in names_drawn(content)? {
            match resources.and_then(|listed| xobject(document, listed, &name)) {
                Some(id) => _ = self.ids.insert(id),
                None => _ = self.names.insert(name),
            }
        }
        Ok(())
    }
}

/// Remove replaced pictures and forms from all resource lists unless another drawing uses them.
/// Shared lists can otherwise retain resources unused by a page.
pub(super) fn forget_undrawn(
    document: &mut Document,
    replaced: &HashSet<ObjectId>,
) -> Result<(), String> {
    if replaced.is_empty() {
        return Ok(());
    }
    let drawn = Drawn::by(document)?;
    let stays = |name: &Vec<u8>, listed: &mut Object| {
        !listed
            .as_reference()
            .is_ok_and(|id| replaced.contains(&id) && !drawn.ids.contains(&id))
            || drawn.names.contains(name)
    };
    let mut shared = Vec::new();
    for object in document.objects.values_mut() {
        let dictionary = match object {
            Object::Dictionary(dictionary) => dictionary,
            Object::Stream(stream) => &mut stream.dict,
            _ => continue,
        };
        let resources = match dictionary.get_mut(b"Resources") {
            Ok(Object::Dictionary(resources)) => resources,
            _ => dictionary,
        };
        match resources.get_mut(b"XObject") {
            Ok(Object::Dictionary(listed)) => listed.as_hashmap_mut().retain(stays),
            Ok(Object::Reference(id)) => shared.push(*id),
            _ => {}
        }
    }
    for id in shared {
        if let Ok(listed) = document.get_dictionary_mut(id) {
            listed.as_hashmap_mut().retain(stays);
        }
    }
    document.prune_objects();
    Ok(())
}

/// Drops the copies of a drawing that other programs keep beside it.
pub(super) fn forget_copies(dictionary: &mut Dictionary) {
    dictionary.remove(b"Metadata");
    dictionary.remove(b"Thumb");
}

pub(super) fn is_kind(dictionary: &Dictionary, kind: &[u8]) -> bool {
    dictionary
        .get(b"Subtype")
        .and_then(Object::as_name)
        .is_ok_and(|known| known == kind)
}

fn note_of<'d>(document: &'d Document, annotation: &'d Object) -> Option<&'d Dictionary> {
    document.dereference(annotation).ok()?.1.as_dict().ok()
}

/// The note that this one belongs to, as its popup or as an answer.
fn note_before(note: &Dictionary) -> Option<ObjectId> {
    let way: &[u8] = if is_kind(note, b"Popup") {
        b"Parent"
    } else {
        b"IRT"
    };
    note.get(way).ok()?.as_reference().ok()
}

/// Takes notes off a page and out of the file, with their answers. Gives the objects that they were, or
/// nothing if every note stays.
pub(super) fn remove_notes(
    document: &mut Document,
    page: ObjectId,
    goes: impl Fn(&Document, &Dictionary) -> bool,
) -> Result<Option<HashSet<ObjectId>>, lopdf::Error> {
    let Ok(annotations) = document.get_dictionary(page)?.get(b"Annots") else {
        return Ok(None);
    };
    let annotations = document.dereference(annotations)?.1.as_array()?;
    let goes = |annotation: &Object| {
        note_of(document, annotation).is_some_and(|note| goes(document, note))
    };
    if !annotations.iter().any(goes) {
        return Ok(None);
    }
    let (gone, mut kept): (Vec<_>, Vec<_>) = annotations.iter().cloned().partition(goes);
    let mut gone: HashSet<_> = gone.iter().flat_map(Object::as_reference).collect();
    // What belongs to a note can stand beside the page, and would keep it in the file.
    let mut known = 0;
    while known < gone.len() {
        known = gone.len();
        kept.retain(|annotation| {
            let before = note_of(document, annotation).and_then(note_before);
            let goes = before.is_some_and(|note| gone.contains(&note));
            if goes {
                gone.extend(annotation.as_reference());
            }
            !goes
        });
    }
    for id in &gone {
        document.objects.insert(*id, Object::Null);
    }
    document
        .get_dictionary_mut(page)?
        .set("Annots", Object::Array(kept));
    Ok(Some(gone))
}

/// Drops the pages that someone took out before. An entry or a link that leads to one would keep it.
pub(super) fn forget_pages(document: &mut Document) {
    let shown: HashSet<_> = document.page_iter().collect();
    let is_page = |object: &Object| object.as_dict().is_ok_and(|page| page.has_type(b"Page"));
    let pages = document.objects.iter();
    let taken_out: Vec<_> = pages
        .filter(|(id, object)| is_page(object) && !shown.contains(id))
        .map(|(id, _)| *id)
        .collect();
    for page in taken_out {
        if let Ok(Some(notes)) = remove_notes(document, page, |_, _| true) {
            forget_values(document, &notes);
        }
        document.objects.insert(page, Object::Null);
    }
}

/// What an entry of a dictionary is or points at.
fn entry<'d>(
    document: &'d mut Document,
    holder: impl Fn(&mut Document) -> Option<&mut Dictionary>,
    name: &[u8],
) -> Option<&'d mut Object> {
    match holder(document)?.get(name).ok()?.as_reference() {
        Ok(id) => document.get_object_mut(id).ok(),
        Err(_) => holder(document)?.get_mut(name).ok(),
    }
}

/// The dictionary that this entry of another one is or points at.
pub(super) fn held_by<'d>(
    document: &'d mut Document,
    holder: impl Fn(&mut Document) -> Option<&mut Dictionary>,
    name: &[u8],
) -> Option<&'d mut Dictionary> {
    entry(document, holder, name)?.as_dict_mut().ok()
}

pub(super) fn catalog(document: &mut Document) -> Option<&mut Dictionary> {
    document.catalog_mut().ok()
}

fn form(document: &mut Document) -> Option<&mut Dictionary> {
    held_by(document, catalog, b"AcroForm")
}

/// Drops what the file says about its pages. The names of the programs and the dates stay.
pub(super) fn forget_description(document: &mut Document) {
    if let Some(info) = held_by(document, |document| Some(&mut document.trailer), b"Info") {
        let kept = ["CreationDate", "Creator", "ModDate", "Producer", "Trapped"].map(str::as_bytes);
        let info = info.as_hashmap_mut();
        info.retain(|name, _| kept.contains(&name.as_slice()));
    }
    // A form can hold all its pages once more, as XML.
    if let Some(form) = form(document) {
        form.remove(b"XFA");
    }
    if let Some(catalog) = catalog(document) {
        // The structure of a tagged file repeats its words. The signatures name who signed, and no longer hold.
        for name in ["DSS", "Metadata", "Perms", "StructTreeRoot"] {
            catalog.remove(name.as_bytes());
        }
    }
    // A program can keep its own copy of the whole drawing beside any page.
    for object in document.objects.values_mut() {
        match object {
            Object::Dictionary(dictionary) => dictionary.remove(b"PieceInfo"),
            Object::Stream(stream) => stream.dict.remove(b"PieceInfo"),
            _ => None,
        };
    }
}

/// Takes the values that these notes showed out of the form.
pub(super) fn forget_values(document: &mut Document, removed: &HashSet<ObjectId>) {
    let Some(Object::Array(fields)) = entry(document, form, b"Fields") else {
        return;
    };
    let mut open: Vec<ObjectId> = fields.iter().flat_map(Object::as_reference).collect();
    fields.retain(|field| !field.as_reference().is_ok_and(|id| removed.contains(&id)));
    let mut seen = HashSet::new();
    while let Some(id) = open.pop() {
        if !seen.insert(id) {
            continue;
        }
        let kids = kids_of(document, id);
        let shown_there = kids.iter().any(|kid| removed.contains(kid));
        if (shown_there || removed.contains(&id))
            && let Ok(field) = document.get_dictionary_mut(id)
        {
            for name in [b"V".as_slice(), b"DV", b"RV", b"AP", b"I"] {
                field.remove(name);
            }
            if shown_there {
                let kept = kids.iter().filter(|kid| !removed.contains(kid));
                let kept = kept.map(|kid| Object::Reference(*kid)).collect();
                field.set("Kids", Object::Array(kept));
            }
        }
        open.extend(kids);
    }
}

fn kids_of(document: &Document, field: ObjectId) -> Vec<ObjectId> {
    let kids = document
        .get_dictionary(field)
        .and_then(|field| field.get_deref(b"Kids", document))
        .and_then(Object::as_array);
    kids.into_iter()
        .flatten()
        .flat_map(Object::as_reference)
        .collect()
}
