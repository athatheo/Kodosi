use std::collections::BTreeSet;

use super::*;

pub(in crate::runtime) fn know_friends(runtime: &mut Runtime, friends: &[(&str, &str, &str)]) {
    let friends = friends
        .iter()
        .map(|(id, handle, name)| {
            json!({"userId":id,"handle":handle,"displayName":name,
            "verified":true,"identityState":"fixed","inviteNeeded":false})
        })
        .collect::<Vec<_>>();
    runtime.lists.keep(event(json!({"type":"friends.snapshot","friends":friends,"incoming":[],"outgoing":[],"blocked":[]})));
}

fn event(event: Value) -> crate::EventBody {
    serde_json::from_value(event).unwrap()
}

pub(in crate::runtime) fn signed(friends: &[(&str, &str)]) -> sharing::Friends {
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

pub(in crate::runtime) fn share(terminal: &RemoteSession, users: &[&str]) -> Command {
    Command::ShareSession {
        request_id: Uuid::now_v7().to_string(),
        session_id: terminal.id.to_string(),
        expected_runtime_incarnation_id: terminal.incarnation_id.to_string(),
        user_ids: users.iter().map(|user| (*user).to_owned()).collect(),
        expected_user_ids: terminal.shared_with.clone(),
    }
}

pub(in crate::runtime) fn allow(approval: &Value, allow: bool) -> Command {
    Command::AnswerSharing {
        request_id: Uuid::now_v7().to_string(),
        approval_id: approval["approvalId"].as_str().unwrap().to_owned(),
        allow,
    }
}

pub(in crate::runtime) fn question(
    runtime: &Runtime,
    facts: &sharing::Facts,
    command: &Command,
) -> Option<[String; 4]> {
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

pub(in crate::runtime) fn includes(words: &str, facts: &[&str]) {
    for fact in facts {
        assert!(words.contains(fact), "{fact:?} missing from {words:?}");
    }
}

pub(in crate::runtime) fn attach(terminal: &RemoteSession, project: Uuid) -> Command {
    Command::AttachSession {
        request_id: Uuid::now_v7().to_string(),
        session_id: terminal.id.to_string(),
        expected_runtime_incarnation_id: terminal.incarnation_id.to_string(),
        project_id: Some(project.to_string()),
        expected_project_id: terminal.project_id.map(|project| project.to_string()),
        expected_user_ids: terminal.shared_with.clone(),
    }
}

pub(in crate::runtime) fn befriend(username: &str, accept: bool) -> Command {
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

pub(in crate::runtime) fn trust(username: &str) -> Command {
    Command::TrustFriend {
        username: username.to_owned(),
        request_id: Uuid::now_v7().to_string(),
    }
}

pub(in crate::runtime) fn verify(username: &str, invite: String) -> Command {
    Command::VerifyFriend {
        username: username.to_owned(),
        invite,
        request_id: Uuid::now_v7().to_string(),
    }
}

pub(in crate::runtime) fn verified(
    people: &[&str],
    listed: Vec<crate::network::ProjectMember>,
) -> sharing::Membership {
    sharing::Membership {
        verified: Some(people.iter().map(|person| (*person).to_owned()).collect()),
        listed,
    }
}

pub(in crate::runtime) fn member(id: &str, handle: &str) -> crate::network::ProjectMember {
    crate::network::ProjectMember {
        user_id: id.to_owned(),
        handle: handle.to_owned(),
    }
}

pub(in crate::runtime) struct Sharing {
    runtime: Runtime,
    _root: tempfile::TempDir,
    ana: String,
    ben: String,
    terminal: RemoteSession,
    events: broadcast::Receiver<Event>,
}

pub(in crate::runtime) fn sharing_fixture() -> Sharing {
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
    let events = runtime.clients.listen();
    Sharing {
        runtime,
        _root: root,
        ana,
        ben,
        terminal,
        events,
    }
}

/// What the runtime reads before it asks the person about a request.
pub(in crate::runtime) async fn read_for(runtime: &Runtime, command: &Command) -> sharing::Facts {
    let needs = runtime.needs(command, Origin::Command).unwrap();
    sharing::read_facts(&runtime.network, needs.unwrap()).await
}

#[tokio::test]
async fn project_changes_only_apply_to_the_audience_the_owner_reviewed() {
    let Sharing {
        mut runtime,
        mut terminal,
        ben,
        ..
    } = sharing_fixture();
    let command = attach(&terminal, Uuid::now_v7());
    assert_eq!(runtime.membership_checks(&command).unwrap(), terminal.id);
    terminal.shared_with = vec![ben];
    runtime.replace_remotes(vec![terminal.clone()]);
    assert!(matches!(
        runtime.membership_checks(&command),
        Err(Error::Refused(_))
    ));

    terminal.project_id = Some(Uuid::now_v7());
    let mut detach = attach(&terminal, Uuid::now_v7());
    if let Command::AttachSession { project_id, .. } = &mut detach {
        *project_id = None;
    }
    terminal.project_id = Some(Uuid::now_v7());
    runtime.replace_remotes(vec![terminal]);
    assert!(matches!(
        runtime.membership_checks(&detach),
        Err(Error::Refused(_))
    ));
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
    let app = joined(&mut runtime, Origin::App);
    let command = joined(&mut runtime, Origin::Command);
    let widening = share(&terminal, &[&ana, &ben]);
    runtime.command(&as_client(&runtime, widening.clone()), command.clone());
    assert_eq!(
        heard_by(&mut events),
        [],
        "the question waits for what it needs"
    );
    complete_next_job(&mut runtime).await;
    let asked = heard_by(&mut events);
    assert_eq!(asked.len(), 2, "{asked:?}");
    let (question, waiting) = (&asked[0], &asked[1]);
    assert_eq!(question.0, Some(app.id), "only the app hears the question");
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
    assert_eq!(waiting.0, Some(command.id));
    assert_eq!(waiting.1["type"], "sharing.waiting");
    assert!(
        waiting.1["message"]
            .as_str()
            .is_some_and(|text| !text.is_empty())
    );
    assert!(runtime.jobs.len() == 0, "nothing runs before the answer");

    let later = Client::new(Origin::App);
    runtime.join(&later, oneshot::channel().0);
    let shown = heard_by(&mut events);
    assert_eq!(
        (shown[0].0, &shown[0].1["approvalId"]),
        (Some(later.id), &question.1["approvalId"]),
        "an app that joins later shows the question too"
    );

    runtime.command(
        &as_client(&runtime, allow(&question.1, true)),
        command.clone(),
    );
    let refused = heard_by(&mut events);
    assert_eq!(
        (refused[0].0, refused[0].1["message"].as_str()),
        (
            Some(command.id),
            Some("Only the Kodosi app can allow sharing.")
        )
    );
    assert!(runtime.jobs.len() == 0);

    runtime.command(&as_client(&runtime, allow(&question.1, true)), app.clone());
    let mut answered = heard_by(&mut events)
        .into_iter()
        .map(|(to, event)| (to, event["type"].as_str().unwrap().to_owned()))
        .collect::<Vec<_>>();
    answered.sort();
    let mut expected = vec![
        (Some(app.id), "sharing.approvalEnded".to_owned()),
        (Some(later.id), "sharing.approvalEnded".to_owned()),
        (Some(app.id), "command.done".to_owned()),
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
    assert_eq!(
        runtime.jobs.len(),
        1,
        "the allowed share goes to the computer of the terminal"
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
    let app = joined(&mut runtime, Origin::App);
    let command = joined(&mut runtime, Origin::Command);
    let ask = async |runtime: &mut Runtime, events: &mut broadcast::Receiver<Event>| {
        runtime.command(
            &as_client(runtime, share(&terminal, &[&ana, &ben])),
            command.clone(),
        );
        complete_next_job(runtime).await;
        heard_by(events).swap_remove(0).1
    };
    let ended = |events: &mut broadcast::Receiver<Event>| {
        let heard = heard_by(events);
        let outcome = heard
            .iter()
            .find(|(to, event)| *to == Some(app.id) && event["type"] == "sharing.approvalEnded")
            .map(|(_, event)| event["outcome"].clone());
        let error = heard
            .iter()
            .find(|(to, event)| *to == Some(command.id) && event["type"] == "command.error")
            .map(|(_, event)| (event["message"].clone(), event.get("cause").cloned()));
        (outcome, error)
    };

    let question = ask(&mut runtime, &mut events).await;
    runtime.command(&as_client(&runtime, allow(&question, false)), app.clone());
    assert_eq!(
        ended(&mut events),
        (
            Some(json!("refused")),
            Some((
                json!("You did not allow this in Kodosi."),
                Some(json!("declined"))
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
                Some(json!("declined"))
            ))
        )
    );

    let late = ask(&mut runtime, &mut events).await;
    tokio::time::advance(crate::protocol::APPROVAL_WAIT).await;
    runtime.command(&as_client(&runtime, allow(&late, true)), app.clone());
    assert_eq!(ended(&mut events).0, Some(json!("expired")));
    assert!(runtime.jobs.len() == 0);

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
        "changing accounts expires the request without recording an owner refusal"
    );
    assert!(!runtime.sharing.asks() && runtime.jobs.len() == 0);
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
    let command = joined(&mut runtime, Origin::Command);
    let mut sent = async |runtime: &mut Runtime, users: &[&str], origin: Origin| {
        runtime.command(
            &as_client(runtime, share(&terminal, users)),
            Client {
                origin,
                ..command.clone()
            },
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
            Some(command.id),
            json!("command.error"),
            json!(
                "Open Kodosi on this computer to approve, or start the action in Kodosi on another of your devices."
            )
        )]
    );
    assert!(!runtime.sharing.asks() && runtime.jobs.len() == 0);
    assert_eq!(
        sent(&mut runtime, &[&ana, &ben], Origin::Device).await,
        [(
            Some(command.id),
            json!("command.error"),
            json!("Only the computer that hosts this session can change it.")
        )],
        "a share from another device was asked there, and does not travel on"
    );
    assert!(runtime.jobs.len() == 0);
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
    runtime.lists.keep(event(
        json!({"type":"projects.snapshot","invitations":[],"projects":[
            {"id":release,"name":"Release","ownerUserId":"owner"},
            {"id":solo,"name":"Solo","ownerUserId":"owner"},
            {"id":team,"name":"Team","ownerUserId":"owner"},
            {"id":quiet,"name":"Quiet","ownerUserId":"owner"},
            {"id":crowded,"name":"Crowded","ownerUserId":"owner"},
            {"id":unchecked,"name":"Unchecked","ownerUserId":"owner"}]}),
    ));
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
        expected_user_ids.clear();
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
        "approval requires a prompt even when the device could not be read"
    );
    let mut events = runtime.clients.listen();
    let agent = joined(&mut runtime, Origin::Command);
    runtime.command(&as_client(&runtime, approve.clone()), agent.clone());
    assert_eq!(
        (runtime.jobs.len(), heard_by(&mut events).len()),
        (1, 0),
        "the runtime starts one job and tells nobody yet"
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
    runtime.lists.keep(event(
        json!({"type":"projects.snapshot","invitations":[],"projects":[
            {"id":team,"name":"Team","ownerUserId":"owner"},
            {"id":solo,"name":"Solo","ownerUserId":"owner"}]}),
    ));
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
    let app = joined(&mut runtime, Origin::App);
    let first = joined(&mut runtime, Origin::Command);
    let second = joined(&mut runtime, Origin::Command);
    runtime.command(
        &as_client(&runtime, share(&terminal, &[&ana, &ben])),
        first.clone(),
    );
    let accept = befriend("eve", true);
    runtime.command(&as_client(&runtime, accept.clone()), second.clone());
    let waits = heard_by(&mut events);
    assert_eq!(
        waits
            .iter()
            .map(|(to, event)| (*to, event["type"].as_str(), event["message"].as_str()))
            .collect::<Vec<_>>(),
        [(
            Some(second.id),
            Some("sharing.waiting"),
            Some("Waiting for an earlier request to end.")
        )]
    );
    assert_eq!(runtime.jobs.len(), 1, "only the first request reads");
    complete_next_job(&mut runtime).await;
    let asked = heard_by(&mut events);
    assert_eq!(asked[0].1["operation"], "session.share");
    assert!(runtime.jobs.len() == 0, "the second request still waits");

    first.lifetime.cancel();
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
        .find(|(to, event)| *to == Some(app.id) && event["type"] == "sharing.approval")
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
    let _app = joined(&mut runtime, Origin::App);
    let agent = joined(&mut runtime, Origin::Command);
    runtime.command(
        &as_client(&runtime, share(&terminal, &[&ana, &ben])),
        agent.clone(),
    );
    complete_next_job_for_an_account_that_left(&mut runtime).await;
    assert_eq!(
        heard_by(&mut events)
            .iter()
            .map(|(to, event)| (*to, event["type"].as_str()))
            .collect::<Vec<_>>(),
        [(Some(agent.id), Some("command.error"))]
    );
    assert!(!runtime.sharing.asks());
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
    let app = joined(&mut runtime, Origin::App);
    let command = joined(&mut runtime, Origin::Command);
    let team = Uuid::now_v7();
    runtime.lists.keep(event(
        json!({"type":"projects.snapshot","invitations":[],"projects":[
            {"id":team,"name":"Team","ownerUserId":"owner"}]}),
    ));
    runtime.command(
        &as_client(&runtime, attach(&terminal, team)),
        command.clone(),
    );
    assert_eq!(heard_by(&mut events), []);
    complete_next_job(&mut runtime).await;
    let unverified = heard_by(&mut events);
    assert_eq!(unverified[0].0, Some(app.id));
    includes(
        unverified[0].1["message"].as_str().unwrap(),
        &["Team", "friends", "full control"],
    );
    assert_eq!(unverified[1].1["type"], "sharing.waiting");

    runtime.command(
        &as_client(&runtime, allow(&unverified[0].1, false)),
        app.clone(),
    );
    let hidden = attach(&terminal, team);
    runtime.command(&as_client(&runtime, hidden.clone()), command.clone());
    runtime.jobs.shutdown().await;
    heard_by(&mut events);
    let requester = command.clone();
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
    let held = sharing::Held::new(&hidden, None, requester);
    runtime.checked(held, &facts(&["owner", &ben, &eve]), true);
    let asked = heard_by(&mut events);
    assert_eq!(asked[0].0, Some(app.id));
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

pub(in crate::runtime) async fn friend_server(
    carl: &str,
    asked: bool,
) -> (String, Arc<std::sync::Mutex<Vec<Value>>>) {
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

pub(in crate::runtime) fn reaching(
    runtime: &mut Runtime,
    address: &str,
    storage: &tempfile::TempDir,
) {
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
    let app = joined(&mut runtime, Origin::App);
    let command = joined(&mut runtime, Origin::Command);
    let ask =
        async |runtime: &mut Runtime, events: &mut broadcast::Receiver<Event>, username: &str| {
            runtime.command(
                &as_client(runtime, befriend(username, false)),
                command.clone(),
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
                event.get("cause")
            ))
            .collect::<Vec<_>>(),
        [(
            Some(command.id),
            Some("command.error"),
            Some("No Kodosi account has this user name."),
            None
        )],
        "a user name that cannot get a friend request ends the request at once, without a question"
    );

    let stranger = ask(&mut runtime, &mut events, "carl").await;
    let question = stranger
        .iter()
        .find(|(to, event)| *to == Some(app.id) && event["type"] == "sharing.approval")
        .map(|(_, question)| question.clone())
        .unwrap();
    assert_eq!(question["title"], "Add @carl as a friend?");
    runtime.command(&as_client(&runtime, allow(&question, true)), app.clone());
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
            .any(|(to, event)| *to == Some(app.id) && event["type"] == "sharing.approval"),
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

pub(in crate::runtime) async fn befriend_carl(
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
    runtime.lists.keep(event(
        json!({"type":"friends.snapshot","friends":[],"incoming":incoming,"outgoing":[],
            "blocked":[]}),
    ));
    let (address, sent) = friend_server(carl, asked).await;
    let storage = tempfile::tempdir().unwrap();
    reaching(&mut runtime, &address, &storage);
    let app = joined(&mut runtime, Origin::App);
    let command = joined(&mut runtime, Origin::Command);
    runtime.command(
        &as_client(&runtime, befriend(username, false)),
        command.clone(),
    );
    complete_next_job(&mut runtime).await;
    let question = heard_by(&mut events)
        .into_iter()
        .find(|(to, event)| *to == Some(app.id) && event["type"] == "sharing.approval")
        .map(|(_, question)| question)
        .unwrap();
    runtime.command(&as_client(&runtime, allow(&question, allowed)), app.clone());
    if allowed {
        complete_next_job(&mut runtime).await;
    }
    let answer = heard_by(&mut events)
        .into_iter()
        .find(|(to, event)| {
            *to == Some(command.id)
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
        (&json!("command.result"), &json!("accepted"))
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
        (&json!("command.result"), &json!("requested"))
    );
    assert_eq!(changes, [json!({"userId":carl})]);

    let (_, answer, changes, _) = befriend_carl(&carl, "carl", true, false).await;
    assert_eq!(
        (&answer["type"], &answer["cause"]),
        (&json!("command.error"), &json!("declined")),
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
        runtime.lists.keep(event(
            json!({"type":"projects.snapshot","invitations":[],"projects":[
                {"id":team,"name":"Team","ownerUserId":"owner"}]}),
        ));
        let (address, _sent) = friend_server("carl", false).await;
        let storage = tempfile::tempdir().unwrap();
        reaching(&mut runtime, &address, &storage);
        read_for(&runtime, &command(&terminal, team)).await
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
