use serde_json::{Value, json};

use super::*;

fn listing(fields: Value) -> Listing {
    Listing {
        user: Some("ana".to_owned()),
        epoch: 1,
        sessions: vec![super::super::tests::listed_terminal(fields)],
    }
}

#[test]
fn a_list_whose_canvas_shows_something_new_goes_to_the_apps_at_once_and_an_edit_keeps_the_pace() {
    let mut catalog = Catalog::default();
    let start = Instant::now();
    let screen =
        json!({"sequence": 1, "screen": {"shared": true}, "open": {"key": "screen", "at": 5}});
    assert!(
        catalog
            .changed(listing(json!({"title": "zsh"})), start)
            .is_some()
    );
    let soon = start + Duration::from_millis(10);
    assert!(
        catalog
            .changed(listing(json!({"title": "vim"})), soon)
            .is_none()
    );

    let shown = listing(json!({"title": "vim", "canvas": screen}));
    assert!(catalog.changed(shown, soon).is_some());
    assert_eq!(catalog.due(), None);

    let mut edited = screen;
    edited["sequence"] = json!(2);
    edited["change"] = json!({"key": "screen", "at": 6});
    assert!(
        catalog
            .changed(listing(json!({"title": "vim", "canvas": edited})), soon)
            .is_none()
    );
    assert_eq!(catalog.due(), Some(soon + PACE));
}
