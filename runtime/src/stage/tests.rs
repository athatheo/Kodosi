use serde_json::{Value, json};

use super::*;

/// One app with its stage, as an app holds it: as JSON between two steps.
struct App {
    stage: Value,
    saved: Saved,
}

impl App {
    fn new() -> Self {
        Self {
            stage: json!({}),
            saved: Saved::default(),
        }
    }

    /// The app after a restart, signed in to the account whose stage `self` saved.
    fn started_again(&self) -> Self {
        let mut app = Self {
            stage: json!({"layout": self.stage()["layout"]}),
            saved: Saved::default(),
        };
        app.account(&self.saved.clone());
        app
    }

    fn stage(&self) -> &Value {
        &self.stage
    }

    fn act(&mut self, action: Value) -> Vec<Effect> {
        let stage = serde_json::from_value(self.stage.clone()).unwrap();
        let step = step(stage, serde_json::from_value(action).unwrap());
        self.stage = serde_json::to_value(&step.stage).unwrap();
        self.saved = step.saved;
        step.effects
    }

    fn account(&mut self, saved: &Saved) {
        self.act(json!({"type": "account", "terminals": saved.terminals, "selected": saved.selected, "pins": saved.pins}));
    }

    /// Gives the list of sessions and returns the ones that came to the stage by themselves.
    fn list(&mut self, sessions: &[Value]) -> Vec<String> {
        self.act(json!({"type": "sessions", "sessions": sessions}))
            .into_iter()
            .flat_map(|effect| match effect {
                Effect::Arrived { ids } => ids,
                other => panic!("{other:?}"),
            })
            .collect()
    }

    fn show(&mut self, id: &str) -> Vec<Effect> {
        self.act(json!({"type": "show", "id": id, "origin": {"owner": "ana", "host": "mini"}}))
    }

    fn does(&mut self, kind: &str, id: &str) {
        assert_eq!(self.act(json!({"type": kind, "id": id})), []);
    }

    fn lay_out(&mut self, layout: &str) -> Vec<Effect> {
        self.act(json!({"type": "layout", "layout": layout}))
    }

    fn staged(&self) -> Vec<&str> {
        self.stage["staged"]
            .as_array()
            .unwrap()
            .iter()
            .map(|id| id.as_str().unwrap())
            .collect()
    }

    fn selected(&self) -> Option<&str> {
        self.stage["selected"].as_str()
    }

    fn focused(&self) -> Option<&str> {
        self.stage["focused"].as_str()
    }

    fn canvas(&self) -> Option<&str> {
        self.stage["canvas"].as_str()
    }
}

fn on_mini(id: &str) -> Value {
    json!({"id": id, "owner": "ana", "host": "mini"})
}

fn again(id: &str, before: &str) -> Value {
    json!({"id": id, "owner": "ana", "host": "mini", "restoredFrom": before})
}

fn here(id: &str) -> Value {
    json!({"id": id, "local": true})
}

fn with_canvas(id: &str) -> Value {
    json!({"id": id, "owner": "ana", "host": "mini", "showsCanvas": true})
}

/// An app in the grid with the sessions `ids` on its stage, the last one selected.
fn grid_of(ids: &[&str]) -> App {
    let mut app = App::new();
    assert_eq!(app.lay_out("grid"), []);
    app.list(&ids.iter().map(|id| on_mini(id)).collect::<Vec<_>>());
    for id in ids {
        assert_eq!(app.show(id), []);
    }
    app
}

#[test]
fn the_saved_stage_of_an_account_comes_back_when_its_sessions_are_listed() {
    let mut first = App::new();
    first.account(&Saved::default());
    first.show("a");
    assert_eq!(first.staged(), ["a"]);
    let owner = first.saved.clone();
    assert_eq!(owner.terminals, ["a"]);

    let mut app = first.started_again();
    assert_eq!(app.list(&[]), [] as [&str; 0]);
    assert_eq!(app.list(&[on_mini("a")]), ["a"]);
    assert_eq!(app.staged(), ["a"]);

    app.account(&Saved::default());
    assert_eq!(app.staged(), [] as [&str; 0]);
    assert_eq!(app.list(&[on_mini("a")]), [] as [&str; 0]);

    app.account(&owner);
    assert_eq!(app.list(&[on_mini("a")]), ["a"]);
    app.does("dismiss", "a");
    assert_eq!(app.list(&[on_mini("a")]), [] as [&str; 0]);
    assert_eq!(app.saved.terminals, [] as [&str; 0]);
}

