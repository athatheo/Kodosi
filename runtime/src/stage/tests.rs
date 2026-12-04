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
