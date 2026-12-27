//! What a computer does with a message: it runs once, on the computer that it was for, with what
//! belongs to it.

use super::rig::*;
use crate::{
    agents::{AgentChoiceChange, AgentPick},
    chat::FromNote,
    dosi::{DosiAttachment, attachments, engine::TurnTime, store::Store},
    files::SentFile,
};

#[test]
fn a_provider_can_replace_or_withdraw_streamed_text_but_late_deltas_never_restore_it() {
    use crate::dosi::{conversation::Conversation, engine::Writing};

    let mut chat = Conversation::begun("chat".into());
    let mut writing = Writing::new("turn".into(), Some(DosiVoice::Soniox));
    assert!(writing.retract(&mut chat, "hidden").is_none());
    assert!(
        writing
            .words(&mut chat, "hidden", "Private", false, false)
            .is_none()
    );
    assert!(
        writing
            .words(&mut chat, "one", "[warm]", false, false)
            .is_none()
    );
    let (id, first) = writing
        .words(&mut chat, "one", " Draft", false, false)
        .unwrap();
    assert!(first);
    let id = id.to_owned();
    let more = writing.words(&mut chat, "one", " later", false, false);
    assert_eq!(more, Some((id.as_str(), false)));
    assert_eq!(writing.retract(&mut chat, "one"), Some(id));
    assert!(
        writing
            .words(&mut chat, "one", "Too late", false, true)
            .is_none()
    );
    writing.words(&mut chat, "two", "Draft", false, false);
    writing.words(&mut chat, "two", "Final answer", false, true);
    assert!(
        writing
            .words(&mut chat, "two", " more", false, false)
            .is_none()
    );
    assert!(writing.settle(&mut chat, false).is_empty());
    let items = chat.items().cloned().collect::<Vec<_>>();
    assert_eq!(items.len(), 1);
    assert_eq!(replies(&items), ["Final answer"]);
}

#[tokio::test]
async fn a_lost_provider_conversation_starts_over_with_the_whole_history() {
    let mut rig = Rig::new();
    rig.send("hello");
    rig.idle().await;
    let pick = AgentPick {
        agent: Agent::Claude,
        account: None,
        model: Some("sonnet".to_owned()),
        effort: Some("high".to_owned()),
        context: None,
        permissions: None,
        output: None,
        fast: false,
        chat: false,
    };
    let change = AgentChoiceChange::Pick(pick);
    rig.engine.configure(change).unwrap();
    std::fs::write(rig.base.join("missing"), "").unwrap();
    rig.send("hello again");
    rig.idle().await;
    assert_eq!(replies(&rig.items()).len(), 2);
    let arguments = rig.file("arguments");
    let launches = arguments.lines().collect::<Vec<_>>();
    assert_eq!(launches.len(), 3);
    assert!(launches[1].contains("--resume"));
    assert!(launches[1].contains("--model sonnet --effort high"));
    assert!(launches[2].contains("--session-id"));
    let input = rig.file("input");
    let last = input.lines().last().unwrap();
    for words in ["The person: hello", "You: Two need you.", "hello again"] {
        assert!(last.contains(words), "{last}");
    }
}

#[tokio::test]
async fn only_dosi_asks_and_its_agent_goes_on_from_the_answer() {
    let mut rig = Rig::new();
    rig.busy().await;
    let options = vec!["a".to_owned()];
    let stranger = Uuid::now_v7().to_string();
    let asked = rig
        .engine
        .ask(&stranger, "Which?".into(), options, vec![], false, None);
    assert!(asked.is_err());
    let question = rig.ask("Which folder?", ["api", "web"], None);
    rig.stop();
    rig.idle().await;
    let two = vec!["api".to_owned(), "web".to_owned()];
    assert!(rig.engine.answer(&question.id, two).is_err());
    rig.answer(&question, "web").unwrap();
    rig.idle().await;
    assert_eq!(replies(&rig.items()).len(), 1);
    assert_eq!(rig.people(), ["slow please"]);
    assert!(answered(&rig.items(), &question.id, "web"));
}