#[test]
fn the_saved_stage_comes_back_in_its_order_up_to_six_without_hidden_sessions() {
    let ids = ["a", "b", "c", "d", "e", "f", "g", "h"];
    let mut app = App::new();
    app.account(&Saved {
        terminals: ids.map(str::to_owned).to_vec(),
        selected: Some("c".to_owned()),
        pins: vec![],
    });
    assert_eq!(app.list(&[on_mini("c"), on_mini("a")]), ["a", "c"]);
    assert_eq!(app.staged(), ["a", "c"]);
    assert_eq!((app.selected(), app.focused()), (Some("c"), Some("c")));

    let mut hidden = on_mini("b");
    hidden["hidden"] = json!(true);
    let rest = ["d", "e", "f", "g", "h"].map(on_mini);
    let mut all = vec![on_mini("a"), hidden, on_mini("c")];
    all.extend(rest);
    assert_eq!(app.list(&all), ["d", "e", "f", "g"]);
    assert_eq!(app.staged(), ["a", "c", "d", "e", "f", "g"]);
    assert_eq!(app.saved.terminals, ["a", "c", "d", "e", "f", "g"]);
}

#[test]
fn a_session_that_this_computer_started_again_takes_the_place_of_the_one_before() {
    let mut first = App::new();
    first.account(&Saved::default());
    first.list(&[here("before"), here("other")]);
    first.act(json!({"type": "show", "id": "before"}));
    first.act(json!({"type": "show", "id": "other"}));
    first.does("select", "before");

    let mut app = first.started_again();
    let mut next = here("next");
    next["restoredFrom"] = json!("before");
    assert_eq!(app.list(&[here("other"), next]), ["next", "other"]);
    assert_eq!(app.staged(), ["next", "other"]);
    assert_eq!(
        (app.selected(), app.focused()),
        (Some("next"), Some("next"))
    );
}

#[test]
fn a_session_that_this_computer_restored_while_the_app_runs_takes_its_place_before_the_server_names_it()
 {
    let published = |id: &str| json!({"id": id, "owner": "ana", "host": "mini", "local": true});
    let mut app = App::new();
    app.account(&Saved::default());
    app.list(&[published("before"), published("other")]);
    app.show("before");
    app.show("other");
    app.does("select", "before");

    assert_eq!(app.list(&[]), [] as [&str; 0]);
    let mut next = here("next");
    next["restoredFrom"] = json!("before");
    let mut other = here("other 2");
    other["restoredFrom"] = json!("other");
    assert_eq!(app.list(&[next, other]), ["next", "other 2"]);
    assert_eq!(app.staged(), ["next", "other 2"]);
    assert_eq!(
        (app.selected(), app.focused()),
        (Some("next"), Some("next"))
    );
}

#[test]
fn a_session_that_another_computer_started_again_takes_the_place_and_the_focus_of_the_one_that_ended()
 {
    let mut app = App::new();
    app.account(&Saved::default());
    app.list(&[on_mini("ended"), on_mini("other")]);
    app.show("ended");
    app.show("other");
    app.does("focus", "ended");
    assert_eq!(app.focused(), Some("ended"));

    assert_eq!(app.list(&[on_mini("other")]), [] as [&str; 0]);
    assert_eq!(app.staged(), ["other"]);
    assert_eq!(
        (app.selected(), app.focused()),
        (Some("other"), Some("other"))
    );

    assert_eq!(
        app.list(&[on_mini("other"), again("next", "ended")]),
        ["next"]
    );
    assert_eq!(app.staged(), ["next", "other"]);
    assert_eq!(
        (app.selected(), app.focused()),
        (Some("next"), Some("next"))
    );
}

