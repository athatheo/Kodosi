use super::*;

fn know_friends(runtime: &mut Runtime, friends: &[(&str, &str, &str)]) {
    let friends = friends
        .iter()
        .map(|(id, handle, name)| {
            json!({"userId":id,"handle":handle,"displayName":name,
            "verified":true,"identityState":"fixed","inviteNeeded":false})
        })
        .collect::<Vec<_>>();
    runtime.cached_events.insert(
        "friends.snapshot".to_owned(),
        json!({"type":"friends.snapshot","friends":friends,"incoming":[],"outgoing":[],"blocked":[]}),
    );
}

fn signed(friends: &[(&str, &str)]) -> sharing::Friends {
    let mut list = crate::identity::friends::FriendList::new("owner");
    for (user, handle) in friends {
        list.friends.insert(
            (*user).to_owned(),
            crate::identity::friends::Friend {
                handle: (*handle).to_owned(),
                root: None,
                verified: false,
            },
        );
    }
    sharing::Friends {
        list,
        changed: BTreeSet::new(),
    }
}

fn share(terminal: &RemoteSession, users: &[&str]) -> Command {
    Command::ShareSession {
        request_id: Uuid::now_v7().to_string(),
        session_id: terminal.id.to_string(),
        expected_runtime_incarnation_id: terminal.incarnation_id.to_string(),
        user_ids: users.iter().map(|user| (*user).to_owned()).collect(),
        expected_user_ids: Some(terminal.shared_with.clone()),
    }
}

fn allow(approval: &Value, allow: bool) -> Command {
    Command::AnswerSharing {
        request_id: Uuid::now_v7().to_string(),
        approval_id: approval["approvalId"].as_str().unwrap().to_owned(),
        allow,
    }
}

fn question(runtime: &Runtime, facts: &sharing::Facts, command: &Command) -> Option<[String; 4]> {
    let sharing::Gate::Ask(question) = runtime.gate(command, Origin::Command, facts).unwrap()
    else {
        return None;
    };
    let fields = [
        question.title,
        question.message,
        question.consent,
        question.confirm,
    ]
    .map(|text| text.in_language(crate::text::Language::English));
    assert!(
        fields.iter().all(|field| !field.trim().is_empty()),
        "{command:?}"
    );
    assert!(fields[1].contains("full control"), "{fields:?}");
    Some(fields)
}

fn includes(words: &str, facts: &[&str]) {
    for fact in facts {
        assert!(words.contains(fact), "{fact:?} missing from {words:?}");
    }
}

fn attach(terminal: &RemoteSession, project: Uuid) -> Command {
    Command::AttachSession {
        request_id: Uuid::now_v7().to_string(),
        session_id: terminal.id.to_string(),
        expected_runtime_incarnation_id: terminal.incarnation_id.to_string(),
        project_id: Some(project.to_string()),
    }
}

fn befriend(username: &str, accept: bool) -> Command {
    let (request_id, username) = (Uuid::now_v7().to_string(), username.to_owned());
    if accept {
        Command::AcceptFriend {
            username,
            request_id,
        }
    } else {
        Command::Befriend {
            username,
            request_id,
        }
    }
}

fn trust(username: &str) -> Command {
    Command::TrustFriend {
        username: username.to_owned(),
        request_id: Uuid::now_v7().to_string(),
    }
}

fn verify(username: &str, invite: String) -> Command {
    Command::VerifyFriend {
        username: username.to_owned(),
        invite,
        request_id: Uuid::now_v7().to_string(),
    }
}

fn verified(people: &[&str], listed: Vec<crate::network::ProjectMember>) -> sharing::Membership {
    sharing::Membership {
        verified: Some(people.iter().map(|person| (*person).to_owned()).collect()),
        listed,
    }
}

fn member(id: &str, handle: &str) -> crate::network::ProjectMember {
    crate::network::ProjectMember {
        user_id: id.to_owned(),
        handle: handle.to_owned(),
    }
}

struct Sharing {
    runtime: Runtime,
    _root: tempfile::TempDir,
    ana: String,
    ben: String,
    terminal: RemoteSession,
    events: broadcast::Receiver<Event>,
}

fn sharing_fixture() -> Sharing {
    let (mut runtime, root) = registry_fixture();
    sign_in(&mut runtime, false);
    let (ana, ben) = (Uuid::now_v7().to_string(), Uuid::now_v7().to_string());
    know_friends(
        &mut runtime,
        &[(&ana, "ana", "Ana Lima"), (&ben, "ben", "Ben Okafor")],
    );
    let terminal = RemoteSession {
        name: "Build".to_owned(),
        shared_with: vec![ana.clone()],
        ..my_terminal("laptop")
    };
    runtime.replace_remotes(vec![terminal.clone()]);
    let events = runtime.events.subscribe();
    Sharing {
        runtime,
        _root: root,
        ana,
        ben,
        terminal,
        events,
    }
}

#[tokio::test]
async fn sharing_requires_consent_for_every_new_recipient_even_when_the_count_shrinks() {
    let Sharing {
        mut runtime,
        ana,
        ben,
        mut terminal,
        _root,
        ..
    } = sharing_fixture();
    let facts = sharing::Facts {
        friends: Some(signed(&[(&ana, "ana"), (&ben, "ben")])),
        ..Default::default()
    };
    let lists: [&[&str]; 5] = [&[], &[&ana], &[&ben], &[&ana, &ben], &[&ben, &ana]];
    for current in lists {
        terminal.shared_with = current.iter().map(|s| s.to_string()).collect();
        runtime.replace_remotes(vec![terminal.clone()]);
        for expected in lists {
            let seen = RemoteSession {
                shared_with: expected.iter().map(|s| s.to_string()).collect(),
                ..terminal.clone()
            };
            for requested in lists {
                let adds = requested
                    .iter()
                    .any(|id| !expected.contains(id) || !current.contains(id));
                let asked = question(&runtime, &facts, &share(&seen, requested)).is_some();
                assert_eq!(
                    asked, adds,
                    "current {current:?}, seen {expected:?}, request {requested:?}"
                );
            }
        }
    }
}