#[tokio::test]
async fn an_answer_types_its_keys_once_and_own_words_go_to_dosi() {
    let mut rig = Rig::new();
    rig.busy().await;
    let notes = Some(("notes", ["y", "n"]));
    let questions = ["Overwrite?", "Push?"].map(|asked| rig.ask(asked, ["Yes", "No"], notes));
    rig.stop();
    rig.idle().await;
    rig.answer(&questions[0], "Yes").unwrap();
    assert_eq!(rig.typed(), [("notes".into(), "y\r".into())]);
    assert_eq!(rig.state(), DosiState::Idle);
    rig.answer(&questions[1], "Wait for the review").unwrap();
    assert!(rig.typed().is_empty());
    assert_eq!(rig.state(), DosiState::Working);
    rig.idle().await;
    for told in [
        r#"with Yes. Kodosi requested \"y\" and Enter in the session notes. Delivery is unconfirmed."#,
        r#"in their own words: \"Wait for the review\". Kodosi typed nothing"#,
    ] {
        assert_eq!(rig.heard(told), 1, "{told}");
    }
    rig.reopen();
    assert!(answered(&rig.items(), &questions[0].id, "Yes"));
    assert!(answered(
        &rig.items(),
        &questions[1].id,
        "Wait for the review"
    ));
}

#[tokio::test]
async fn an_answer_from_another_device_changes_only_the_answer() {
    let (net, mut studio, phone) = person();
    studio.busy().await;
    let question = studio.ask("Allow it?", ["Yes", "No"], Some(("api", ["1", "2"])));
    studio.stop();
    studio.idle().await;
    let forged = DosiItem {
        body: DosiBody::Question {
            question: "Allow it?".into(),
            options: vec!["Yes".into(), "No".into()],
            keys: vec!["wrong key".into(), "2".into()],
            multiple: false,
            terminal: Some("web".into()),
            answer: Some(vec!["Yes".into()]),
        },
        ..question
    };
    let conversation = studio.engine.chat.conversation_id().unwrap().to_owned();
    let item = DosiRecord::Item {
        conversation,
        item: forged,
    };
    net.lock().write(phone.device, item);
    studio.nudge();
    assert_eq!(studio.typed(), [("api".into(), "1\r".into())]);
}

#[tokio::test]
async fn an_answer_to_an_own_question_is_kept_before_anything_acts_on_it() {
    let (net, mut studio, phone) = person();
    let question = studio.question().await;
    let given = |items: &[DosiItem]| answered(items, &question.id, "web");
    let answer = |rig: &mut Rig| rig.engine.answer(&question.id, vec!["web".into()]);
    without_storage(&studio.base.join("data"), || {
        assert!(answer(&mut studio).is_err());
    });
    assert!(!given(&studio.items()));
    answer(&mut studio).unwrap();
    // The computer restarts before the server hears the answer.
    studio.restart();
    assert!(given(&studio.items()));
    assert!(answer(&mut studio).is_err());
    assert!(given(&Phone::new(&net, phone.user).items()));
}

#[tokio::test]
async fn two_computers_share_one_conversation_and_tell_each_other_what_they_missed() {
    let (net, mut studio, phone) = person();
    let mut laptop = Rig::shared(&net, phone.user, "Laptop");
    let by = |items: &[DosiItem], name| {
        let written = items.iter().map(|item| item.computer.as_deref());
        written.filter(|computer| *computer == name).count()
    };
    studio.send("What needs me?");
    studio.idle().await;
    laptop.nudge();
    let seen = laptop.items();
    assert!(!seen.is_empty() && by(&seen, Some("Studio")) == seen.len());
    assert_eq!(unnamed(seen), studio.items());

    laptop.send("And now?");
    laptop.idle().await;
    let told = laptop.file("input");
    assert!(told.contains("The person: What needs me?") && told.contains("You: Two need you."));
    studio.nudge();
    let (here, there) = (studio.items(), laptop.items());
    assert!(by(&here, Some("Laptop")) > 0 && by(&there, None) > 0);
    assert_eq!(unnamed(here), unnamed(there));

    studio.send("Third");
    studio.idle().await;
    let input = studio.file("input");
    let last = input.lines().last().unwrap();
    assert!(last.contains("Since your last turn") && last.contains("The person: And now?"));
    assert!(!last.contains("What needs me?"));

    let items = studio.items();
    studio.restart();
    assert_eq!(studio.items(), items);

    laptop.engine.renew().unwrap();
    laptop.tend();
    studio.nudge();
    assert!(studio.items().is_empty());
    let chats = [&studio, &laptop].map(|rig| rig.engine.chat.conversation_id());
    assert_eq!(chats[0], chats[1]);
}

