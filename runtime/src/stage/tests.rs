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
        self.act(json!({
            "type": "account",
            "terminals": saved.terminals,
            "selected": saved.selected,
            "pins": saved.pins,
            "folderOrder": saved.folder_order,
        }));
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
fn empty_canvas_opens_on_demand_and_stays_open_until_hidden_or_switched() {
    let mut app = App::new();
    app.account(&Saved::default());
    app.list(&[on_mini("a"), on_mini("b")]);
    app.show("a");
    app.show("b");

    app.act(json!({"type": "canvas", "id": "a", "showsCanvas": false}));
    assert_eq!(app.stage["canvas"].as_str(), Some("a"));

    app.list(&[on_mini("a"), on_mini("b")]);
    assert_eq!(app.stage["canvas"].as_str(), Some("a"));

    app.act(json!({"type": "select", "id": "b"}));
    assert_eq!(app.stage["canvas"].as_str(), None);

    app.act(json!({"type": "canvas", "id": "b", "showsCanvas": false}));
    assert_eq!(app.stage["canvas"].as_str(), Some("b"));
    app.act(json!({"type": "hideCanvas"}));
    assert_eq!(app.stage["canvas"].as_str(), None);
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

    let overflow: Vec<String> = (0..126).map(|i| format!("other:/{i}")).collect();
    app.act(json!({"type": "arrangeFolders", "keys": overflow}));
    app.act(json!({"type": "arrangeFolders", "keys": ["local:/fresh", "local:/a"]}));
    assert_eq!(app.saved.folder_order.len(), MOST_SAVED_FOLDERS);
    assert_eq!(&app.saved.folder_order[..2], &["local:/fresh", "local:/a"]);
}