#[test]
fn the_single_view_gives_the_stage_back_to_the_session_that_the_person_chose_unless_they_used_its_stand_in()
 {
    let mut app = App::new();
    app.account(&Saved::default());
    app.list(&[on_mini("first"), on_mini("chosen")]);
    app.show("first");
    app.show("chosen");

    app.list(&[on_mini("first")]);
    assert_eq!(app.focused(), Some("first"));
    app.list(&[]);
    app.list(&[again("first 2", "first"), again("chosen 2", "chosen")]);
    assert_eq!(app.staged(), ["first 2", "chosen 2"]);
    assert_eq!(app.focused(), Some("chosen 2"));

    app.list(&[again("first 2", "first")]);
    assert_eq!(app.focused(), Some("first 2"));
    assert_eq!(app.act(json!({"type": "keepShown"})), []);
    app.list(&[again("first 2", "first"), again("chosen 3", "chosen 2")]);
    assert_eq!(app.staged(), ["first 2", "chosen 3"]);
    assert_eq!(
        (app.selected(), app.focused()),
        (Some("first 2"), Some("first 2"))
    );
}

#[test]
fn a_session_follows_no_restart_on_another_computer_of_another_person_or_after_a_close() {
    let mut app = App::new();
    app.account(&Saved::default());
    app.list(&[on_mini("ended"), on_mini("closed"), on_mini("kept")]);
    app.show("ended");
    app.show("closed");
    app.show("kept");
    app.does("closing", "closed");
    app.does("closing", "kept");
    app.does("notClosing", "kept");
    app.list(&[on_mini("ended")]);
    assert_eq!(app.selected(), Some("ended"));
    app.list(&[]);

    let elsewhere =
        json!({"id": "elsewhere", "owner": "ana", "host": "air", "restoredFrom": "ended"});
    let of_another =
        json!({"id": "of another", "owner": "bob", "host": "mini", "restoredFrom": "ended"});
    let mut out_of_sight = again("out of sight", "ended");
    out_of_sight["hidden"] = json!(true);
    let refused = [elsewhere, of_another, again("reopened", "closed")];
    assert_eq!(app.list(&refused), [] as [&str; 0]);
    assert_eq!(app.staged(), [] as [&str; 0]);

    let mut listed = refused.to_vec();
    listed.push(again("kept 2", "kept"));
    assert_eq!(app.list(&listed), ["kept 2"]);
    listed.push(out_of_sight);
    assert_eq!(app.list(&listed), [] as [&str; 0]);
    assert_eq!(app.staged(), ["kept 2"]);
}

#[test]
fn the_layout_and_the_selected_session_survive_a_restart_of_the_app() {
    let mut first = App::new();
    first.account(&Saved::default());
    first.list(&[here("first"), here("second")]);
    first.act(json!({"type": "show", "id": "first"}));
    first.act(json!({"type": "show", "id": "second"}));
    assert_eq!(first.focused(), Some("second"));

    let mut single = first.started_again();
    assert_eq!(single.list(&[]), [] as [&str; 0]);
    let mut second = here("second 2");
    second["restoredFrom"] = json!("second");
    single.list(&[here("first"), second.clone()]);
    assert_eq!(
        (single.selected(), single.focused()),
        (Some("second 2"), Some("second 2"))
    );
    assert_eq!(single.lay_out("grid"), []);
    assert_eq!(single.focused(), None);

    let mut grid = single.started_again();
    grid.list(&[here("first"), second]);
    assert_eq!(grid.staged(), ["first", "second 2"]);
    assert_eq!((grid.selected(), grid.focused()), (Some("second 2"), None));
}

