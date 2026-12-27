use super::*;

#[tokio::test(start_paused = true)]
async fn the_apps_let_a_person_type_on_through_a_short_loss_of_the_connection() {
    use crate::network::{LATE, RECONNECT_WAIT, RemoteUpdate};

    let (mut runtime, _root) = registry_fixture();
    let mut changes = changes_of(&mut runtime);
    let remote = remote_session(Uuid::now_v7(), Uuid::now_v7());
    let (_view, _old, updates) = open_view(&mut runtime, &remote).await;
    let lost = crate::text::Text::plain("connection ended");
    updates.send(RemoteUpdate::Closed(lost)).await.unwrap();
    runtime.change(changes.recv().await.unwrap());
    let seen = |runtime: &Runtime| {
        let entry = runtime.entries().remove(0);
        (entry.status, entry.stalled)
    };
    assert!(!runtime.views.losses_turned());
    assert_eq!(seen(&runtime), (SessionStatus::Running, false));
    tokio::time::advance(LATE).await;
    assert!(runtime.views.losses_turned());
    assert_eq!(seen(&runtime), (SessionStatus::Running, true));
    tokio::time::advance(RECONNECT_WAIT).await;
    assert!(runtime.views.losses_turned());
    assert_eq!(seen(&runtime), (SessionStatus::Reconnecting, false));
}

#[tokio::test]
async fn a_late_connection_that_breaks_goes_on_reconnecting() {
    use crate::network::RemoteUpdate;

    let (mut runtime, _root) = registry_fixture();
    let mut changes = changes_of(&mut runtime);
    let remote = remote_session(Uuid::now_v7(), Uuid::now_v7());
    let (_view, _old, updates) = open_view(&mut runtime, &remote).await;
    let lost = crate::text::Text::plain("connection ended");
    for update in [RemoteUpdate::Stalled(true), RemoteUpdate::Closed(lost)] {
        updates.send(update).await.unwrap();
        runtime.change(changes.recv().await.unwrap());
        assert!(runtime.entries()[0].stalled);
    }
}

#[tokio::test(start_paused = true)]
async fn a_session_that_did_not_open_goes_on_saying_why_until_somebody_asks_again() {
    let (mut runtime, _root) = registry_fixture();
    let remote = remote_session(Uuid::now_v7(), Uuid::now_v7());
    runtime.replace_remotes(vec![remote.clone()]);
    let app = Client::new(Origin::App);
    runtime.apply_for(&open_remote(remote.id), &app).unwrap();
    show(&mut runtime, &app, &[remote.id]);
    let why = crate::text::Text::plain("an older Kodosi runs there");
    connected(&mut runtime, remote.id, Err(Error::Text(why.clone())));
    let told = (ConnectionState::Offline, SessionStatus::Running, Some(why));
    assert_eq!(remote_state(&runtime, remote.id), told);
    tokio::time::advance(Duration::from_secs(60)).await;
    runtime.reconnect_views();
    let trying = runtime.views.get(remote.id).unwrap().attempt();
    assert!(trying.is_some());
    assert_eq!(remote_state(&runtime, remote.id), told);
    runtime.apply_for(&open_remote(remote.id), &app).unwrap();
    let connecting = (ConnectionState::Connecting, SessionStatus::Running, None);
    assert_eq!(remote_state(&runtime, remote.id), connecting);
}

