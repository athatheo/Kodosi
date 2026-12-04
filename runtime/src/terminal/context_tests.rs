use super::*;

const MAC: LocalMachine = LocalMachine {
    hostname: None,
    machine_id: None,
};

fn local() -> LocalMachine {
    LocalMachine {
        hostname: Some("mac".to_owned()),
        ..MAC
    }
}

fn start(contexts: &mut Contexts, id: &str, fields: &str, group: u32) {
    contexts.apply(
        ContextSignal {
            action: ContextAction::Start,
            id: id.as_bytes().to_vec(),
            fields: fields.as_bytes().to_vec(),
        },
        Some(group),
    );
}

fn place(kind: PlaceKind, name: &str) -> ContextPlace {
    ContextPlace {
        kind,
        name: name.to_owned(),
    }
}

#[test]
fn values_are_unescaped_and_invalid_values_or_identifiers_are_ignored() {
    let mut contexts = Contexts::default();
    start(
        &mut contexts,
        "a",
        r"type=remote;targethost=a\x3bb\x5cc",
        10,
    );
    assert_eq!(
        contexts.summary(&local()).and_then(|context| context.place),
        Some(place(PlaceKind::Remote, r"a;b\c"))
    );

    let mut contexts = Contexts::default();
    start(
        &mut contexts,
        "a",
        "type=remote;targethost=bad\u{7}name",
        10,
    );
    start(
        &mut contexts,
        "b",
        &format!("type=remote;targethost={}", "x".repeat(256)),
        10,
    );
    assert_eq!(contexts.summary(&local()), None);
    assert_eq!(contexts.stack.len(), 2);

    for id in [String::new(), "x".repeat(65), "tab\tid".to_owned()] {
        start(&mut contexts, &id, "type=elevate;targetuser=root", 10);
    }
    assert_eq!(contexts.stack.len(), 2);
}
