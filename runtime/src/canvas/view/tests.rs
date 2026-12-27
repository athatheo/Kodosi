use super::*;

#[test]
fn a_question_about_the_canvas_carries_no_terminal_control_or_hidden_character() {
    let key = "/work/plan\u{1b}[2J.md";
    let words = " round\neach\u{1b}[2J \u{202e}line\r\u{200b}";
    let asked = question("/work", key, "", words);
    assert_eq!(asked, "About plan\\u{1B}[2J.md: \"round each [2J line\" ");
    assert_eq!(
        question("/work", "browser", "", "\u{7}"),
        "About the shared browser: "
    );
    assert_eq!(
        question("/work", "screen", "", ""),
        "About the screen of this computer: "
    );
    let long = question(
        "",
        "browser",
        "https://example.com/a\nb",
        &"é ".repeat(2000),
    );
    assert!(long.starts_with("About https://example.com/a\\u{A}b: \"é é"));
    assert_eq!(long.chars().filter(|letter| *letter == 'é').count(), 300);
    assert!(!long.chars().any(crate::text::is_hidden));
}

/// Nothing covers what a person writes, nor another thing than the one that somebody draws on.
#[test]
fn marks_open_by_themselves_only_on_what_the_person_sees_and_not_over_their_writing() {
    let holds = |key: &str, at: u64, open: bool| {
        let file = |key: &str| File {
            key: key.to_owned(),
            changed: 1,
        };
        let marks = CanvasMarks {
            key: key.to_owned(),
            at,
            open,
        };
        Action::Observe {
            canvas: Some(Held {
                files: vec![file("plan"), file("bill")],
                marks: vec![marks],
                ..Held::default()
            }),
            started: None,
            connected: true,
        }
    };
    let away = |drawn: bool| Action::PutAway {
        key: "plan".to_owned(),
        drawn,
    };
    let lost = Action::Observe {
        canvas: None,
        started: None,
        connected: false,
    };
    let pick = Action::Pick {
        key: "plan".to_owned(),
    };
    let mut view = step(View::default(), pick).view;
    let mut opens = |action: Action, typing: bool| {
        let seen = step(std::mem::take(&mut view), action);
        let looked = step(seen.view, Action::Look { typing });
        view = looked.view;
        looked.marks
    };
    assert!(!opens(holds("bill", 1, true), false));
    assert!(!opens(away(true), false));
    assert!(!opens(holds("plan", 2, true), false), "it was away before");
    assert!(!opens(lost, false));
    assert!(!opens(holds("plan", 2, true), false), "it stays away");
    assert!(!opens(holds("plan", 3, false), false), "nobody is there");
    assert!(!opens(holds("plan", 3, true), true));
    assert!(opens(holds("plan", 3, true), false), "somebody began again");
    assert!(!opens(holds("bill", 1, true), false));
    assert!(!opens(away(false), false));
    assert!(opens(holds("plan", 4, true), false), "nothing was away");
}

#[test]
fn code_reveals_follow_only_an_enabled_view_and_never_replay_on_connect() {
    let observe = |code, at: Option<u64>, connected| Action::Observe {
        canvas: Some(Held {
            code,
            open: at.map(|at| CanvasOpen {
                at,
                key: CODE_PIPE.into(),
            }),
            ..Held::default()
        }),
        started: None,
        connected,
    };
    let follow = || Action::Follow {
        open: false,
        opens: true,
    };
    let waiting = step(View::default(), observe(Some(0), None, false));
    let initial = step(waiting.view, observe(Some(3), Some(3), true));
    let restored = step(initial.view, follow());
    assert!(!restored.revealed);
    assert_eq!(restored.drawn.current.as_deref(), Some(CODE_PIPE));
    let next = step(restored.view, observe(Some(4), Some(4), true));
    let visible = step(next.view, follow());
    assert!(visible.revealed);
    assert_eq!(visible.drawn.current.as_deref(), Some(CODE_PIPE));
    let disabled = step(visible.view, observe(None, Some(5), true));
    let quiet = step(disabled.view, follow());
    assert!(!quiet.revealed);
    assert!(quiet.drawn.current.is_none());
}
