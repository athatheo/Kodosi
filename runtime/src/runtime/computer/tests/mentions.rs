use super::*;
use crate::{
    chat::relay,
    projects::{Message, Snapshot},
};

fn post(position: u64, author: &str, text: &str) -> Message {
    Message {
        id: position.to_string(),
        position,
        author_id: author.to_owned(),
        author_name: author[..1].to_uppercase() + &author[1..],
        agent: None,
        terminal_id: None,
        text: text.to_owned(),
        deleted: false,
        created_at: String::new(),
    }
}

fn page(project: &str, messages: Vec<Message>) -> Snapshot {
    Snapshot {
        project_id: project.to_owned(),
        messages,
        replacements: Vec::new(),
        cleared_position: 0,
        last_message_purge_sequence: 0,
        tasks: Vec::new(),
        repositories: Vec::new(),
        sequence: 0,
        has_older: false,
        history_trimmed: false,
    }
}

proptest::proptest! {
    #[test]
    fn every_relay_is_one_visible_line_even_if_names_and_messages_are_not(
        value in "[a-zΑ-Ω一-丑\\p{Cc}\\p{Cf}\\p{Zl}\\p{Zp}]{1,100}",
    ) {
        use relay::{Mention, Place, Sender};
        let sender = Sender::Agent {
            agent: value.clone(),
            person: value.clone(),
            terminal: Some(Place { id: Uuid::now_v7(), name: value.clone(), folder: Some(value.clone()) }),
        };
        let text = format!("start{value}finish");
        let mention = Mention {
            author: "ana".into(), project: value.clone(), project_id: Uuid::nil(), from: sender.clone(),
            text: text.clone(), position: 1,
        };
        for line in [
            relay::message_line(&sender, &text),
            relay::mention_line(&[mention]).unwrap(),
        ] {
            assert!(!line.chars().any(crate::text::is_hidden));
            assert!(line.contains("start") && line.contains("finish"));
        }
    }

    #[test]
    fn stale_project_pages_and_deleted_posts_never_replay_mentions(
        pages in proptest::collection::vec((0..2usize, 0..12_u64, proptest::bool::ANY), 1..32),
    ) {
        let mut mentions = messages::Mentions::default();
        let projects = [Uuid::now_v7(), Uuid::now_v7()];
        let mut delivered = std::collections::HashSet::new();
        for project in projects {
            assert!(mentions.observe(project, &page("", Vec::new())).is_empty());
        }
        for (index, end, deleted) in pages {
            let project = projects[index];
            let shown = page("", (1..=end).map(|position| Message {
                deleted: deleted && position == end,
                ..post(position, "ana", "@Build")
            }).collect());
            let fresh = mentions.observe(project, &shown);
            let expected = shown.messages.iter().filter(|post| {
                delivered.insert((project, post.position)) && !post.deleted
            }).collect::<Vec<_>>();
            assert_eq!(fresh, expected);
        }
    }
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_working_agent_gets_the_project_message_that_names_its_terminal_unless_it_asks() {
    use crate::terminal::{ProgramState, ProgramStatus};
    let (mut runtime, storage) = registry_fixture();
    let (id, terminal, project) = shared_agent(&mut runtime, storage.path()).await;
    let snapshot = |messages: Vec<Message>| page(&project, messages);
    runtime.note_mentions(&snapshot(vec![post(1, "ana", "hello")]));
    runtime.note_mentions(&snapshot(vec![
        post(2, "ana", "@Build please print came-through"),
        Message {
            terminal_id: Some(id.to_string()),
            ..post(3, "ana", "@Build from itself")
        },
        post(4, "bo", "@Build from someone who is not a friend"),
    ]));
    assert!(
        !runtime.here.mentions.waits(),
        "a mention waits for the signed records of its author"
    );
    complete_next_job(&mut runtime).await;
    assert!(
        !runtime.here.mentions.waits(),
        "without the signed records, the agent gets nothing"
    );
    assert_eq!(
        std::mem::take(runtime.here.mentions.unchecked()).len(),
        1,
        "a check that could not start comes again"
    );

    let approve = async |runtime: &mut Runtime| {
        runtime.jobs.shutdown().await;
        let ana = (Uuid::parse_str(&project).unwrap(), "ana".to_owned());
        let check = runtime.here.mentions.running_check().unwrap();
        runtime
            .here
            .mentions
            .checked(check, &HashMap::from([(ana, Some(true))]));
        runtime.tell_mentions();
    };
    runtime.note_mentions(&snapshot(vec![post(5, "ana", "@Build before unsharing")]));
    approve(&mut runtime).await;
    assert_eq!(runtime.here.mentions.waiting(id).len(), 1);
    runtime.note_mentions(&snapshot(vec![post(
        6,
        "ana",
        "@Build checking during unsharing",
    )]));
    // Revoking only this author must retire both an approved, blocked
    // message and an outstanding check, even if the person joins again.
    for users in [vec![], vec!["ana".to_owned()]] {
        runtime.sharing_changed(SessionSharing {
            session: id,
            incarnation: terminal.incarnation_id,
            shared_with: users,
            project: Some(Uuid::parse_str(&project).unwrap()),
            project_sequence: 1,
        });
    }
    approve(&mut runtime).await;
    assert!(!runtime.here.mentions.waits());

    runtime.note_mentions(&snapshot(vec![post(
        7,
        "ana",
        "@Build checking during move",
    )]));
    let local = runtime.here.local.get_mut(&id).unwrap();
    local.set_project(
        id,
        Some(Uuid::now_v7().to_string()),
        &mut runtime.here.mentions,
    );
    local.set_project(id, Some(project.clone()), &mut runtime.here.mentions);
    approve(&mut runtime).await;
    assert!(
        !runtime.here.mentions.waits(),
        "rejoining does not revive earlier work"
    );

    runtime.note_mentions(&snapshot(vec![post(
        8,
        "ana",
        "@Build cleared while checking",
    )]));
    runtime.note_mentions(&Snapshot {
        cleared_position: 8,
        ..snapshot(Vec::new())
    });
    approve(&mut runtime).await;
    assert!(
        !runtime.here.mentions.waits(),
        "clearing the chat must retire a mention awaiting approval"
    );

    runtime.note_mentions(&snapshot(vec![post(
        9,
        "ana",
        "@Build before leaving the project",
    )]));
    approve(&mut runtime).await;
    assert_eq!(runtime.here.mentions.waiting(id).len(), 1);
    runtime.take_project_marks(&[], BTreeSet::new());
    assert!(!runtime.here.mentions.waits());
    runtime.note_mentions(&snapshot(vec![post(
        9,
        "ana",
        "@Build before leaving the project",
    )]));
    assert!(
        runtime.jobs.len() == 0,
        "rejoining does not forward history"
    );

    runtime.note_mentions(&snapshot(vec![
        post(10, "ana", "@Build deleted before approval"),
        post(11, "ana", "@Build please print came-through"),
    ]));
    runtime.note_mentions(&Snapshot {
        replacements: vec![Message {
            deleted: true,
            ..post(10, "ana", "")
        }],
        ..snapshot(Vec::new())
    });
    approve(&mut runtime).await;
    assert_eq!(runtime.here.mentions.waiting(id).len(), 1);
    assert_eq!(runtime.here.mentions.waiting(id)[0].position, 11);
    assert!(
        runtime.jobs.len() == 0,
        "an agent without a state gets nothing"
    );
    let set = |runtime: &mut Runtime, state| {
        runtime.here.local.get_mut(&id).unwrap().record.status = Some(ProgramStatus {
            state,
            kind: None,
            progress: None,
            title: None,
            message: None,
        });
    };
    set(&mut runtime, ProgramState::Blocked);
    runtime.tell_mentions();
    assert!(
        runtime.jobs.len() == 0,
        "an agent that asks a person gets nothing"
    );

    // The test entry and the underlying PTY must both be ready for messages.
    let mut record = terminal.record.subscribe();
    let working = record.wait_for(|record| {
        record
            .status
            .as_ref()
            .is_some_and(|status| status.state == ProgramState::Working)
    });
    drop(timeout(Duration::from_secs(10), working).await.unwrap());
    let mut subscription = terminal.subscribe().await.unwrap();
    set(&mut runtime, ProgramState::Working);
    runtime.tell_mentions();
    complete_next_job(&mut runtime).await;
    assert!(runtime.here.mentions.waiting(id).is_empty());
    let bytes = receive_text(&mut subscription, b"came-through").await;
    assert!(String::from_utf8_lossy(&bytes).contains("[Kodosi] Message from Ana in the project"));
    terminal.close().await.unwrap();
    drop(terminal);
}

#[tokio::test]
async fn a_mention_whose_check_gets_no_answer_waits_a_while_for_a_later_check() {
    let (mut runtime, _root) = registry_fixture();
    let unchecked = messages::Unchecked {
        terminal: Uuid::now_v7(),
        mention: relay::Mention {
            author: "ana".to_owned(),
            project: "Launch".to_owned(),
            project_id: Uuid::now_v7(),
            from: relay::Sender::Person("Ana".to_owned()),
            text: "@Build hello".to_owned(),
            position: 2,
        },
        since: Instant::now(),
    };
    runtime.here.mentions.wait_for_check(unchecked.clone());
    runtime.check_mentions();
    assert_eq!(*runtime.here.mentions.unchecked(), Vec::new());
    runtime.jobs.shutdown().await;
    let check = runtime.here.mentions.running_check().unwrap();
    runtime.here.mentions.checked(check, &HashMap::new());
    assert_eq!(
        *runtime.here.mentions.unchecked(),
        [unchecked.clone()],
        "a mention whose check gets no answer comes back for a later check"
    );
    assert!(
        runtime
            .here
            .mentions
            .start_check(unchecked.since + messages::CHECK_PATIENCE)
            .is_none(),
        "a mention waits only a while"
    );
}
