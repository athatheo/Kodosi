use serde_json::{Value, json};

use super::*;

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

    fn act(&mut self, action: Value) -> Vec<Effect> {
        let stage = serde_json::from_value(self.stage.clone()).unwrap();
        let step = step(stage, serde_json::from_value(action).unwrap());
        self.stage = serde_json::to_value(&step.stage).unwrap();
        self.saved = step.saved;
        step.effects
    }

    fn account(&mut self, saved: &Saved) {
        let mut action = json!(saved);
        action["type"] = json!("account");
        self.act(action);
    }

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
}

fn on_mini(id: &str) -> Value {
    json!({"id": id, "owner": "ana", "host": "mini"})
}

fn again(id: &str, before: &str) -> Value {
    json!({"id": id, "owner": "ana", "host": "mini", "restoredFrom": before})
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
fn restarting_restores_the_selected_sessions_canvas_before_its_contents_arrive() {
    for layout in ["single", "grid"] {
        let mut app = App::new();
        app.account(&Saved::default());
        app.act(json!({"type": "layout", "layout": layout}));
        app.list(&[on_mini("other"), on_mini("work")]);
        app.show("other");
        app.show("work");
        app.act(json!({"type": "canvas", "id": "work", "showsCanvas": true}));

        let mut restarted = App::new();
        restarted.act(json!({"type": "layout", "layout": layout}));
        restarted.account(&app.saved);
        restarted.list(&[on_mini("other")]);
        assert!(restarted.stage["canvas"].is_null());

        let mut work = again("work 2", "work");
        work["local"] = json!(true);
        restarted.list(&[on_mini("other"), work.clone()]);
        assert_eq!(restarted.selected(), Some("work 2"));
        assert_eq!(restarted.stage["canvas"], "work 2");
        assert_eq!(restarted.stage["focused"], "work 2");
        work["showsCanvas"] = json!(true);
        restarted.list(&[on_mini("other"), work.clone()]);
        assert_eq!(restarted.stage["canvas"], "work 2");

        restarted.act(json!({"type": "hideCanvas"}));
        let mut closed = App::new();
        closed.account(&restarted.saved);
        closed.list(&[work]);
        assert!(closed.stage["canvas"].is_null());
    }
}

#[test]
fn an_open_canvas_follows_its_restarted_host_unless_another_session_was_chosen() {
    for switch_away in [false, true] {
        let mut app = App::new();
        app.list(&[on_mini("work"), on_mini("other")]);
        app.show("other");
        app.show("work");
        app.does("canvas", "work");
        app.list(&[on_mini("other")]);
        if switch_away {
            app.does("select", "other");
        }
        app.list(&[on_mini("other"), again("work 2", "work")]);
        assert_eq!(
            app.stage["canvas"].as_str(),
            (!switch_away).then_some("work 2")
        );
    }
}

#[test]
fn restarting_the_app_while_the_host_is_away_keeps_the_open_canvas() {
    let mut app = App::new();
    app.show("work");
    app.show("other");
    app.does("canvas", "work");
    app.list(&[on_mini("other")]);
    assert_eq!(app.selected(), Some("other"));

    let mut restarted = App::new();
    restarted.account(&app.saved);
    let mut work = again("work 2", "work");
    work["local"] = json!(true);
    restarted.list(&[on_mini("other"), work]);
    assert_eq!(restarted.staged(), ["work 2", "other"]);
    assert_eq!(restarted.stage["canvas"], "work 2");
}

#[test]
fn a_remote_canvas_and_pin_survive_both_restarts_only_on_the_same_host() {
    for away in [false, true] {
        let mut app = App::new();
        app.list(&[on_mini("work"), on_mini("other")]);
        app.show("work");
        app.show("other");
        app.does("canvas", "work");
        app.act(json!({"type":"pin","id":"work","origin":{"owner":"ana","host":"mini"}}));
        if away {
            app.list(&[on_mini("other")]);
        }
        let mut restarted = App::new();
        restarted.account(&app.saved);
        let mut wrong_owner = again("someone else", "work");
        wrong_owner["owner"] = json!("bob");
        let mut wrong_host = again("elsewhere", "work");
        wrong_host["host"] = json!("air");
        let mut listed = vec![on_mini("other"), wrong_owner, wrong_host];
        restarted.list(&listed);
        assert_eq!(restarted.staged(), ["other"]);
        assert!(restarted.stage["canvas"].is_null());
        assert_eq!(restarted.saved.pins, ["work"]);

        let mut returned = App::new();
        returned.account(&restarted.saved);
        listed.push(again("work 2", "work"));
        returned.list(&listed);
        assert_eq!(returned.staged(), ["work 2", "other"]);
        assert_eq!(returned.stage["canvas"], "work 2");
        assert_eq!(returned.saved.pins, ["work 2"]);
    }
}

#[test]
fn a_remote_replacement_cannot_steal_focus_after_a_choice_or_account_change() {
    let mut app = App::new();
    app.show("other");
    app.show("work");
    app.does("canvas", "work");
    let mut restarted = App::new();
    restarted.account(&app.saved);
    restarted.list(&[on_mini("other")]);
    restarted.does("select", "other");
    restarted.list(&[on_mini("other"), again("work 2", "work")]);
    assert_eq!(restarted.staged(), ["other", "work 2"]);
    assert_eq!(restarted.selected(), Some("other"));
    assert!(restarted.stage["canvas"].is_null());

    restarted.account(&Saved::default());
    restarted.list(&[again("work 3", "work 2")]);
    assert!(restarted.staged().is_empty());
    assert!(restarted.stage["canvas"].is_null());
}

#[test]
fn a_restart_needs_a_complete_remote_identity_and_respects_hidden_sessions() {
    for missing in ["owner", "host"] {
        for value in [Value::Null, json!("")] {
            let mut app = App::new();
            let mut session = on_mini("work");
            session[missing] = value.clone();
            app.act(json!({"type":"show","id":"work","origin":session}));
            app.does("canvas", "work");
            assert!(app.saved.origins.is_empty());

            let mut restarted = App::new();
            restarted.account(&app.saved);
            let mut next = again("next", "work");
            next[missing] = value;
            assert!(restarted.list(&[next]).is_empty());
            assert!(restarted.stage["canvas"].is_null());
        }
    }

    let mut app = App::new();
    app.show("work");
    app.does("canvas", "work");
    let mut restarted = App::new();
    restarted.account(&app.saved);
    let mut hidden = again("next", "work");
    hidden["hidden"] = json!(true);
    assert!(restarted.list(&[hidden]).is_empty());
    assert!(restarted.saved.terminals.is_empty());
    assert!(restarted.saved.origins.is_empty());
    assert!(restarted.stage["canvas"].is_null());
}

#[test]
fn pin_and_canvas_follow_the_same_replacement_until_the_last_reference_is_gone() {
    let mut app = App::new();
    app.show("work");
    app.does("pin", "work");
    app.does("canvas", "work");
    app.act(json!({"type": "unreads", "ids": ["work"]}));
    app.list(&[on_mini("work"), again("next", "work")]);
    assert_eq!(app.stage["unreads"], json!(["work"]));
    assert_eq!(app.stage["canvas"], "next");
    assert_eq!(app.saved.pins, ["next"]);
    assert_eq!(app.saved.origins.len(), 1);

    let mut restarted = App::new();
    restarted.account(&app.saved);
    restarted.list(&[again("third", "next")]);
    assert_eq!(restarted.stage["canvas"], "third");
    assert_eq!(restarted.saved.pins, ["third"]);
    restarted.does("dismiss", "third");
    assert!(restarted.saved.origins.contains_key("third"));
    restarted.does("pin", "third");
    assert!(restarted.saved.origins.is_empty());
    assert_eq!(restarted.stage["origins"], json!({}));
}

#[test]
fn a_previous_canvas_cannot_take_over_after_the_new_selection_also_restarts() {
    let mut app = App::new();
    app.show("work");
    app.show("other");
    app.does("canvas", "work");
    app.list(&[on_mini("other")]);
    app.does("select", "other");
    app.list(&[]);
    app.list(&[again("work 2", "work")]);
    assert!(app.stage["canvas"].is_null());
    app.list(&[again("work 2", "work"), again("other 2", "other")]);
    assert_eq!(app.selected(), Some("other 2"));
    assert!(app.stage["canvas"].is_null());
}

#[test]
fn the_unread_section_keeps_the_open_row_without_changing_saved_pins() {
    let mut app = App::new();
    app.show("other");
    app.does("pin", "before");
    app.does("pin", "work");
    app.does("pin", "last");
    let unread = json!({"type": "unreads", "ids": ["work", "shared"]});
    let read = json!({"type": "unreads", "ids": ["shared"]});
    app.act(unread.clone());
    app.act(json!({"type": "arrangePins", "ids": ["last", "before"]}));
    assert_eq!(app.saved.pins, ["last", "work", "before"]);
    app.show("work");
    let saved = app.saved.clone();
    app.act(read.clone());
    app.does("select", "work");
    app.act(read.clone());
    assert_eq!(app.stage["unreads"], json!(["shared", "work"]));
    assert_eq!(app.saved, saved);
    app.act(json!({"type": "step", "offset": -1}));
    assert_eq!(app.selected(), Some("other"));
    assert_eq!(app.stage["unreads"], json!(["shared"]));
    assert_eq!(app.saved.pins, ["last", "work", "before"]);
    app.does("select", "work");
    app.act(unread.clone());
    app.act(read);
    assert_eq!(app.stage["unreads"], json!(["shared"]));
    app.act(unread.clone());
    app.act(json!({"type": "unreads", "ids": ["shared"], "viewing": "work"}));
    app.act(unread);
    app.does("select", "other");
    assert_eq!(app.stage["unreads"], json!(["shared", "work"]));
    app.act(json!({"type": "unreads"}));
    assert_eq!(app.stage["unreads"], json!([]));
}

#[test]
fn arranging_visible_pins_keeps_them_in_the_saved_list() {
    let mut app = App::new();
    app.does("pin", "first");
    for i in 1..MOST_SAVED_PINS {
        app.does("pin", &format!("closed {i}"));
    }
    app.does("pin", "last");
    app.act(json!({"type": "arrangePins", "ids": ["last", "first"]}));
    assert!(app.saved.pins.ends_with(&["last".into(), "first".into()]));
}

#[test]
fn folder_arrangement_preserves_other_computers_and_persists_across_reload() {
    let mut app = App::new();
    app.account(&Saved::default());
    app.act(json!({"type": "arrangeFolders", "keys": ["local:/b", "local:/a"]}));
    app.act(json!({"type": "arrangeFolders", "keys": ["mini:/z", "mini:/y"]}));
    app.act(json!({"type": "arrangeFolders", "keys": ["local:/a", "local:/b"]}));
    assert_eq!(
        app.saved.folder_order,
        vec!["local:/a", "local:/b", "mini:/z", "mini:/y"]
    );

    let saved = app.saved.clone();
    let mut reloaded = App::new();
    reloaded.account(&saved);
    assert_eq!(reloaded.saved.folder_order, saved.folder_order);
    reloaded.act(json!({"type": "arrangeFolders", "keys": ["local:/a", "local:/b", "local:/c"]}));
    reloaded.act(json!({"type": "arrangeFolders", "keys": ["local:/c", "local:/a"]}));
    assert_eq!(
        &reloaded.saved.folder_order[..3],
        &["local:/c", "local:/b", "local:/a"]
    );

    let overflow: Vec<String> = (0..126).map(|i| format!("other:/{i}")).collect();
    app.act(json!({"type": "arrangeFolders", "keys": overflow}));
    app.act(json!({"type": "arrangeFolders", "keys": ["local:/fresh", "local:/a"]}));
    assert_eq!(app.saved.folder_order.len(), MOST_SAVED_FOLDERS);
    assert_eq!(&app.saved.folder_order[..2], &["local:/fresh", "local:/a"]);
}