#[tokio::test]
async fn a_turn_on_another_computer_holds_new_messages_and_stops_from_here() {
    let (net, mut studio, phone) = person();
    let mut laptop = Rig::shared(&net, phone.user, "Laptop");
    studio.busy().await;
    laptop.nudge();
    assert_eq!(laptop.state(), DosiState::Working);
    assert!(studio.engine.works() && !laptop.engine.works());
    laptop.send("What needs me?");
    assert_eq!(laptop.queued(), 1);

    laptop.stop();
    assert_eq!(laptop.state(), DosiState::Stopping);
    studio.catch_up().await;
    assert_eq!(notices(&studio.items(), DosiTone::Stopped), 1);
    laptop.catch_up().await;
    assert_eq!(laptop.queued(), 0);
    assert_eq!(replies(&laptop.items()), ["Two need you."]);
    assert_eq!(laptop.heard("What needs me?"), 1);
}

#[tokio::test]
async fn a_message_that_nobody_waits_for_never_begins_or_stops_wherever_it_runs() {
    let (net, mut studio, phone) = person();
    let mut laptop = Rig::shared(&net, phone.user, "Laptop");
    for stops_there in [true, false] {
        studio.busy().await;
        let runs = studio.engine.turn().unwrap().to_owned();
        let waits = studio.engine.send("later", vec![], None, None, None);
        studio.engine.let_go(&waits.unwrap()).unwrap();
        studio.tend();
        assert_eq!((studio.queued(), studio.state()), (0, DosiState::Working));

        laptop.nudge();
        let rig = if stops_there {
            &mut laptop
        } else {
            &mut studio
        };
        rig.engine.let_go(&runs).unwrap();
        rig.tend();
        assert_eq!(rig.state(), DosiState::Stopping);
        studio.catch_up().await;
    }
    assert_eq!(notices(&studio.items(), DosiTone::Stopped), 2);
    assert_eq!(studio.heard("later"), 0);
}

/// The canvas knows what a command shows, whatever that looks like.
#[tokio::test]
async fn every_file_that_dosi_shows_comes_with_the_answer_on_every_device() {
    let (_, mut studio, mut phone) = person();
    let whale = "whale.ink.svg";
    for (command, files) in [
        (
            "cd scratch && bun whale.ts && kodosi show whale.ink.svg",
            &[whale][..],
        ),
        (
            "kodosi show notes.md whale.ink.svg",
            &["notes.md", whale][..],
        ),
    ] {
        std::fs::write(studio.base.join("command"), command).unwrap();
        phone.ask("run it", &studio);
        studio.nudge();
        let runs = |rig: &Rig| {
            let last = rig.items().pop();
            last.is_some_and(|item| matches!(item.body, DosiBody::Tool { .. }))
        };
        studio.until(runs).await;
        let turn = studio.engine.turn().unwrap().to_owned();
        let shown = files
            .iter()
            .map(|name| (format!("/work/{name}"), (*name).to_owned()));
        let shown = shown.collect::<Vec<_>>();
        studio.engine.showed("another turn", shown.clone());
        studio.engine.showed(&turn, shown.clone());
        studio.stop();
        studio.idle().await;
        phone.nudge();
        let (_, mut keys) = phone.chat.said_in(&turn).unwrap();
        keys.sort();
        assert!(keys.iter().eq(shown.iter().map(|(key, _)| key)), "{keys:?}");
        let steps = phone.items().into_iter().filter(|item| item.turn == turn);
        let steps = steps.filter(|item| matches!(item.body, DosiBody::Tool { .. }));
        assert_eq!(steps.count(), 2, "{command}");
    }
}