#[tokio::test]
async fn a_wider_cli_share_waits_for_the_owner_app() {
    let Sharing {
        mut runtime,
        ana,
        ben,
        terminal,
        mut events,
        ..
    } = sharing_fixture();
    let (app, app_life) = joined(&mut runtime, Origin::App);
    let (command, command_life) = joined(&mut runtime, Origin::Command);
    let widening = share(&terminal, &[&ana, &ben]);
    runtime.command(
        &as_client(&runtime, widening.clone()),
        command,
        command_life.clone(),
        Origin::Command,
    );
    assert_eq!(
        heard_by(&mut events),
        [],
        "the question waits for what it needs"
    );
    complete_next_job(&mut runtime).await;
    let asked = heard_by(&mut events);
    assert_eq!(asked.len(), 2, "{asked:?}");
    let (question, waiting) = (&asked[0], &asked[1]);
    assert_eq!(question.0, Some(app), "only the app hears the question");
    let event = &question.1;
    assert_eq!(event["type"], "sharing.approval");
    assert_eq!(event["operation"], "session.share");
    assert_eq!(event["accountUserId"], "owner");
    assert_eq!(event["accountEpoch"], 0);
    assert!(event["readSeconds"].as_u64().unwrap() > 0);
    includes(event["asker"].as_str().unwrap(), &["kodosi"]);
    includes(event["title"].as_str().unwrap(), &["Build", "@ben"]);
    includes(
        event["message"].as_str().unwrap(),
        &["@ben", "full control", "laptop"],
    );
    includes(event["consent"].as_str().unwrap(), &["@ben"]);
    assert!(!event["title"].as_str().unwrap().contains("Okafor"));
    assert_eq!(event["confirm"], "Share");
    assert_eq!(waiting.0, Some(command));
    assert_eq!(waiting.1["type"], "sharing.waiting");
    assert!(
        waiting.1["message"]
            .as_str()
            .is_some_and(|text| !text.is_empty())
    );
    assert!(runtime.jobs.is_empty(), "nothing runs before the answer");

    let (later, later_life) = (Uuid::now_v7(), CancellationToken::new());
    runtime.join(later, &later_life, Origin::App, oneshot::channel().0);
    let shown = heard_by(&mut events);
    assert_eq!(
        (shown[0].0, &shown[0].1["approvalId"]),
        (Some(later), &question.1["approvalId"]),
        "an app that joins later shows the question too"
    );

    runtime.command(
        &as_client(&runtime, allow(&question.1, true)),
        command,
        command_life,
        Origin::Command,
    );
    let refused = heard_by(&mut events);
    assert_eq!(
        (refused[0].0, refused[0].1["message"].as_str()),
        (
            Some(command),
            Some("Only the Kodosi app can allow sharing.")
        )
    );
    assert!(runtime.jobs.is_empty());

    runtime.command(
        &as_client(&runtime, allow(&question.1, true)),
        app,
        app_life,
        Origin::App,
    );
    let mut answered = heard_by(&mut events)
        .into_iter()
        .map(|(to, event)| (to, event["type"].as_str().unwrap().to_owned()))
        .collect::<Vec<_>>();
    answered.sort();
    let mut expected = vec![
        (Some(app), "sharing.approvalEnded".to_owned()),
        (Some(later), "sharing.approvalEnded".to_owned()),
        (Some(app), "sharing.result".to_owned()),
    ];
    expected.sort();
    assert_eq!(answered, expected);
    assert_eq!(
        runtime
            .destination(&widening, None, Origin::Command)
            .unwrap()
            .as_deref(),
        Some("laptop")
    );
    let sent = timeout(Duration::from_secs(30), runtime.jobs.join_next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(
        matches!(&sent.completion, Completion::Asked { command, .. } if *command == widening),
        "the allowed share goes to the computer of the terminal as it was sent"
    );
}

#[tokio::test(start_paused = true)]
async fn a_question_that_the_app_refuses_that_waits_too_long_or_that_another_account_finds_ends() {
    let Sharing {
        mut runtime,
        ana,
        ben,
        terminal,
        mut events,
        ..
    } = sharing_fixture();
    let (app, app_life) = joined(&mut runtime, Origin::App);
    let (command, command_life) = joined(&mut runtime, Origin::Command);
    let ask = async |runtime: &mut Runtime, events: &mut broadcast::Receiver<Event>| {
        runtime.command(
            &as_client(runtime, share(&terminal, &[&ana, &ben])),
            command,
            command_life.clone(),
            Origin::Command,
        );
        complete_next_job(runtime).await;
        heard_by(events).swap_remove(0).1
    };
    let ended = |events: &mut broadcast::Receiver<Event>| {
        let heard = heard_by(events);
        let outcome = heard
            .iter()
            .find(|(to, event)| *to == Some(app) && event["type"] == "sharing.approvalEnded")
            .map(|(_, event)| event["outcome"].clone());
        let error = heard
            .iter()
            .find(|(to, event)| *to == Some(command) && event["type"] == "session.error")
            .map(|(_, event)| (event["message"].clone(), event.get("refused").cloned()));
        (outcome, error)
    };

    let question = ask(&mut runtime, &mut events).await;
    runtime.command(
        &as_client(&runtime, allow(&question, false)),
        app,
        app_life.clone(),
        Origin::App,
    );
    assert_eq!(
        ended(&mut events),
        (
            Some(json!("refused")),
            Some((
                json!("You did not allow this in Kodosi."),
                Some(json!(true))
            ))
        ),
        "an app ends a request that the owner did not allow without an error"
    );

    ask(&mut runtime, &mut events).await;
    let almost = crate::protocol::APPROVAL_WAIT
        .checked_sub(Duration::from_secs(1))
        .unwrap();
    tokio::time::advance(almost).await;
    runtime.expire_approvals();
    assert_eq!(ended(&mut events), (None, None));
    tokio::time::advance(Duration::from_secs(1)).await;
    runtime.expire_approvals();
    assert_eq!(
        ended(&mut events),
        (
            Some(json!("expired")),
            Some((
                json!("Kodosi did not get your OK in time."),
                Some(json!(true))
            ))
        )
    );

    let late = ask(&mut runtime, &mut events).await;
    tokio::time::advance(crate::protocol::APPROVAL_WAIT).await;
    runtime.command(
        &as_client(&runtime, allow(&late, true)),
        app,
        app_life,
        Origin::App,
    );
    assert_eq!(ended(&mut events).0, Some(json!("expired")));
    assert!(runtime.jobs.is_empty());

    ask(&mut runtime, &mut events).await;
    runtime.network.assume_identity(crate::network::Identity {
        user_id: "someone else".to_owned(),
        device_id: "this-device".to_owned(),
        display_name: "Other".to_owned(),
        enrolled: true,
    });
    runtime.synchronize_account().unwrap();
    assert_eq!(
        ended(&mut events),
        (
            Some(json!("expired")),
            Some((json!(Error::Stale.text().to_string()), None))
        ),
        "a question that another account ends was never the owner's to refuse"
    );
    assert!(runtime.approvals.is_empty() && runtime.jobs.is_empty());
}

#[tokio::test]
async fn with_no_app_a_widening_is_refused_and_narrowing_or_another_device_asks_nothing() {
    let Sharing {
        mut runtime,
        ana,
        ben,
        terminal,
        mut events,
        ..
    } = sharing_fixture();
    let (command, command_life) = joined(&mut runtime, Origin::Command);
    let mut sent = async |runtime: &mut Runtime, users: &[&str], origin: Origin| {
        runtime.command(
            &as_client(runtime, share(&terminal, users)),
            command,
            command_life.clone(),
            origin,
        );
        if origin == Origin::Command && users.len() > 1 {
            complete_next_job(runtime).await;
        }
        heard_by(&mut events)
            .into_iter()
            .map(|(to, event)| (to, event["type"].clone(), event["message"].clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        sent(&mut runtime, &[&ana, &ben], Origin::Command).await,
        [(
            Some(command),
            json!("session.error"),
            json!(
                "Open Kodosi on this computer to approve, or start the action in Kodosi on another of your devices."
            )
        )]
    );
    assert!(runtime.approvals.is_empty() && runtime.jobs.is_empty());
    assert_eq!(
        sent(&mut runtime, &[&ana, &ben], Origin::Device).await,
        [(
            Some(command),
            json!("session.error"),
            json!("Only the computer that hosts this session can change it.")
        )],
        "a share from another device was asked there, and does not travel on"
    );
    assert!(runtime.jobs.is_empty());
    assert_eq!(
        sent(&mut runtime, &[], Origin::Command).await,
        Vec::<(Option<Uuid>, Value, Value)>::new()
    );
    assert_eq!(
        runtime.jobs.len(),
        1,
        "a narrowing share goes to the computer of the terminal at once"
    );
    runtime.jobs.shutdown().await;
}

#[tokio::test]
async fn remote_sharing_requires_ownership_and_an_online_host() {
    let (mut runtime, _root) = registry_fixture();
    sign_in(&mut runtime, false);
    let friends = remote_session(Uuid::now_v7(), Uuid::now_v7());
    let away = RemoteSession {
        online: false,
        ..my_terminal("desk")
    };
    runtime.replace_remotes(vec![friends.clone(), away.clone()]);
    for terminal in [&friends, &away] {
        assert!(
            runtime
                .destination(&share(terminal, &[]), None, Origin::App)
                .is_err()
        );
    }
}

#[tokio::test]
async fn failed_local_checks_never_request_approval() {
    let Sharing {
        mut runtime,
        mut events,
        ..
    } = sharing_fixture();
    let (_app, _app_life) = joined(&mut runtime, Origin::App);
    let (command, command_life) = joined(&mut runtime, Origin::Command);
    let theirs = remote_session(Uuid::now_v7(), Uuid::now_v7());
    runtime.replace_remotes(vec![theirs.clone()]);
    runtime.cached_events.insert(
        "devices.hosts".to_owned(),
        json!({"type":"devices.hosts","deviceIds":["desk"]}),
    );
    let start = json!({"type":"session.create","requestId":Uuid::now_v7(),"name":"New",
        "projectId":Uuid::now_v7()});
    let mut away = as_client(&runtime, serde_json::from_value::<Command>(start).unwrap());
    away.computer = Some("laptop".to_owned());
    #[cfg(feature = "host")]
    let like_no_terminal = json!({"type":"session.create","requestId":Uuid::now_v7(),"name":"New",
        "projectId":Uuid::now_v7(),"like":Uuid::now_v7()});
    for envelope in [
        as_client(&runtime, attach(&theirs, Uuid::now_v7())),
        away,
        #[cfg(feature = "host")]
        as_client(
            &runtime,
            serde_json::from_value::<Command>(like_no_terminal).unwrap(),
        ),
    ] {
        runtime.command(&envelope, command, command_life.clone(), Origin::Command);
        let heard = heard_by(&mut events);
        assert_eq!(heard.len(), 1);
        assert_eq!(heard[0].1["type"], "session.error");
        assert!(
            heard[0].1["message"]
                .as_str()
                .is_some_and(|text| !text.is_empty())
        );
        assert!(runtime.jobs.is_empty() && runtime.approvals.is_empty());
    }
}

#[tokio::test]
async fn the_owner_is_asked_only_when_someone_new_would_get_in() {
    let (mut runtime, _root) = registry_fixture();
    sign_in(&mut runtime, false);
    let user = || Uuid::now_v7().to_string();
    let (ana, ben, carl, dan, erin, eve) = (user(), user(), user(), user(), user(), user());
    know_friends(
        &mut runtime,
        &[
            (&ana, "ana", "Ana Lima"),
            (&ben, "ben", "Ben Okafor"),
            (&dan, "dan", "Dan"),
            (&erin, "erin", "Erin Wu"),
            (&eve, "eve", "Your Bank"),
        ],
    );
    let friends = || signed(&[(&ana, "ana"), (&ben, "ben"), (&dan, "dan"), (&erin, "erin")]);
    let project = || Uuid::now_v7();
    let (release, solo, team) = (project(), project(), project());
    let (quiet, crowded, unchecked) = (project(), project(), project());
    runtime.cached_events.insert(
        "projects.snapshot".to_owned(),
        json!({"type":"projects.snapshot","invitations":[],"projects":[
            {"id":release,"name":"Release","ownerUserId":"owner"},
            {"id":solo,"name":"Solo","ownerUserId":"owner"},
            {"id":team,"name":"Team","ownerUserId":"owner"},
            {"id":quiet,"name":"Quiet","ownerUserId":"owner"},
            {"id":crowded,"name":"Crowded","ownerUserId":"owner"},
            {"id":unchecked,"name":"Unchecked","ownerUserId":"owner"}]}),
    );
    let in_release = RemoteSession {
        name: "Deploy".to_owned(),
        project_id: Some(release),
        shared_with: vec![ana.clone()],
        ..my_terminal("laptop")
    };
    let with_ben = RemoteSession {
        name: "Docs".to_owned(),
        shared_with: vec![ben.clone()],
        ..my_terminal("laptop")
    };
    let in_solo = RemoteSession {
        name: "Notes".to_owned(),
        project_id: Some(solo),
        ..my_terminal("laptop")
    };
    let terminals = vec![in_release.clone(), with_ben.clone(), in_solo];
    runtime.replace_remotes(terminals.clone());
    let me = member("owner", "you");
    let facts_with = |release_people: sharing::Membership| sharing::Facts {
        friends: Some(friends()),
        terminals: Some(terminals.clone()),
        members: sharing::Members::from([
            (release, release_people),
            (solo, verified(&["owner"], vec![me.clone()])),
            (
                team,
                verified(&["owner", &ben], vec![me.clone(), member(&ben, "ben")]),
            ),
            (quiet, verified(&["owner", &ben], vec![me.clone()])),
            (
                crowded,
                verified(&["owner"], vec![me.clone(), member(&ben, "ben")]),
            ),
            (unchecked, sharing::Membership::default()),
        ]),
        device: None,
        account: None,
    };
    let listed_release = vec![me.clone(), member(&ana, "ana"), member(&carl, "carl")];
    let all = facts_with(verified(
        &["owner", &ana, &carl, &eve],
        listed_release.clone(),
    ));
    let carl_unlisted = facts_with(verified(
        &["owner", &ana, &carl],
        vec![me.clone(), member(&ana, "ana")],
    ));
    let only_friends = facts_with(verified(&["owner", &ana], listed_release.clone()));
    let unverified = facts_with(sharing::Membership::default());
    let carl_in_release = || verified(&["owner", &ana, &carl], listed_release.clone());
    let two_in_release = sharing::Facts {
        terminals: Some(vec![
            in_release.clone(),
            RemoteSession {
                project_id: Some(release),
                ..with_ben.clone()
            },
        ]),
        ..facts_with(carl_in_release())
    };
    let mut carl_in_two = facts_with(carl_in_release());
    carl_in_two.members.insert(
        solo,
        verified(&["owner", &carl], vec![me.clone(), member(&carl, "carl")]),
    );
    let mut resent = share(&with_ben, &[&ben]);
    if let Command::ShareSession {
        expected_user_ids, ..
    } = &mut resent
    {
        *expected_user_ids = None;
    }
    let create = |project: Uuid| {
        let start =
            json!({"type":"session.create","requestId":user(),"projectId":project,"name":"New"});
        serde_json::from_value::<Command>(start).unwrap()
    };
    let root = [0xab; 32];
    let invite = |handle: &str| crate::identity::friends::invite(handle, &root);
    let mut known_root = facts_with(verified(&["owner", &ana, &carl], listed_release));
    if let Some(friends) = &mut known_root.friends {
        friends.list.friends.get_mut(&ben).unwrap().root = Some(crate::hex::hex(&root));
    }
    let mut erin_verified = facts_with(verified(&["owner", &ana, &carl], Vec::new()));
    if let Some(friends) = &mut erin_verified.friends {
        friends.list.friends.get_mut(&erin).unwrap().verified = true;
    }
    for command in [
        share(&with_ben, &[&ben]),
        share(&with_ben, &[]),
        attach(&with_ben, solo),
        attach(&with_ben, team),
        attach(&in_release, release),
        create(solo),
        create(crowded),
        verify("carl", invite("ana")),
    ] {
        assert!(question(&runtime, &all, &command).is_none(), "{command:?}");
    }
    assert!(question(&runtime, &erin_verified, &trust("erin")).is_none());

    let ask = |facts: &sharing::Facts, command: Command| {
        question(&runtime, facts, &command).unwrap_or_else(|| panic!("unconfirmed {command:?}"))
    };
    for (command, people) in [
        (
            share(&with_ben, &[&ben, &ana, &erin]),
            &["Ana Lima", "@ana", "Erin Wu", "@erin"][..],
        ),
        (resent, &["Ben Okafor", "@ben"]),
        (share(&with_ben, &[&ben, &dan]), &["@dan"]),
    ] {
        let [title, message, consent, confirm] = ask(&all, command);
        assert!(title.contains("Docs"));
        includes(&message, &["laptop", "type anything"]);
        for text in [&title, &message, &consent] {
            includes(text, people);
            assert_eq!(text.contains("@ben"), people.contains(&"@ben"));
        }
        assert_eq!(confirm, "Share");
    }

    for (id, project, who) in [
        (team, "Team", "@ben"),
        (quiet, "Quiet", "@ben"),
        (unchecked, "Unchecked", "Unchecked"),
    ] {
        let [title, message, consent, confirm] = ask(&all, attach(&in_release, id));
        includes(&title, &["Deploy", project]);
        includes(&message, &[who, "join later", "Release"]);
        assert!(consent.contains(who));
        assert_eq!(confirm, "Share");
        let [title, message, consent, confirm] = ask(&all, create(id));
        assert!(title.contains(project));
        includes(&message, &[who, "join later"]);
        assert!(consent.contains(who));
        assert_eq!(confirm, "Start");
    }

    let [title, message, consent, confirm] = ask(
        &all,
        Command::InviteProject {
            request_id: user(),
            project_id: release.to_string(),
            user_id: eve.clone(),
        },
    );
    includes(&title, &["@eve", "Release"]);
    includes(&message, &["@eve", "chat", "tasks", "session"]);
    assert!(consent.contains("@eve"));
    assert_eq!(confirm, "Invite");
    assert!(
        ![title, message, consent]
            .iter()
            .any(|s| s.contains("Your Bank"))
    );

    let fingerprint = "abab abab abab abab";
    for (facts, command, who, scope, action) in [
        (&all, befriend("CARL", true), "@carl", "Release", "Accept"),
        (
            &two_in_release,
            befriend("carl", false),
            "@carl",
            "sessions",
            "Add",
        ),
        (&carl_in_two, befriend("carl", false), "@carl", "2", "Add"),
        (
            &carl_unlisted,
            befriend("carl", false),
            "@carl",
            "project",
            "Add",
        ),
        (
            &only_friends,
            befriend("dora", false),
            "@dora",
            "project",
            "Add",
        ),
        (
            &all,
            befriend(&invite("dora"), false),
            "@dora",
            fingerprint,
            "Add",
        ),
        (&all, befriend("ana", false), "Ana Lima", "project", "Add"),
        (&all, befriend("eve", false), "@eve", "project", "Add"),
    ] {
        let [title, message, consent, confirm] = ask(facts, command);
        assert!(title.contains(who) && consent.contains(who));
        includes(&message, &[scope, "computer"]);
        assert_eq!(
            message.contains("Release"),
            matches!(scope, "Release" | "sessions")
        );
        assert!(!title.contains("Your Bank"));
        assert_eq!(confirm, action);
    }

    for (facts, handle, scope) in [
        (&all, "ben", "sessions shared"),
        (&all, "erin", "act as"),
        (&unverified, "erin", "sessions shared"),
    ] {
        let [title, message, consent, confirm] = ask(facts, trust(handle));
        let who = format!("@{handle}");
        includes(&title, &[&who, "identity"]);
        includes(&message, &[&who, scope]);
        includes(&consent, &[&who, "identity changed"]);
        assert_eq!(confirm, "Trust");
    }
    for (facts, handle, scope, action) in [
        (&all, "ben", "sessions shared", "Trust"),
        (&known_root, "ben", "sessions shared", "Verify"),
        (&all, "erin", "act as", "Trust"),
        (&all, "carl", "Release", "Add"),
    ] {
        let [title, message, consent, confirm] = ask(facts, verify(handle, invite(handle)));
        let who = format!("@{handle}");
        assert!(title.contains(&who) && consent.contains(&who));
        includes(&message, &[scope, fingerprint]);
        if action != "Add" {
            assert!(consent.contains("invite"));
        }
        assert_eq!(confirm, action);
    }
}

#[tokio::test]
async fn cli_device_enrollment_requires_owner_approval() {
    let (mut runtime, _root) = registry_fixture();
    sign_in(&mut runtime, true);
    let approve = Command::ApproveDevice {
        code: "abcd efgh jkmn".to_owned(),
        request_id: Uuid::now_v7().to_string(),
    };
    let shows = sharing::Facts {
        device: Some(Ok("Phone of Mallory".to_owned())),
        ..sharing::Facts::default()
    };
    let [title, message, consent, confirm] = question(&runtime, &shows, &approve).unwrap();
    assert!(title.contains("Phone of Mallory") && consent.contains("Phone of Mallory"));
    includes(&message, &["ABCD-EFGH-JKMN", "yours"]);
    assert_eq!(confirm, "Approve");
    let unknown = sharing::Facts {
        device: Some(Err(crate::text::Text::plain("No device has this code."))),
        ..sharing::Facts::default()
    };
    assert_eq!(
        runtime
            .gate(&approve, Origin::Command, &unknown)
            .err()
            .map(|error| error.to_string()),
        Some("No device has this code.".to_owned()),
        "a code that approves nothing asks nothing"
    );
    let none = sharing::Facts::default();
    assert!(
        runtime.gate(&approve, Origin::Command, &none).is_err(),
        "an approval never runs without the question, also when its device was not read"
    );
    let mut events = runtime.events.subscribe();
    let (agent, agent_life) = joined(&mut runtime, Origin::Command);
    runtime.command(
        &as_client(&runtime, approve.clone()),
        agent,
        agent_life,
        Origin::Command,
    );
    assert_eq!(
        (runtime.jobs.len(), heard_by(&mut events).len()),
        (1, 0),
        "the runtime starts one job and tells nobody yet"
    );
    assert!(
        matches!(
            runtime.jobs.join_next().await.unwrap().unwrap().completion,
            Completion::Checked { .. }
        ),
        "the job reads the device of the code for the question, and approves nothing"
    );
    let offer = Command::OfferDevice {
        request_id: Uuid::now_v7().to_string(),
    };
    let key = Command::CreateRecoveryKey {
        request_id: Uuid::now_v7().to_string(),
    };
    let [_, message, consent, _] = question(&runtime, &none, &offer).unwrap();
    includes(&message, &["device", "code", "account"]);
    includes(&consent, &["code", "device"]);
    let [title, message, _, _] = question(&runtime, &none, &key).unwrap();
    includes(&title, &["recovery key"]);
    includes(&message, &["sign-in", "earlier key"]);
    for command in [&approve, &offer, &key] {
        assert!(
            matches!(
                runtime.gate(command, Origin::App, &shows),
                Ok(sharing::Gate::Open)
            ),
            "the app's own screen is the owner's OK"
        );
    }
}

#[tokio::test]
async fn a_friend_request_by_name_goes_to_a_project_member_only_if_this_device_verified_them() {
    let (runtime, _root) = registry_fixture();
    let named = || sharing::Named {
        handle: "ana".to_owned(),
        listed: None,
    };
    let listed = || vec![member("mallory", "ana"), member("ana", "ana")];
    let account = |members: sharing::Members| {
        let network = runtime.network.clone();
        async move {
            sharing::account_of(&network, named(), None, &members)
                .await
                .ok()
        }
    };
    let project = Uuid::now_v7();
    assert_eq!(
        account(sharing::Members::from([(
            project,
            verified(&["ana"], listed())
        )]))
        .await,
        Some("ana".to_owned()),
        "a member that the server lists with the same name, and that this device did not verify, is not the one"
    );
    assert_eq!(
        account(sharing::Members::from([(
            project,
            verified(&["ben"], listed())
        )]))
        .await,
        None,
        "with no verified member of that name the server decides, and here it does not answer"
    );
}

#[tokio::test]
async fn incomplete_membership_or_placement_never_skips_consent() {
    let Sharing {
        mut runtime,
        ana,
        ben,
        terminal,
        ..
    } = sharing_fixture();
    let (team, solo) = (Uuid::now_v7(), Uuid::now_v7());
    runtime.cached_events.insert(
        "projects.snapshot".to_owned(),
        json!({"type":"projects.snapshot","invitations":[],"projects":[
            {"id":team,"name":"Team","ownerUserId":"owner"},
            {"id":solo,"name":"Solo","ownerUserId":"owner"}]}),
    );
    let friends = || Some(signed(&[(&ana, "ana"), (&ben, "ben")]));
    let in_solo = RemoteSession {
        shared_with: Vec::new(),
        project_id: Some(solo),
        ..terminal.clone()
    };
    let facts = |terminals: Option<Vec<RemoteSession>>| sharing::Facts {
        friends: friends(),
        terminals,
        members: sharing::Members::from([
            (team, verified(&["owner", &ben], Vec::new())),
            (solo, verified(&["owner"], Vec::new())),
        ]),
        device: None,
        account: None,
    };
    let fresh = facts(Some(vec![terminal.clone()]));
    let message = |runtime: &Runtime, facts: &sharing::Facts, command: &Command| {
        let [_, message, _, _] = question(runtime, facts, command).unwrap();
        message
    };
    includes(
        &message(&runtime, &fresh, &attach(&terminal, team)),
        &["Ben Okafor", "@ben", "join later"],
    );

    know_friends(&mut runtime, &[(&ana, "ana", "Ana Lima")]);
    let omitted = message(&runtime, &fresh, &attach(&terminal, team));
    assert!(omitted.contains("@ben") && !omitted.contains("Okafor"));
    let friends_unknown = sharing::Facts {
        friends: None,
        ..facts(Some(vec![terminal.clone()]))
    };
    let unknown = message(&runtime, &friends_unknown, &attach(&terminal, team));
    includes(&unknown, &["Team", "friends", "join later"]);
    assert!(!unknown.contains("@ben"));
    know_friends(
        &mut runtime,
        &[(&ana, "ana", "Ana Lima"), (&ben, "ben", "Ben Okafor")],
    );

    let stale = RemoteSession {
        project_id: Some(team),
        ..in_solo.clone()
    };
    runtime.replace_remotes(vec![stale.clone()]);
    let current = facts(Some(vec![in_solo.clone()]));
    includes(
        &message(&runtime, &current, &attach(&stale, team)),
        &["@ben", "Solo", "join later"],
    );
    let unknown = facts(None);
    let warning = message(&runtime, &unknown, &attach(&stale, team));
    assert!(warning.contains("@ben") && !warning.contains("Solo"));
    includes(
        &message(&runtime, &unknown, &attach(&stale, solo)),
        &["Solo", "friends", "join later"],
    );
    let invite = |project: Uuid| Command::InviteProject {
        request_id: Uuid::now_v7().to_string(),
        project_id: project.to_string(),
        user_id: ben.clone(),
    };
    let [one, none] = [team, solo].map(|project| message(&runtime, &unknown, &invite(project)));
    includes(&one, &["@ben", "your session "]);
    includes(&none, &["@ben", "your sessions"]);

    runtime.replace_remotes(vec![in_solo]);
    includes(
        &message(&runtime, &current, &trust("ben")),
        &["@ben", "act as"],
    );
    includes(
        &message(&runtime, &unknown, &trust("ben")),
        &["@ben", "sessions shared"],
    );

    runtime.scope.user = None;
    assert!(matches!(
        runtime.gate(&attach(&terminal, team), Origin::Command, &fresh),
        Err(Error::Refused(_))
    ));
}

#[tokio::test]
async fn requests_that_change_who_has_access_decide_one_after_another() {
    let Sharing {
        mut runtime,
        ana,
        ben,
        terminal,
        mut events,
        ..
    } = sharing_fixture();
    let (app, _app_life) = joined(&mut runtime, Origin::App);
    let (first, first_life) = joined(&mut runtime, Origin::Command);
    let (second, second_life) = joined(&mut runtime, Origin::Command);
    runtime.command(
        &as_client(&runtime, share(&terminal, &[&ana, &ben])),
        first,
        first_life.clone(),
        Origin::Command,
    );
    let accept = befriend("eve", true);
    runtime.command(
        &as_client(&runtime, accept.clone()),
        second,
        second_life,
        Origin::Command,
    );
    let waits = heard_by(&mut events);
    assert_eq!(
        waits
            .iter()
            .map(|(to, event)| (*to, event["type"].as_str(), event["message"].as_str()))
            .collect::<Vec<_>>(),
        [(
            Some(second),
            Some("sharing.waiting"),
            Some("Waiting for an earlier request to end.")
        )]
    );
    assert_eq!(runtime.jobs.len(), 1, "only the first request reads");
    complete_next_job(&mut runtime).await;
    let asked = heard_by(&mut events);
    assert_eq!(asked[0].1["operation"], "session.share");
    assert!(runtime.jobs.is_empty(), "the second request still waits");

    first_life.cancel();
    runtime.expire_approvals();
    runtime.advance_lane();
    assert_eq!(
        runtime.jobs.len(),
        1,
        "the second request reads only after the first one ended"
    );
    complete_next_job(&mut runtime).await;
    let asked = heard_by(&mut events);
    let question = asked
        .iter()
        .find(|(to, event)| *to == Some(app) && event["type"] == "sharing.approval")
        .unwrap();
    assert_eq!(question.1["operation"], "friends.request.accept");
}

#[tokio::test]
async fn a_request_of_an_account_that_left_while_this_device_read_for_its_question_asks_nothing() {
    let Sharing {
        mut runtime,
        ana,
        ben,
        terminal,
        mut events,
        ..
    } = sharing_fixture();
    let (_app, _app_life) = joined(&mut runtime, Origin::App);
    let (agent, agent_life) = joined(&mut runtime, Origin::Command);
    runtime.command(
        &as_client(&runtime, share(&terminal, &[&ana, &ben])),
        agent,
        agent_life,
        Origin::Command,
    );
    complete_next_job_for_an_account_that_left(&mut runtime).await;
    assert_eq!(
        heard_by(&mut events)
            .iter()
            .map(|(to, event)| (*to, event["type"].as_str()))
            .collect::<Vec<_>>(),
        [(Some(agent), Some("session.error"))]
    );
    assert!(runtime.approvals.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_request_whose_wait_runs_out_ends_while_the_question_before_it_stays_open() {
    let Sharing {
        mut runtime,
        ana,
        ben,
        terminal,
        mut events,
        ..
    } = sharing_fixture();
    let (_app, _app_life) = joined(&mut runtime, Origin::App);
    let (first, first_life) = joined(&mut runtime, Origin::Command);
    let (second, second_life) = joined(&mut runtime, Origin::Command);
    let sent = Instant::now();
    runtime.command(
        &as_client(&runtime, share(&terminal, &[&ana, &ben])),
        first,
        first_life,
        Origin::Command,
    );
    runtime.command(
        &as_client(&runtime, befriend("eve", true)),
        second,
        second_life.clone(),
        Origin::Command,
    );
    tokio::time::advance(Duration::from_secs(1)).await;
    complete_next_job(&mut runtime).await;
    heard_by(&mut events);
    runtime.advance_lane();
    assert_eq!(
        heard_by(&mut events),
        [],
        "a request that still waits hears nothing"
    );
    assert_eq!(
        runtime.approvals_due(),
        Some(sent + crate::protocol::APPROVAL_WAIT),
        "the runtime wakes when the wait of the second request runs out"
    );
    let rest = crate::protocol::APPROVAL_WAIT
        .checked_sub(Duration::from_secs(1))
        .unwrap();
    tokio::time::advance(rest).await;
    runtime.expire_approvals();
    runtime.advance_lane();
    assert_eq!(
        heard_by(&mut events)
            .iter()
            .map(|(to, event)| (*to, event["type"].as_str(), event["message"].as_str()))
            .collect::<Vec<_>>(),
        [(
            Some(second),
            Some("friends.error"),
            Some("Other requests wait for your OK in the Kodosi app. Answer them first.")
        )]
    );
    assert!(
        runtime.approvals_due() > Some(Instant::now()),
        "no deadline that passed stays due, so the runtime does not wake for it again and again"
    );

    runtime.command(
        &as_client(&runtime, befriend("zoe", true)),
        second,
        second_life,
        Origin::Command,
    );
    assert_eq!(
        heard_by(&mut events)
            .iter()
            .map(|(to, event)| (*to, event["message"].as_str()))
            .collect::<Vec<_>>(),
        [(Some(second), Some("Waiting for an earlier request to end."))],
        "the question that stays open holds the queue for as long as it can be answered"
    );
}

#[tokio::test(start_paused = true)]
async fn a_request_that_the_owner_allowed_holds_the_queue_until_its_answer_or_its_time_ends() {
    let Sharing {
        mut runtime,
        ana,
        ben,
        terminal,
        mut events,
        ..
    } = sharing_fixture();
    let (app, app_life) = joined(&mut runtime, Origin::App);
    let (first, first_life) = joined(&mut runtime, Origin::Command);
    let (second, second_life) = joined(&mut runtime, Origin::Command);
    runtime.command(
        &as_client(&runtime, share(&terminal, &[&ana, &ben])),
        first,
        first_life,
        Origin::Command,
    );
    runtime.command(
        &as_client(&runtime, befriend("eve", true)),
        second,
        second_life,
        Origin::Command,
    );
    complete_next_job(&mut runtime).await;
    let question = heard_by(&mut events)
        .into_iter()
        .find(|(_, event)| event["type"] == "sharing.approval")
        .unwrap()
        .1;
    runtime.command(
        &as_client(&runtime, allow(&question, true)),
        app,
        app_life,
        Origin::App,
    );
    runtime.advance_lane();
    assert_eq!(
        runtime.jobs.len(),
        1,
        "the second request waits while the computer of the terminal makes the share"
    );

    tokio::time::advance(crate::protocol::answer_time("session.share")).await;
    runtime.advance_lane();
    assert_eq!(
        runtime.jobs.len(),
        2,
        "a share that got no answer in its time lets the second request read for its question"
    );
}

#[tokio::test]
async fn a_project_choice_asks_when_its_people_cannot_be_verified_and_counts_only_signed_friends() {
    let Sharing {
        mut runtime,
        ana,
        ben,
        terminal,
        mut events,
        ..
    } = sharing_fixture();
    let (app, app_life) = joined(&mut runtime, Origin::App);
    let (command, command_life) = joined(&mut runtime, Origin::Command);
    let team = Uuid::now_v7();
    runtime.cached_events.insert(
        "projects.snapshot".to_owned(),
        json!({"type":"projects.snapshot","invitations":[],"projects":[
            {"id":team,"name":"Team","ownerUserId":"owner"}]}),
    );
    runtime.command(
        &as_client(&runtime, attach(&terminal, team)),
        command,
        command_life.clone(),
        Origin::Command,
    );
    assert_eq!(heard_by(&mut events), []);
    complete_next_job(&mut runtime).await;
    let unverified = heard_by(&mut events);
    assert_eq!(unverified[0].0, Some(app));
    includes(
        unverified[0].1["message"].as_str().unwrap(),
        &["Team", "friends", "full control"],
    );
    assert_eq!(unverified[1].1["type"], "sharing.waiting");

    runtime.command(
        &as_client(&runtime, allow(&unverified[0].1, false)),
        app,
        app_life,
        Origin::App,
    );
    let hidden = attach(&terminal, team);
    runtime.command(
        &as_client(&runtime, hidden.clone()),
        command,
        command_life.clone(),
        Origin::Command,
    );
    runtime.jobs.shutdown().await;
    heard_by(&mut events);
    let requester = sharing::Requester {
        consumer: command,
        lifetime: command_life,
        origin: Origin::Command,
    };
    let eve = Uuid::now_v7().to_string();
    know_friends(
        &mut runtime,
        &[
            (&ana, "ana", "Ana Lima"),
            (&ben, "ben", "Ben Okafor"),
            (&eve, "eve", "Eve Adams"),
        ],
    );
    let facts = |people: &[&str]| sharing::Facts {
        friends: Some(signed(&[(&ana, "ana"), (&ben, "ben")])),
        terminals: Some(vec![terminal.clone()]),
        members: sharing::Members::from([(team, verified(people, vec![member("owner", "you")]))]),
        device: None,
        account: None,
    };
    runtime.complete(Job {
        scope: runtime.scope.clone(),
        completion: Completion::Checked {
            held: Box::new(sharing::Held::new(&hidden, None, requester)),
            facts: facts(&["owner", &ben, &eve]),
        },
    });
    let asked = heard_by(&mut events);
    assert_eq!(asked[0].0, Some(app));
    assert_eq!(asked[0].1["operation"], "session.attachProject");
    let warning = asked[0].1["message"].as_str().unwrap();
    includes(
        warning,
        &["Ben Okafor", "@ben", "full control", "join later"],
    );
    assert!(!warning.contains("@eve") && !warning.contains("Eve Adams"));
    assert_eq!(asked[1].1["type"], "sharing.waiting");
    assert_eq!(
        question(&runtime, &facts(&["owner", &eve]), &attach(&terminal, team)),
        None,
        "a friend whom only the server lists gets no terminal, so nobody is asked"
    );
}

async fn friend_server(carl: &str, asked: bool) -> (String, Arc<std::sync::Mutex<Vec<Value>>>) {
    let requests = Arc::new(std::sync::Mutex::new(Vec::new()));
    let (kept, carl) = (Arc::clone(&requests), carl.to_owned());
    let address = crate::network::fake_backend::serve(move |request| {
        if let Some(answer) = crate::network::fake_backend::admits(&request.line) {
            return answer;
        }
        let person = json!({"userId":carl,"handle":"carl","displayName":"Carl",
            "createdAt":"2026-12-01T09:00:00Z"});
        match request.line.as_str() {
            "GET /api/sessions" | "GET /api/friends" | "GET /api/friends/blocked" => {
                (200, json!([]))
            }
            project
                if project
                    .strip_prefix("GET /api/projects/")
                    .is_some_and(|id| !id.contains('/')) =>
            {
                (200, json!({"members":[{"userId":carl,"handle":"carl"}]}))
            }
            "GET /api/friends/requests" => (
                200,
                json!({"incoming":if asked { vec![person] } else { vec![] },"outgoing":[]}),
            ),
            "PUT /api/me/friend-list" => (204, Value::Null),
            "POST /api/friends/requests" => {
                let asked: Value = serde_json::from_slice(&request.body).unwrap();
                kept.lock().unwrap().push(asked.clone());
                match (asked["check"].as_bool(), asked["username"].as_str()) {
                    (Some(true), Some("carl")) => (200, person),
                    (Some(true), _) => (
                        404,
                        json!({"error":"No Kodosi account has this user name."}),
                    ),
                    _ => (204, Value::Null),
                }
            }
            "POST /api/friends/requests/carl/accept" => {
                kept.lock().unwrap().push(json!({"accept":"carl"}));
                (204, Value::Null)
            }
            _ => (404, json!({})),
        }
    })
    .await;
    (address, requests)
}

fn reaching(runtime: &mut Runtime, address: &str, storage: &tempfile::TempDir) {
    let network = BackendClient::new(BackendConfig {
        api_url: format!("{address}/").parse().unwrap(),
        issuer: address.to_owned(),
        client_id: "kodosi-app".into(),
        scopes: Vec::new(),
        data_root: storage.path().to_owned(),
        secret_service: "test".into(),
        isolated: true,
    })
    .unwrap();
    network.assume_identity(crate::network::Identity {
        user_id: "owner".to_owned(),
        device_id: "this-device".to_owned(),
        display_name: "You".to_owned(),
        enrolled: true,
    });
    runtime.scope.network_generation = network.generation();
    runtime.network = network;
}

#[tokio::test]
async fn a_friend_request_asks_the_owner_only_about_a_user_name_that_can_get_it() {
    let Sharing {
        mut runtime,
        mut events,
        ..
    } = sharing_fixture();
    let carl = Uuid::now_v7().to_string();
    let (address, sent) = friend_server(&carl, false).await;
    let storage = tempfile::tempdir().unwrap();
    reaching(&mut runtime, &address, &storage);
    let (app, app_life) = joined(&mut runtime, Origin::App);
    let (command, command_life) = joined(&mut runtime, Origin::Command);
    let ask =
        async |runtime: &mut Runtime, events: &mut broadcast::Receiver<Event>, username: &str| {
            runtime.command(
                &as_client(runtime, befriend(username, false)),
                command,
                command_life.clone(),
                Origin::Command,
            );
            complete_next_job(runtime).await;
            heard_by(events)
        };

    let unknown = ask(&mut runtime, &mut events, "leo").await;
    assert_eq!(
        unknown
            .iter()
            .map(|(to, event)| (
                *to,
                event["type"].as_str(),
                event["message"].as_str(),
                event.get("refused")
            ))
            .collect::<Vec<_>>(),
        [(
            Some(command),
            Some("friends.error"),
            Some("No Kodosi account has this user name."),
            None
        )],
        "a user name that cannot get a friend request ends the request at once, without a question"
    );

    let stranger = ask(&mut runtime, &mut events, "carl").await;
    let question = stranger
        .iter()
        .find(|(to, event)| *to == Some(app) && event["type"] == "sharing.approval")
        .map(|(_, question)| question.clone())
        .unwrap();
    assert_eq!(question["title"], "Add @carl as a friend?");
    runtime.command(
        &as_client(&runtime, allow(&question, true)),
        app,
        app_life,
        Origin::App,
    );
    complete_next_job(&mut runtime).await;
    heard_by(&mut events);
    assert_eq!(
        *sent.lock().unwrap(),
        [
            json!({"username":"leo","check":true}),
            json!({"username":"carl","check":true}),
            json!({"userId":carl}),
        ],
        "the request that the owner allowed goes to the account of its check, so the server counts the user name once"
    );

    let known = ask(&mut runtime, &mut events, "carl").await;
    assert!(
        known
            .iter()
            .any(|(to, event)| *to == Some(app) && event["type"] == "sharing.approval"),
        "{known:?}"
    );
    assert_eq!(
        sent.lock().unwrap().len(),
        3,
        "a person whom this device knows by the user name needs no check"
    );
    let mine = sharing::Facts {
        account: Some(Ok("owner".to_owned())),
        ..sharing::Facts::default()
    };
    assert_eq!(
        runtime
            .gate(&befriend("you", false), Origin::Command, &mine)
            .err()
            .map(|error| error.to_string()),
        Some("Choose another person.".to_owned()),
        "the owner's own user name, which a project of the owner lists, asks nothing"
    );
}

async fn befriend_carl(
    carl: &str,
    username: &str,
    asked: bool,
    allowed: bool,
) -> (
    Value,
    Value,
    Vec<Value>,
    crate::identity::friends::FriendList,
) {
    let Sharing {
        mut runtime,
        mut events,
        ..
    } = sharing_fixture();
    let incoming = if asked {
        vec![json!({"userId":carl,"handle":"carl","displayName":"Carl",
            "createdAt":"2026-12-01T09:00:00Z"})]
    } else {
        Vec::new()
    };
    runtime.cached_events.insert(
        "friends.snapshot".to_owned(),
        json!({"type":"friends.snapshot","friends":[],"incoming":incoming,"outgoing":[],
            "blocked":[]}),
    );
    let (address, sent) = friend_server(carl, asked).await;
    let storage = tempfile::tempdir().unwrap();
    reaching(&mut runtime, &address, &storage);
    let (app, app_life) = joined(&mut runtime, Origin::App);
    let (command, command_life) = joined(&mut runtime, Origin::Command);
    runtime.command(
        &as_client(&runtime, befriend(username, false)),
        command,
        command_life,
        Origin::Command,
    );
    complete_next_job(&mut runtime).await;
    let question = heard_by(&mut events)
        .into_iter()
        .find(|(to, event)| *to == Some(app) && event["type"] == "sharing.approval")
        .map(|(_, question)| question)
        .unwrap();
    runtime.command(
        &as_client(&runtime, allow(&question, allowed)),
        app,
        app_life,
        Origin::App,
    );
    if allowed {
        complete_next_job(&mut runtime).await;
    }
    let answer = heard_by(&mut events)
        .into_iter()
        .find(|(to, event)| {
            *to == Some(command)
                && crate::protocol::is_final(event["type"].as_str().unwrap_or_default())
        })
        .map(|(_, answer)| answer)
        .unwrap();
    let changes = sent
        .lock()
        .unwrap()
        .iter()
        .filter(|body| body["check"] != true)
        .cloned()
        .collect();
    let (friends, _) = runtime.network.signed_friends().await.unwrap();
    (question, answer, changes, friends)
}

#[tokio::test]
async fn befriending_accepts_the_request_of_a_person_who_asked_and_else_asks_them() {
    let carl = Uuid::now_v7().to_string();

    let (question, answer, changes, _) = befriend_carl(&carl, "carl", true, true).await;
    assert_eq!(question["title"], "Accept @carl as a friend?");
    assert_eq!(
        (&answer["type"], &answer["befriended"]),
        (&json!("friends.result"), &json!("accepted"))
    );
    assert_eq!(
        changes,
        [json!({"accept":"carl"})],
        "a person who asked gets no request of their own"
    );

    let (question, answer, changes, _) = befriend_carl(&carl, "carl", false, true).await;
    assert_eq!(question["title"], "Add @carl as a friend?");
    assert_eq!(
        (&answer["type"], &answer["befriended"]),
        (&json!("friends.result"), &json!("requested"))
    );
    assert_eq!(changes, [json!({"userId":carl})]);

    let (_, answer, changes, _) = befriend_carl(&carl, "carl", true, false).await;
    assert_eq!(
        (&answer["type"], &answer["refused"]),
        (&json!("friends.error"), &json!(true)),
        "an app ends quietly when the owner said no"
    );
    assert_eq!(changes, Vec::<Value>::new(), "a refusal sends nothing");
}

#[tokio::test]
async fn an_invite_accepts_the_request_of_a_person_who_asked_or_sends_one_and_verifies_them() {
    let carl = Uuid::now_v7().to_string();
    let root = "ab".repeat(32);
    let invite = format!("kodosi:carl:{root}");

    let (question, answer, changes, friends) = befriend_carl(&carl, &invite, true, true).await;
    assert_eq!(question["title"], "Accept @carl as a friend?");
    assert!(
        question["message"]
            .as_str()
            .unwrap()
            .ends_with("The identity in the invite starts with abab abab abab abab."),
        "{question}"
    );
    assert_eq!(answer["befriended"], "accepted");
    assert_eq!(changes, [json!({"accept":"carl"})]);
    let friend = &friends.friends[&carl];
    assert_eq!(
        (friend.root.as_deref(), friend.verified),
        (Some(root.as_str()), true)
    );

    let (_, answer, changes, friends) = befriend_carl(&carl, &invite, false, true).await;
    assert_eq!(answer["befriended"], "requested");
    assert_eq!(changes, [json!({"userId":carl})]);
    let friend = &friends.friends[&carl];
    assert_eq!(
        (friend.root.as_deref(), friend.verified),
        (Some(root.as_str()), true),
        "an invite verifies a person who did not ask as well"
    );
}

#[tokio::test]
async fn a_request_reads_what_its_question_counts_before_it_asks() {
    let team = Uuid::now_v7();
    let read = async |command: fn(&RemoteSession, Uuid) -> Command| {
        let Sharing {
            mut runtime,
            terminal,
            ..
        } = sharing_fixture();
        runtime.cached_events.insert(
            "projects.snapshot".to_owned(),
            json!({"type":"projects.snapshot","invitations":[],"projects":[
                {"id":team,"name":"Team","ownerUserId":"owner"}]}),
        );
        let (address, _sent) = friend_server("carl", false).await;
        let storage = tempfile::tempdir().unwrap();
        reaching(&mut runtime, &address, &storage);
        let (consumer, life) = joined(&mut runtime, Origin::Command);
        runtime.command(
            &as_client(&runtime, command(&terminal, team)),
            consumer,
            life,
            Origin::Command,
        );
        match runtime.jobs.join_next().await.unwrap().unwrap().completion {
            Completion::Checked { facts, .. } => facts,
            _ => panic!("the request did not read for its question"),
        }
    };
    assert!(
        read(attach).await.terminals.is_some(),
        "where a terminal of another computer is now comes from the server"
    );
    let invited = read(|_, project| Command::InviteProject {
        request_id: Uuid::now_v7().to_string(),
        project_id: project.to_string(),
        user_id: "ben".to_owned(),
    });
    assert!(
        invited.await.terminals.is_some(),
        "an invite counts the sessions of the project as the server lists them now"
    );
    let started = read(|_, project| {
        let start = json!({"type":"session.create","requestId":Uuid::now_v7(),"name":"New",
            "projectId":project});
        serde_json::from_value(start).unwrap()
    });
    assert_eq!(
        started.await.members.keys().collect::<Vec<_>>(),
        [&team],
        "a terminal that starts in a project reads who is in the project"
    );
}

#[tokio::test]
async fn reading_the_state_again_gives_an_app_its_open_questions_after_the_ready_event() {
    let Sharing {
        mut runtime,
        ana,
        ben,
        terminal,
        ..
    } = sharing_fixture();
    let (app, _app_life) = joined(&mut runtime, Origin::App);
    let (command, command_life) = joined(&mut runtime, Origin::Command);
    runtime.command(
        &as_client(&runtime, share(&terminal, &[&ana, &ben])),
        command,
        command_life,
        Origin::Command,
    );
    complete_next_job(&mut runtime).await;
    let mut observed = |consumer: Uuid| {
        let (reply, mut answer) = oneshot::channel();
        runtime.request(Request::Observe { consumer, reply });
        let (events, _) = answer.try_recv().unwrap().unwrap();
        events
            .into_iter()
            .map(|event| (event.recipient, event.event.kind().to_owned()))
            .collect::<Vec<_>>()
    };
    let again = observed(app);
    assert_eq!(again[0].1, "system.ready");
    assert_eq!(
        again.last(),
        Some(&(Some(app), "sharing.approval".to_owned())),
        "an app that clears its questions on the ready event gets them again after it"
    );
    assert!(
        !observed(command)
            .iter()
            .any(|(_, kind)| kind == "sharing.approval"),
        "only an app answers questions"
    );
}

#[cfg(all(unix, feature = "host"))]
async fn running_here(runtime: &mut Runtime) -> Uuid {
    runtime.config.initial_shell = Some(SHELL.to_owned());
    let start = Command::CreateSession {
        request_id: Uuid::now_v7().to_string(),
        name: "Here".to_owned(),
        working_dir: None,
        project_id: None,
        resume: None,
        branch: None,
        worktrees: None,
        command: None,
        agent: None,
        prompt: None,
        like: None,
        size: None,
    };
    runtime
        .expect_answer(&start, Uuid::now_v7(), CancellationToken::new())
        .unwrap();
    runtime.apply(&start).unwrap();
    timeout(Duration::from_secs(20), async {
        while runtime.local.is_empty() {
            complete_next_job(runtime).await;
        }
    })
    .await
    .unwrap();
    *runtime.local.keys().next().unwrap()
}

#[cfg(all(unix, feature = "host"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn browser_scope_follows_the_last_share_even_when_the_project_update_arrives_first() {
    let (mut runtime, _root) = registry_fixture();
    sign_in(&mut runtime, false);
    let id = running_here(&mut runtime).await;
    let terminal = runtime.local[&id].terminal.clone();
    let incarnation = terminal.incarnation_id;
    let shared = terminal.canvas.desktop.sharing();
    let project = |project: Option<Uuid>, sequence| {
        json!({
            "sessionId":id, "incarnationId":incarnation, "projectId":project,
            "sharedWith":[], "projectSequence":sequence
        })
    };
    runtime.sharing_changed(&project(Some(Uuid::now_v7()), 1));
    runtime.administering.insert(id);
    runtime.sharing_changed(&project(None, 2));
    assert!(*shared.borrow(), "detaching has not succeeded yet");

    let scope = runtime.scope.clone();
    let mut finish = |command: Command| {
        runtime.network_completed(
            &scope,
            &command,
            true,
            scope.network_generation,
            Ok(BackendReply {
                generation: scope.network_generation,
                user_id: scope.user.clone(),
                events: vec![],
                answered_later: false,
            }),
        );
    };
    finish(Command::AttachSession {
        request_id: Uuid::now_v7().to_string(),
        session_id: id.to_string(),
        expected_runtime_incarnation_id: incarnation.to_string(),
        project_id: None,
    });
    assert!(!*shared.borrow(), "the session left the project");
    for users in [vec!["friend".to_owned()], vec![]] {
        let expected = !users.is_empty();
        finish(Command::ShareSession {
            request_id: Uuid::now_v7().to_string(),
            session_id: id.to_string(),
            expected_runtime_incarnation_id: incarnation.to_string(),
            user_ids: users,
            expected_user_ids: None,
        });
        assert_eq!(*shared.borrow(), expected);
    }
    terminal.close().await.unwrap();
}

#[cfg(all(unix, feature = "host"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_share_of_a_terminal_here_asks_only_once_it_can_run() {
    let (mut runtime, _root) = registry_fixture();
    sign_in(&mut runtime, false);
    let ben = Uuid::now_v7().to_string();
    know_friends(&mut runtime, &[(&ben, "ben", "Ben Okafor")]);
    let id = running_here(&mut runtime).await;
    let incarnation = runtime.local[&id].terminal.incarnation_id;
    let (_app, _app_life) = joined(&mut runtime, Origin::App);
    let (command, command_life) = joined(&mut runtime, Origin::Command);
    let mut events = runtime.events.subscribe();
    for (expected, refusal) in [
        (
            vec![ben.clone()],
            "The sharing of this session changed. Open sharing again before you save.",
        ),
        (
            Vec::new(),
            "Remote access is still connecting. Try again when this device is online and approved.",
        ),
    ] {
        let widening = Command::ShareSession {
            request_id: Uuid::now_v7().to_string(),
            session_id: id.to_string(),
            expected_runtime_incarnation_id: incarnation.to_string(),
            user_ids: vec![ben.clone()],
            expected_user_ids: Some(expected),
        };
        runtime.command(
            &as_client(&runtime, widening),
            command,
            command_life.clone(),
            Origin::Command,
        );
        assert_eq!(
            heard_by(&mut events)
                .iter()
                .map(|(_, event)| (event["type"].as_str(), event["message"].as_str()))
                .collect::<Vec<_>>(),
            [(Some("session.error"), Some(refusal))]
        );
        assert!(runtime.approvals.is_empty());
    }
    let terminal = runtime.local.remove(&id).unwrap().terminal;
    terminal.close().await.unwrap();
    drop(terminal);
}

#[cfg(all(unix, feature = "host"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_question_counts_the_project_of_a_terminal_here_as_this_computer_keeps_it() {
    let (mut runtime, _root) = registry_fixture();
    sign_in(&mut runtime, false);
    let id = running_here(&mut runtime).await;
    let team = Uuid::now_v7();
    runtime.local.get_mut(&id).unwrap().entry.project_id = Some(team.to_string());
    let again = Command::AttachSession {
        request_id: Uuid::now_v7().to_string(),
        session_id: id.to_string(),
        expected_runtime_incarnation_id: runtime.local[&id].terminal.incarnation_id.to_string(),
        project_id: Some(team.to_string()),
    };
    assert_eq!(
        question(&runtime, &sharing::Facts::default(), &again),
        None,
        "the project that has the terminal already asks nothing, also with nothing read"
    );

    let (address, _sent) = friend_server("carl", false).await;
    let storage = tempfile::tempdir().unwrap();
    reaching(&mut runtime, &address, &storage);
    let (consumer, life) = joined(&mut runtime, Origin::Command);
    runtime.command(
        &as_client(&runtime, befriend("carl", false)),
        consumer,
        life,
        Origin::Command,
    );
    let facts = loop {
        let job = runtime.jobs.join_next().await.unwrap().unwrap();
        if let Completion::Checked { facts, .. } = job.completion {
            break facts;
        }
    };
    assert_eq!(
        facts.members.get(&team).map(|people| {
            people
                .listed
                .iter()
                .map(|member| member.handle.as_str())
                .collect::<Vec<_>>()
        }),
        Some(vec!["carl"]),
        "a friend request reads who is in the project of a terminal here, to say if the person gets it"
    );
    let terminal = runtime.local.remove(&id).unwrap().terminal;
    terminal.close().await.unwrap();
    drop(terminal);
}

#[cfg(all(unix, feature = "host"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sign_in_of_the_kodosi_command_asks_before_another_account_takes_the_terminals_here() {
    let (mut runtime, _root) = registry_fixture();
    sign_in(&mut runtime, false);
    let id = running_here(&mut runtime).await;
    runtime.terminals_owner = Some("owner".to_owned());
    let mut events = runtime.events.subscribe();
    let signing = |user: &str| {
        let (reply, answer) = oneshot::channel();
        let sign_in = crate::network::SignIn {
            user_id: user.to_owned(),
            handle: "intruder".to_owned(),
            request_id: Uuid::now_v7().to_string(),
            reply,
        };
        (sign_in, answer)
    };
    let decided = |runtime: &mut Runtime, origin: Origin, user: &str| {
        runtime.sign_in_origin = Some(origin);
        let (sign_in, mut answer) = signing(user);
        runtime.sign_in_asked(sign_in);
        answer
            .try_recv()
            .map(|answer| answer.map_err(|error| error.text().to_string()))
    };
    assert!(matches!(
        decided(&mut runtime, Origin::App, "intruder"),
        Ok(Ok(()))
    ));
    assert!(matches!(
        decided(&mut runtime, Origin::Command, "owner"),
        Ok(Ok(()))
    ));
    assert_eq!(
        decided(&mut runtime, Origin::Command, "intruder"),
        Ok(Err(
            "Close the sessions on this computer, or sign in from the Kodosi app.".to_owned()
        )),
        "a computer without the app refuses while the sessions run"
    );

    let (app, app_life) = joined(&mut runtime, Origin::App);
    let (sign_in, mut refused) = signing("intruder");
    runtime.sign_in_asked(sign_in);
    let asked = heard_by(&mut events);
    runtime.command(
        &as_client(&runtime, allow(&asked[0].1, false)),
        app,
        app_life.clone(),
        Origin::App,
    );
    assert_eq!(
        refused
            .try_recv()
            .map(|answer| answer.map_err(|error| error.text().to_string())),
        Ok(Err("You did not allow this in Kodosi.".to_owned())),
        "the owner's no ends the sign-in"
    );
    heard_by(&mut events);

    let (sign_in, mut answer) = signing("intruder");
    runtime.sign_in_asked(sign_in);
    let asked = heard_by(&mut events);
    assert_eq!(asked[0].0, Some(app));
    assert_eq!(asked[0].1["operation"], "auth.login.start");
    includes(asked[0].1["title"].as_str().unwrap(), &["intruder"]);
    includes(
        asked[0].1["message"].as_str().unwrap(),
        &["session", "account", "full control"],
    );
    assert!(
        answer.try_recv().is_err(),
        "the sign-in waits for the owner"
    );
    runtime.command(
        &as_client(&runtime, allow(&asked[0].1, true)),
        app,
        app_life,
        Origin::App,
    );
    assert!(matches!(answer.try_recv(), Ok(Ok(()))));
    let terminal = runtime.local.remove(&id).unwrap().terminal;
    terminal.close().await.unwrap();
    drop(terminal);
}

#[cfg(feature = "host")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn another_device_shares_a_terminal_of_this_computer_but_cannot_answer_its_questions() {
    let runtime = TestRuntime::new().await;
    let (session, incarnation) = runtime.create().await;
    let caller = runtime.handle.command_client(Origin::Device);
    let asked = Uuid::now_v7().to_string();
    let answer = caller
        .answer_call(
            json!({"type":"session.share","requestId":asked,"sessionId":session,
            "expectedRuntimeIncarnationId":incarnation,"userIds":[Uuid::now_v7()]}),
        )
        .await;
    assert_eq!(
        (answer["type"].as_str(), answer["requestId"].as_str()),
        (Some("session.error"), Some(asked.as_str()))
    );
    assert_eq!(
        answer["message"]["$text"],
        not_published().words(),
        "the computer that hosts the terminal shares it itself"
    );
    let answer = caller
        .answer_call(json!({"type":"sharing.answer","requestId":asked,
            "approvalId":Uuid::now_v7(),"allow":true}))
        .await;
    assert_eq!(answer["type"], "sharing.error");
    drop(caller);
    runtime.shutdown().await;
    drop(runtime);
}
