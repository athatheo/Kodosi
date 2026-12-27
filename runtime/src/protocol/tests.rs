use super::{Command, CommandEnvelope};
use crate::text::Language;
use serde_json::{Value, json};

const ID: &str = "11111111-1111-4111-8111-111111111111";

#[test]
fn browser_copy_requires_an_explicit_scope() {
    let mut copy = json!({"type": "browser.copy", "requestId": ID, "name": "Firefox"});
    assert!(serde_json::from_value::<Command>(copy.clone()).is_err());
    for bad in [
        Value::Null,
        json!(""),
        json!({"site":null}),
        json!({"sites":"all"}),
    ] {
        copy["scope"] = bad;
        assert!(serde_json::from_value::<Command>(copy.clone()).is_err());
    }
    for scope in [json!({"site":"example.com"}), json!("all")] {
        copy["scope"] = scope;
        let command: Command = serde_json::from_value(copy.clone()).unwrap();
        assert_eq!(serde_json::to_value(command).unwrap(), copy);
    }
}

#[test]
fn an_app_hears_why_a_name_was_refused_in_the_words_of_the_check() {
    let mut command = json!({
        "type": "project.create", "requestId": ID, "accountUserId": null, "accountEpoch": 1,
        "name": "n".repeat(129),
    });
    let refused = serde_json::from_value::<CommandEnvelope>(command.clone());
    assert!(
        refused.is_err(),
        "the door does not take a name of 129 bytes"
    );
    let words = CommandEnvelope::refusal(&command).unwrap();
    assert_eq!(
        words.in_language(Language::English),
        "This name is too long. Use a shorter one."
    );
    assert_eq!(
        words.in_language(Language::German),
        "Dieser Name ist zu lang. Verwende einen kürzeren."
    );
    command["name"] = json!("Launch week");
    assert!(CommandEnvelope::refusal(&command).is_none());
}

#[test]
fn reports_require_an_explicit_app_submission_and_only_the_selected_target() {
    let report = |target: Value, note: &str| {
        let v = json!({"type":"reports.submit","requestId":ID,"reportId":ID,"target":target,"note":note});
        let command = serde_json::from_value::<Command>(v).ok()?;
        command.validate().ok()?;
        Some(command)
    };
    for kind in ["agentReply", "dosiReply", "image", "sketch"] {
        let target = json!({"kind":kind});
        let command = report(target.clone(), "An excerpt").unwrap();
        assert!(command.only_from_the_app().is_some());
        assert!(!command.runs_on_other_computers());
        assert!(report(target.clone(), "").is_none());
        assert!(report(target, &"é".repeat(501)).is_none());
    }
    assert!(report(json!({"kind":"person","username":"someone"}), "").is_some());
    assert!(
        report(
            json!({"kind":"projectMessage","projectId":ID,"itemId":ID}),
            ""
        )
        .is_some()
    );
    assert!(report(json!({"kind":"projectMessage","itemId":ID}), "").is_none());
    assert!(
        report(
            json!({"kind":"person","username":"someone","history":"private"}),
            ""
        )
        .is_none()
    );
}