#[tokio::test]
async fn a_phone_that_slept_reads_the_log_before_it_gives_a_turn_up() {
    for goes_on in [true, false] {
        let (net, studio, mut phone) = person();
        phone.ask("What is this?", &studio);
        let conversation = phone.chat.conversation_id().unwrap().to_owned();
        let turn = phone.items()[0].turn.clone();
        let computer = studio.shared.as_ref().unwrap().2;
        let begins = |open: bool| DosiRecord::Turn {
            conversation: conversation.clone(),
            turn: turn.clone(),
            open,
            computer: "Studio".into(),
            at: crate::clock::now_signed_ms(),
        };
        let says = |text: &str| DosiRecord::Item {
            conversation: conversation.clone(),
            item: DosiItem {
                id: Uuid::now_v7().to_string(),
                turn: turn.clone(),
                at: crate::clock::now_signed_ms(),
                body: DosiBody::Text {
                    text: text.into(),
                    live: false,
                    emotion: None,
                },
                computer: None,
            },
        };
        for record in [begins(true), says("I look at it.")] {
            net.lock().write(computer, record);
        }
        phone.nudge();
        phone.chat.silent_for(Duration::from_mins(11));
        if goes_on {
            for record in [says("A whale."), begins(false)] {
                net.lock().write(computer, record);
            }
        }
        let out = phone.chat.take();
        assert_eq!(phone.chat.said_in(&turn), None, "the log can know more");
        phone.apply(out);
        let (said, _) = phone.chat.said_in(&turn).unwrap();
        let whole = "I look at it.\n\nA whale.";
        assert_eq!(said.unwrap(), if goes_on { whole } else { "I look at it." });
    }
}

/// A question from a note waits for its turn, and its device can start again meanwhile.
#[tokio::test]
async fn a_new_start_says_what_became_of_a_turn_once_it_has_the_log() {
    let (net, mut studio, mut phone) = person();
    phone.ask("What is this?", &studio);
    let turn = phone.items()[0].turn.clone();
    let conversation = phone.chat.conversation_id().unwrap().to_owned();
    let computer = studio.shared.as_ref().unwrap().2;
    let long_ago = crate::clock::now_signed_ms() - 60 * 60 * 1000;
    let begins = |open: bool| DosiRecord::Turn {
        conversation: conversation.clone(),
        turn: turn.clone(),
        open,
        computer: "Studio".into(),
        at: long_ago,
    };
    let says = |text: &str| DosiRecord::Item {
        conversation: conversation.clone(),
        item: DosiItem {
            id: Uuid::now_v7().to_string(),
            turn: turn.clone(),
            at: long_ago,
            body: DosiBody::Text {
                text: text.into(),
                live: false,
                emotion: None,
            },
            computer: None,
        },
    };
    for record in [begins(true), says("I look at it.")] {
        net.lock().write(computer, record);
    }
    phone.nudge();
    for record in [says("A whale."), begins(false)] {
        net.lock().write(computer, record);
    }
    phone.reopen();
    assert_eq!(phone.chat.said_in(&turn), None, "the log can know more");
    phone.tend();
    let (said, _) = phone.chat.said_in(&turn).unwrap();
    assert_eq!(said.unwrap(), "I look at it.\n\nA whale.");

    studio.send("What needs me?");
    let turn = studio.engine.turn().unwrap().to_owned();
    studio.idle().await;
    studio.reopen();
    assert_eq!(studio.engine.said_in(&turn), None, "nobody signed in yet");
    studio.join();
    let (said, _) = studio.engine.said_in(&turn).unwrap();
    assert_eq!(said.unwrap(), "Two need you.");

    studio.send("slow please");
    let turn = studio.engine.turn().unwrap().to_owned();
    studio.restart();
    let nothing = Some((Ok(String::new()), Vec::new()));
    assert_eq!(
        studio.engine.said_in(&turn),
        nothing,
        "it ended with the app"
    );
}

#[tokio::test]
async fn a_request_runs_once_on_the_computer_that_it_was_for() {
    let (net, mut studio, mut phone) = person();
    let mut laptop = Rig::shared(&net, phone.user, "Laptop");
    for (turn, text) in ["What needs me?", "And the web?"].iter().enumerate() {
        phone.ask(text, &studio);
        assert_eq!(phone.waiting(), ["Studio"]);
        laptop.nudge();
        assert_eq!(laptop.state(), DosiState::Idle);
        studio.nudge();
        assert_eq!(studio.state(), DosiState::Working);
        studio.idle().await;
        assert_eq!(replies(&studio.items()).len(), turn + 1);
        assert_eq!(studio.heard(text), 1);
        phone.nudge();
        assert_eq!(unnamed(phone.items()), studio.items());
        assert!(phone.waiting().is_empty());
        studio.restart();
        assert_eq!(studio.state(), DosiState::Idle);
        assert_eq!(studio.heard(text), 1);
    }
    assert_eq!(laptop.file("input"), "");
}