#[test]
fn a_full_grid_takes_no_more_session_and_a_session_that_stands_alone_lets_the_one_looked_at_least_make_room()
 {
    let mut app = grid_of(&["a", "b", "c", "d", "e", "f"]);
    app.does("select", "a");
    assert_eq!(app.show("g"), [Effect::Full]);
    assert_eq!(app.staged(), ["a", "b", "c", "d", "e", "f"]);
    assert_eq!(app.selected(), Some("a"));
    assert_eq!(app.show("c"), []);

    assert_eq!(app.lay_out("single"), []);
    assert_eq!(app.focused(), Some("c"));
    assert_eq!(app.show("g"), [Effect::MadeRoom { id: "b".to_owned() }]);
    assert_eq!(app.staged(), ["a", "c", "d", "e", "f", "g"]);
    assert_eq!((app.selected(), app.focused()), (Some("g"), Some("g")));

    let mut restored = app.started_again();
    restored.list(&["a", "c", "d", "e", "f", "g", "h"].map(on_mini));
    assert_eq!(restored.focused(), Some("g"));
    assert_eq!(
        restored.show("h"),
        [Effect::MadeRoom { id: "a".to_owned() }],
        "a session that the person did not look at leaves before one that they looked at"
    );
}

#[test]
fn minimizing_the_selected_session_selects_the_first_and_shows_it_when_one_stands_alone() {
    let mut app = grid_of(&["a", "b", "c"]);
    app.does("dismiss", "a");
    assert_eq!((app.staged(), app.selected()), (vec!["b", "c"], Some("c")));
    app.does("dismiss", "c");
    assert_eq!(
        (app.staged(), app.selected(), app.focused()),
        (vec!["b"], Some("b"), None)
    );

    let mut app = grid_of(&["a", "b", "c"]);
    app.lay_out("single");
    assert_eq!(app.focused(), Some("c"));
    app.does("dismiss", "c");
    assert_eq!((app.selected(), app.focused()), (Some("a"), Some("a")));
    app.does("dismiss", "a");
    app.does("dismiss", "b");
    assert_eq!((app.selected(), app.focused()), (None, None));
}

#[test]
fn the_next_and_the_previous_session_follow_the_order_of_the_tiles_and_wrap() {
    let mut app = grid_of(&["a", "b", "c"]);
    let go = |app: &mut App, offset: i64| {
        assert_eq!(app.act(json!({"type": "step", "offset": offset})), []);
        (
            app.selected().map(str::to_owned),
            app.focused().map(str::to_owned),
        )
    };
    assert_eq!(go(&mut app, 1), (Some("a".to_owned()), None));
    assert_eq!(go(&mut app, -1), (Some("c".to_owned()), None));
    app.lay_out("single");
    assert_eq!(
        go(&mut app, -1),
        (Some("b".to_owned()), Some("b".to_owned()))
    );
    let mut empty = App::new();
    assert_eq!(go(&mut empty, 1), (None, None));
}

#[test]
fn the_key_of_a_tile_lets_it_stand_alone_and_gives_the_grid_back() {
    let mut app = grid_of(&["a", "b"]);
    app.does("focus", "a");
    assert_eq!(
        (
            app.stage()["layout"].as_str(),
            app.selected(),
            app.focused()
        ),
        (Some("single"), Some("a"), Some("a"))
    );
    app.does("focus", "b");
    assert_eq!((app.selected(), app.focused()), (Some("b"), Some("b")));
    app.does("focus", "b");
    assert_eq!(
        (
            app.stage()["layout"].as_str(),
            app.selected(),
            app.focused()
        ),
        (Some("grid"), Some("b"), None)
    );
}

#[test]
fn a_canvas_stands_beside_its_session_once_it_has_something_to_show_and_the_grid_closes_it() {
    let mut app = grid_of(&["a", "b"]);
    assert_eq!(app.act(json!({"type": "canvas", "id": "a"})), []);
    assert_eq!(
        (app.canvas(), app.selected(), app.focused()),
        (None, Some("a"), Some("a"))
    );
    app.list(&[with_canvas("a"), on_mini("b")]);
    assert_eq!(app.canvas(), Some("a"));
    assert_eq!(app.stage()["layout"], "grid");

    assert_eq!(app.act(json!({"type": "hideCanvas"})), []);
    assert_eq!((app.canvas(), app.focused()), (None, None));

    app.act(json!({"type": "canvas", "id": "b", "showsCanvas": true}));
    assert_eq!((app.canvas(), app.focused()), (Some("b"), Some("b")));
    app.list(&[with_canvas("a"), on_mini("b")]);
    assert_eq!(
        (app.canvas(), app.focused()),
        (None, None),
        "a canvas that has nothing more to show closes"
    );

    app.act(json!({"type": "canvas", "id": "a", "showsCanvas": true}));
    assert_eq!(
        app.lay_out("grid"),
        [Effect::CanvasClosed { id: "a".to_owned() }]
    );
    assert_eq!((app.canvas(), app.focused()), (None, None));
}