#[tokio::test]
async fn a_lost_connection_is_no_news_and_only_words_that_nobody_can_find_show_until_new_ones_arrive()
 {
    use crate::network::{Carried, RemoteUpdate};

    let (mut runtime, _root) = registry_fixture();
    let (tx, mut changes) = mpsc::channel(16);
    runtime.changes = tx;
    let remote = remote_session(Uuid::now_v7(), Uuid::now_v7());
    let (view, _old, updates) = open_view(&mut runtime, &remote).await;
    let lost = crate::text::Text::plain("connection ended");
    updates.send(RemoteUpdate::Closed(lost)).await.unwrap();
    runtime.change(changes.recv().await.unwrap());
    assert_eq!(runtime.entries()[0].message, None);
    let app = Client::new(Origin::App);
    let open = open_remote(remote.id);
    runtime.command(&as_client(&runtime, open.clone()), app.clone());
    let (connection, _requests, updates) = crate::network::test_remote_connection(remote.clone());
    let typing = Arc::clone(&connection.typing);
    connected(&mut runtime, remote.id, Ok(connection));
    show(&mut runtime, &app, &[remote.id]);
    assert!(runtime.clients.awaits_answer(open.request_id()));
    runtime.change(changes.recv().await.unwrap());
    assert!(!runtime.clients.awaits_answer(open.request_id()));
    assert!(runtime.reconnect_due().is_none());
    assert_eq!(remote_state(&runtime, remote.id).1, SessionStatus::Running);
    updates
        .send(RemoteUpdate::WordsLost(Carried::Unknown))
        .await
        .unwrap();
    runtime.change(changes.recv().await.unwrap());
    updates.send(first_snapshot()).await.unwrap();
    let notice = runtime.entries()[0].message.clone().unwrap();
    assert!(notice.to_string().contains("unconfirmed"));
    let (reply, result) = oneshot::channel();
    runtime.input(
        remote.id,
        remote.incarnation_id,
        view.connection_id,
        Bytes::from_static(b"x"),
        Arc::new(tokio::sync::Semaphore::new(1))
            .acquire_owned()
            .await
            .unwrap(),
        Some(reply),
    );
    timeout(Duration::from_secs(5), async {
        while typing.waits() != b"x" {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert_eq!(runtime.entries()[0].message.as_ref(), Some(&notice));
    typing.arrives();
    while runtime.inputs.waits(&remote.id) {
        complete_next_job(&mut runtime).await;
    }
    result.await.unwrap().unwrap();
    assert!(runtime.entries()[0].message.is_none());
}

#[tokio::test]
async fn a_late_explicit_open_cannot_restore_an_old_terminal() {
    let (mut runtime, _root) = registry_fixture();
    let id = Uuid::now_v7();
    let old = remote_session(id, Uuid::now_v7());
    let replacement = remote_session(id, Uuid::now_v7());
    runtime.replace_remotes(vec![old.clone()]);
    let command = open_remote(id);
    runtime.command(
        &as_client(&runtime, command.clone()),
        Client::new(Origin::App),
    );
    let (attempt, _) = runtime.views.get(id).unwrap().attempt().unwrap();
    runtime.replace_remotes(vec![replacement.clone()]);
    let (late, _requests, _updates) = crate::network::test_remote_connection(old);
    runtime.connected(id, attempt, Ok(late));
    assert_eq!(runtime.remotes.run(id).unwrap(), replacement.incarnation_id);
    assert!(runtime.views.session(id).is_none());
    assert!(!runtime.clients.awaits_answer(command.request_id()));
}

#[tokio::test]
async fn only_the_owners_devices_offer_the_screen_and_only_of_a_computer_that_can_share_it() {
    let (mut runtime, _root) = registry_fixture();
    sign_in(&mut runtime, true);
    let desktop = my_terminal("studio");
    let server = my_terminal("server");
    let friends = remote_session(Uuid::now_v7(), Uuid::now_v7());
    let terminals = vec![desktop.clone(), server.clone(), friends.clone()];
    runtime.replace_remotes(terminals.clone());
    let _links = [(&desktop, true), (&server, false), (&friends, true)].map(
        |(terminal, screen_available)| {
            let (connection, requests, updates) =
                crate::network::test_remote_connection(terminal.clone());
            install_remote(&mut runtime, connection);
            let instance = runtime.views.session(terminal.id).unwrap().instance_id;
            let metadata = crate::terminal::TerminalMetadata {
                screen_available,
                ..Default::default()
            };
            runtime.change(SessionChange::There {
                id: terminal.id,
                instance,
                told: Told::Metadata(metadata),
            });
            (requests, updates)
        },
    );
    runtime.replace_remotes(terminals);
    runtime.jobs.shutdown().await;
    assert!(runtime.entry(desktop.id).unwrap().shows_screen);
    assert!(
        !runtime.entry(server.id).unwrap().shows_screen,
        "a computer that cannot share its screen, such as a server without a desktop"
    );
    assert!(
        !runtime.entry(friends.id).unwrap().shows_screen,
        "the computer of a friend"
    );
}

#[tokio::test(start_paused = true)]
async fn a_person_can_type_more_through_a_loss_than_may_wait_for_an_answer() {
    use crate::network::RemoteUpdate;

    let (mut runtime, _root) = registry_fixture();
    let mut changes = changes_of(&mut runtime);
    let remote = remote_session(Uuid::now_v7(), Uuid::now_v7());
    let (view, _old, updates) = open_view(&mut runtime, &remote).await;
    let lost = crate::text::Text::plain("connection ended");
    updates.send(RemoteUpdate::Closed(lost)).await.unwrap();
    runtime.change(changes.recv().await.unwrap());
    let room = Arc::new(tokio::sync::Semaphore::new(100));
    for key in 0..100 {
        let permit = Arc::clone(&room).try_acquire_owned().unwrap();
        runtime.input(
            remote.id,
            remote.incarnation_id,
            view.connection_id,
            Bytes::from_static(b"x"),
            permit,
            None,
        );
        if key > 0 {
            complete_next_job(&mut runtime).await;
        }
    }
    assert_eq!(runtime.entries()[0].message, None);
}

#[tokio::test(start_paused = true)]
async fn a_late_answer_about_a_window_never_brings_back_the_right_to_control_it() {
    use crate::{
        canvas::CanvasAnswer,
        desktop::{DesktopPhase, DesktopState},
        network::{TerminalControl, TestRemoteRequest, test_remote_connection},
        terminal::TerminalMetadata,
    };

    let (mut runtime, _root) = registry_fixture();
    sign_in(&mut runtime, true);
    let remote = my_terminal("studio");
    let id = remote.id;
    runtime.replace_remotes(vec![remote.clone()]);
    let app = Client::new(Origin::App);
    runtime.apply_for(&open_remote(id), &app).unwrap();
    let (connection, mut requests, _updates) = test_remote_connection(remote);
    connected(&mut runtime, id, Ok(connection));
    show(&mut runtime, &app, &[id]);
    let instance = runtime.views.session(id).unwrap().instance_id;
    let changes = |runtime: &mut Runtime, window_changes| {
        let record = TerminalMetadata {
            window_changes,
            ..Default::default()
        };
        runtime.change(SessionChange::There {
            id,
            instance,
            told: Told::Metadata(record),
        });
    };
    let window = |revision| DesktopState {
        phase: DesktopPhase::Human,
        run: Some(Uuid::nil().to_string()),
        revision: Some(revision),
        generation: revision,
        mine: true,
        ..DesktopState::default()
    };
    let listed = |runtime: &Runtime| runtime.listing(runtime.entries()).sessions.remove(0);
    let known = |runtime: &Runtime| listed(runtime).window?.revision;
    let mut question = async || {
        let asked = async {
            loop {
                if let TestRemoteRequest::Control {
                    control: TerminalControl::Canvas { .. },
                    reply,
                } = requests.recv().await.unwrap()
                {
                    break reply;
                }
            }
        };
        timeout(Duration::from_millis(100), asked).await.ok()
    };
    let answer = |revision| {
        let state = window(revision);
        serde_json::to_value(CanvasAnswer::Desktop { state }).unwrap()
    };

    changes(&mut runtime, Some(1));
    let first = question().await.unwrap();
    changes(&mut runtime, Some(3));
    assert!(question().await.is_none(), "one question at a time");
    runtime.window_answered(id, &window(3));
    first.send(Ok(answer(1))).unwrap();
    complete_next_job(&mut runtime).await;
    assert_eq!(known(&runtime), Some(3));

    runtime.change(SessionChange::There {
        id,
        instance,
        told: Told::Stalled(true),
    });
    assert!(listed(&runtime).stalled);
    assert_eq!(known(&runtime), Some(3), "it stays while an answer is late");
    runtime.follow_window_anew(id);
    assert_eq!(known(&runtime), Some(3), "it stays through a short loss");
    let anew = question().await.unwrap();
    changes(&mut runtime, None);
    anew.send(Ok(answer(3))).unwrap();
    complete_next_job(&mut runtime).await;
    assert_eq!(known(&runtime), None);
}

#[tokio::test(start_paused = true)]
async fn a_pipe_that_came_back_and_waits_to_be_asked_is_not_called_lost() {
    let (mut runtime, _root) = registry_fixture();
    let mut changes = changes_of(&mut runtime);
    let remote = remote_session(Uuid::now_v7(), Uuid::now_v7());
    let (_view, mut requests, _updates) = open_view(&mut runtime, &remote).await;
    let mut code = open_pipe(&mut runtime, remote.id, crate::pipe::CODE_PIPE);
    attempt_finished(&mut runtime).await;
    let frames = pipe_opened(&mut requests).await;
    assert_eq!(heard(&mut code).await.event.kind(), "pipe.opened");
    frames.send(b"{}".to_vec()).await.unwrap();
    assert!(matches!(code.direct.recv().await, Some(Direct::Frame(..))));
    // The session enters another checkout: its host ends the pipe and takes it again.
    drop(frames);
    pipe_ended(&mut runtime, &mut changes).await;
    runtime.keep_pipes();
    attempt_finished(&mut runtime).await;
    let frames = pipe_opened(&mut requests).await;
    assert_eq!(heard(&mut code).await.event.kind(), "pipe.opened");
    // Code replies only on request. The first reply can take time in a large
    // checkout. If the app hears "lost" here, it stops sending requests and
    // misses "opened".
    tokio::time::advance(Duration::from_secs(4)).await;
    frames.send(b"{}".to_vec()).await.unwrap();
    assert!(matches!(code.direct.recv().await, Some(Direct::Frame(..))));
}