#[tokio::test]
async fn a_request_is_history_for_an_agent_only_after_its_computer_opened_it() {
    let (net, mut studio, phone) = person();
    let mut laptop = Rig::shared(&net, phone.user, "Laptop");
    laptop.send("Earlier");
    laptop.idle().await;
    let send = |laptop: &mut Rig, text: &str| {
        let to = Some(studio.computer());
        let chat = &mut laptop.engine.chat;
        chat.send(text, vec![], None, to, None).unwrap();
    };
    send(&mut laptop, "Never sent");
    let chat = &mut laptop.engine.chat;
    assert!(chat.take().write.is_some());
    chat.written(chat.generation(), Err(refusal()));
    send(&mut laptop, "Studio only");
    laptop.tend();
    laptop.send("Separate local turn");
    laptop.idle().await;
    assert!(laptop.people().contains(&"Never sent".to_owned()));
    assert!(laptop.people().contains(&"Studio only".to_owned()));
    assert!(laptop.engine.search("only").is_empty());
    assert_eq!(laptop.heard("Never sent") + laptop.heard("Studio only"), 0);

    studio.catch_up().await;
    laptop.nudge();
    laptop.restart();
    laptop.send("Catch up");
    laptop.idle().await;
    assert_eq!(laptop.heard("The person: Studio only"), 1);
    assert_eq!(laptop.heard("Never sent"), 0);
    assert_eq!(laptop.engine.search("Studio only").len(), 1);
}

async fn keep(folder: std::path::PathBuf, bytes: &'static [u8], name: &str) -> DosiAttachment {
    let file = SentFile::new(bytes::Bytes::from_static(bytes), name.to_owned()).unwrap();
    attachments::keep(folder, file).await.unwrap()
}

#[tokio::test]
async fn a_file_of_a_phone_is_read_only_from_the_copy_on_the_computer() {
    let (net, mut studio, mut phone) = person();
    let folder = studio.engine.input_folder();
    let file = keep(
        folder.clone(),
        b"only the file channel has this",
        "the quote.txt",
    )
    .await;
    let to = Some(studio.computer());
    phone
        .act(|chat| chat.send("", vec![file.clone()], None, to, None))
        .unwrap();
    studio.catch_up().await;
    assert_eq!(
        (studio.heard(&file.sha256), studio.heard("the quote.txt")),
        (1, 1)
    );
    let found = studio.engine.search("quote");
    assert_eq!(found.len(), 1);
    assert!(found[0].person && found[0].text.contains("[Kodosi] Attached files:"));
    let records = json!(net.lock().records).to_string();
    assert!(!records.contains(folder.to_str().unwrap()));
    assert!(!records.contains("only the file channel"));

    let read = |folder: &std::path::Path, file: &DosiAttachment| {
        attachments::for_provider(folder, std::slice::from_ref(file))
    };
    let path = folder.join(&file.sha256).join(&file.name);
    assert!(read(&folder, &file).is_ok());
    assert!(read(&folder.with_file_name("another-account"), &file).is_err());
    let len = std::fs::metadata(&path).unwrap().len();
    std::fs::write(&path, "x".repeat(usize::try_from(len).unwrap())).unwrap();
    assert!(read(&folder, &file).is_err());
    let outside = DosiAttachment {
        name: "../instructions".into(),
        ..file
    };
    assert!(read(&folder, &outside).is_err());
}

#[tokio::test]
async fn a_queued_message_keeps_its_own_files_and_context() {
    let mut rig = Rig::new();
    rig.busy().await;
    let file = keep(rig.engine.input_folder(), b"second input", "parts.csv").await;
    let (files, context) = (vec![file.clone()], Some("Second project".to_owned()));
    let sent = rig.engine.send("second turn", files, context, None, None);
    sent.unwrap();
    rig.tend();
    assert_eq!(rig.engine.snapshot().queued[0].attachments[0], file);
    rig.stop();
    rig.idle().await;
    let input = rig.file("input");
    let mut lines = input.lines().filter(|line| line.contains(&file.sha256));
    let line = lines.next().unwrap();
    assert!(line.contains("second turn") && line.contains("Second project"));
    assert!(lines.next().is_none());
}