#[test]
fn the_canvas_goes_with_the_person_only_while_one_is_open_or_to_a_session_where_they_left_it_open()
{
    let mut app = grid_of(&["a", "b", "c", "d"]);
    app.lay_out("single");
    app.list(&[
        with_canvas("a"),
        with_canvas("b"),
        on_mini("c"),
        with_canvas("d"),
    ]);
    app.does("select", "d");
    assert_eq!(app.canvas(), None, "no canvas opens by itself");

    app.act(json!({"type": "canvas", "id": "a", "showsCanvas": true}));
    app.does("select", "b");
    assert_eq!(app.canvas(), Some("b"));
    app.does("select", "c");
    assert_eq!(app.canvas(), None);
    app.does("select", "d");
    assert_eq!(app.canvas(), None);
    app.does("select", "a");
    assert_eq!(app.canvas(), Some("a"));

    app.does("select", "c");
    app.does("dismiss", "c");
    assert_eq!(
        (app.selected(), app.canvas()),
        (Some("a"), Some("a")),
        "the session that takes the place of a minimized one shows the canvas that was left open on it"
    );
}

#[test]
fn a_pin_follows_the_restart_of_its_session_and_the_last_32_pins_are_saved() {
    let mut app = App::new();
    app.account(&Saved::default());
    app.list(&[on_mini("a"), on_mini("b")]);
    let origin = json!({"owner": "ana", "host": "mini"});
    for id in ["a", "b", "a", "gone"] {
        app.act(json!({"type": "pin", "id": id, "origin": origin}));
    }
    assert_eq!(app.stage()["pins"], json!(["b", "gone"]));
    app.list(&[on_mini("a"), again("b 2", "b"), again("gone 2", "gone")]);
    assert_eq!(app.stage()["pins"], json!(["b 2", "gone 2"]));
    assert_eq!(
        app.started_again().stage()["pins"],
        json!(["b 2", "gone 2"])
    );

    for number in 0..40 {
        app.act(json!({"type": "pin", "id": format!("pin {number}")}));
    }
    assert_eq!(app.saved.pins.len(), 32);
    assert_eq!(app.saved.pins.last().map(String::as_str), Some("pin 39"));
}

#[test]
fn the_pins_keep_the_order_that_the_person_put_them_in_and_those_not_shown_go_first() {
    let mut app = App::new();
    app.account(&Saved::default());
    for number in 0..MOST_SAVED_PINS {
        app.act(json!({"type": "pin", "id": format!("gone {number}")}));
    }
    for id in ["a", "b"] {
        app.act(json!({"type": "pin", "id": id}));
    }
    app.act(json!({"type": "arrangePins", "ids": ["b", "a", "gone", "b"]}));
    assert_eq!(app.saved.pins.len(), MOST_SAVED_PINS);
    assert_eq!(app.saved.pins[MOST_SAVED_PINS - 2..], ["b", "a"]);
}

#[test]
fn a_dropped_tile_takes_the_place_of_its_target_and_is_selected() {
    let mut app = grid_of(&["a", "b", "c"]);
    assert_eq!(
        app.act(json!({"type": "move", "id": "c", "target": "a"})),
        []
    );
    assert_eq!(
        (app.staged(), app.selected()),
        (vec!["c", "a", "b"], Some("c"))
    );
    app.act(json!({"type": "move", "id": "a", "target": "b"}));
    assert_eq!(
        (app.staged(), app.selected()),
        (vec!["c", "b", "a"], Some("a"))
    );
    app.act(json!({"type": "move", "id": "a", "target": "not on the stage"}));
    assert_eq!(app.staged(), ["c", "b", "a"]);
    assert_eq!(app.saved.terminals, ["c", "b", "a"]);
}