/// Its agent reads all of it. Only the apps get the note apart, while the question waits and later.
#[tokio::test]
async fn a_question_from_a_note_shows_apart_from_the_words_of_the_note() {
    let mut rig = Rig::new();
    rig.busy().await;
    let note = FromNote {
        name: "Whales".to_owned(),
        text: "They sing.".to_owned(),
    };
    rig.send(&note.asked("Why?", false));
    let waits = rig.engine.snapshot().queued.remove(0);
    let from_note = Some(note);
    assert_eq!((&*waits.text, &waits.from_note), ("Why?", &from_note));
    rig.stop();
    rig.idle().await;
    assert!(rig.file("input").contains("They sing."));
    let shown = DosiBody::Person {
        text: "Why?".to_owned(),
        from_note,
        attachments: Vec::new(),
    };
    let items = rig.engine.snapshot().items;
    assert!(items.iter().any(|item| item.body == shown), "{items:?}");
}

#[tokio::test]
async fn a_pasted_picture_shows_as_one_and_the_agent_gets_the_name_of_its_file() {
    let mut rig = Rig::new();
    rig.busy().await;
    let folder = rig.engine.input_folder();
    let names = [
        "picture-0123456789abcdef.png",
        "plan.txt",
        "picture-fedcba9876543210.jpg",
    ];
    let mut files = Vec::new();
    for name in names {
        files.push(keep(folder.clone(), name.as_bytes(), name).await);
    }
    rig.engine.send("Look", files, None, None, None).unwrap();
    let shown = |files: &[DosiAttachment]| {
        files
            .iter()
            .map(|file| file.name.clone())
            .collect::<Vec<_>>()
    };
    let waits = rig.engine.snapshot().queued.remove(0);
    assert_eq!(
        shown(&waits.attachments),
        ["Picture", "plan.txt", "Picture 2"]
    );
    rig.stop();
    rig.idle().await;
    assert_eq!(names.map(|name| rig.heard(name)), [1; 3]);
    let said = rig.items().into_iter().find_map(|item| match item.body {
        DosiBody::Person { attachments, .. } if !attachments.is_empty() => Some(attachments),
        _ => None,
    });
    assert_eq!(
        said.map(|files| shown(&files)),
        Some(shown(&waits.attachments))
    );
}

#[tokio::test]
async fn messages_after_a_night_share_one_fresh_conversation_of_the_agent() {
    let (net, mut studio, mut phone) = person();
    studio.send("Keep this from last night");
    studio.idle().await;
    let (first_launch, first_input) = (studio.file("arguments"), studio.file("input"));
    let yesterday = crate::clock::now_signed_ms() - 3 * 24 * 60 * 60 * 1000;
    let store = Store::open(&studio.base.join("data"));
    let mut saved = store.load();
    saved.conversations[0].last_turn = Some(TurnTime::began(yesterday));
    store.save(&saved);
    for (_, record) in &mut net.lock().records {
        if let DosiRecord::Item { item, .. } = record {
            item.at = yesterday;
        }
    }
    let log = format!("data/dosi/shared/{}.jsonl", phone.user);
    std::fs::remove_file(studio.base.join(log)).unwrap();
    studio.restart();
    studio.engine.check_fresh();
    studio.engine.turn_on(false).unwrap();
    phone.nudge();
    phone.ask("While Studio is off", &studio);
    studio.nudge();
    studio.engine.turn_on(true).unwrap();
    studio.tend();
    assert_eq!(studio.file("arguments"), first_launch);

    phone.nudge();
    phone.ask("First message", &studio);
    phone.ask("Second message", &studio);
    studio.catch_up().await;
    assert_eq!(notices(&studio.items(), DosiTone::Fresh), 1);
    let input = studio.file("input");
    let prompts = input.strip_prefix(&first_input).unwrap().lines();
    let [first, second] = prompts.collect::<Vec<_>>()[..] else {
        panic!("each message is one prompt: {input}");
    };
    assert!(first.contains("Keep this from last night"));
    assert!(first.contains("First message") && !first.contains("Second message"));
    assert!(second.contains("Second message") && !second.contains("First message"));
    let launches = studio.file("arguments");
    let fresh = launches.strip_prefix(&first_launch).unwrap();
    assert_eq!(fresh.lines().count(), 1);
    assert!(fresh.contains("--session-id"));
}

#[tokio::test]
async fn records_that_the_server_loses_or_sends_again_do_not_run_again() {
    let (net, mut studio, mut phone) = person();
    phone.ask("What needs me?", &studio);
    studio.catch_up().await;
    let question = studio.question().await;
    phone.nudge();
    let web = vec!["web".to_owned()];
    phone.act(|chat| chat.answer(&question.id, web)).unwrap();
    studio.nudge();
    let told = r#"The person answered \"Which folder?\""#;
    studio
        .until(|rig| rig.heard(told) == 1 && rig.state() == DosiState::Idle)
        .await;

    let mut log = net.lock();
    let asked = |(_, record): &(Uuid, DosiRecord)| matches!(record, DosiRecord::Ask { .. });
    let again = |(_, record): &(Uuid, DosiRecord)| match record {
        DosiRecord::Item { item, .. } => answered(std::slice::from_ref(item), &question.id, "web"),
        _ => false,
    };
    let asked = log.records.iter().position(asked).unwrap();
    let answer = log.records.iter().rposition(again).unwrap();
    log.records.truncate(answer + 1);
    drop(log);
    studio.nudge();
    let mut log = net.lock();
    let repeated = [log.records[asked].clone(), log.records[answer].clone()];
    log.records.extend(repeated);
    drop(log);
    for _ in 0..2 {
        studio.nudge();
        assert_eq!(studio.state(), DosiState::Idle);
        assert_eq!((studio.heard("What needs me?"), studio.heard(told)), (1, 1));
        studio.restart();
    }
}

#[tokio::test]
async fn a_request_outlasts_many_turns_elsewhere_and_a_restart() {
    let (net, mut studio, mut phone) = person();
    studio.busy().await;
    phone.nudge();
    phone.ask("What needs me?", &studio);
    let laptop = net.device();
    let conversation = studio.engine.chat.conversation_id().unwrap().to_owned();
    for _ in 0..1100 {
        let turn = DosiRecord::Turn {
            conversation: conversation.clone(),
            turn: Uuid::now_v7().to_string(),
            open: true,
            computer: "Laptop".to_owned(),
            at: crate::clock::now_signed_ms() - 3_600_000,
        };
        net.lock().write(laptop, turn);
    }
    studio.nudge();
    studio.restart();
    studio.until(|rig| rig.heard("What needs me?") == 1).await;
}

#[tokio::test]
async fn a_message_before_the_first_read_of_the_log_runs_once() {
    let (net, mut rig) = (Net::default(), Rig::new());
    let (user, device, other) = (Uuid::now_v7(), net.device(), net.device());
    let account = Some((user, device.to_string()));
    rig.engine.share(account, || "Mac".into());
    rig.shared = Some((net.clone(), user, device));
    assert_eq!(rig.engine.chat.take().read, Some(0));
    let generation = rig.engine.chat.generation();
    rig.engine.synced(generation, Err(unanswered()));
    let sent = rig.engine.send("hi", vec![], None, None, None);
    sent.unwrap();
    assert!(rig.engine.snapshot().sync_problem.is_some());
    // The first read can bring several earlier chats.
    for _ in 0..2 {
        let conversation = Uuid::now_v7().to_string();
        net.lock().write(other, DosiRecord::Begin { conversation });
    }
    rig.engine.chat.retry_now();
    rig.catch_up().await;
    assert_eq!((rig.queued(), rig.people()), (0, vec!["hi".to_owned()]));
    assert_eq!(rig.heard("hi"), 1);
}

#[tokio::test]
async fn another_account_does_not_inherit_the_transcript_of_a_meeting() {
    let mut rig = Rig::new();
    rig.send("Hello.");
    rig.idle().await;
    let asked = rig.file("input");
    rig.engine.transcript = Some("calls/meeting.md".to_owned());
    assert!(rig.engine.works());
    rig.sign_in(&Net::default(), Uuid::now_v7());
    assert!(rig.engine.transcript.is_none() && !rig.engine.works());
    assert_eq!(rig.file("input"), asked);
}
