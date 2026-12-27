use base64::Engine as _;

use super::*;
use crate::{protocol::DraftPlace, text::Text};

struct RemoteChat {
    session: Uuid,
    pipe: OpenPipe,
    requests: mpsc::Receiver<crate::network::TestRemoteRequest>,
    frames: mpsc::Sender<Vec<u8>>,
    changes: mpsc::Receiver<SessionChange>,
    _view: (Subscription, mpsc::Sender<crate::network::RemoteUpdate>),
}

async fn open_chat(runtime: &mut Runtime) -> RemoteChat {
    let changes = changes_of(runtime);
    let remote = remote_session(Uuid::now_v7(), Uuid::now_v7());
    let (view, mut requests, updates) = open_view(runtime, &remote).await;
    let mut pipe = open_pipe(runtime, remote.id, crate::pipe::CHAT_PIPE);
    attempt_finished(runtime).await;
    let frames = pipe_opened(&mut requests).await;
    assert_eq!(heard(&mut pipe).await.event.kind(), "pipe.opened");
    RemoteChat {
        session: remote.id,
        pipe,
        requests,
        frames,
        changes,
        _view: (view, updates),
    }
}

impl RemoteChat {
    /// Sends the same words with this photo each time, and says how the message went out.
    async fn send(&mut self, runtime: &mut Runtime, photo: &std::path::Path) -> Sent {
        let request = Uuid::now_v7().to_string();
        let send = Command::ChatSend {
            request_id: request.clone(),
            pipe: self.pipe.pipe.to_string(),
            destination: Uuid::now_v7().to_string(),
            conversation: Some(crate::hex::sha256_hex(b"one")),
            draft: crate::chat::ChatDraft {
                text: "What is on it?".to_owned(),
                ..Default::default()
            },
            pictures: vec![photo.to_string_lossy().into_owned()],
            files: Vec::new(),
        };
        runtime.command(&as_client(runtime, send), self.pipe.client.clone());
        complete_next_job(runtime).await;
        Sent {
            request,
            ..self.went_out().await
        }
    }

    async fn went_out(&mut self) -> Sent {
        let message = pipe_message(&mut self.requests).await;
        let crate::chat::ChatRequest::Send { id, pictures, .. } =
            serde_json::from_slice(&message).unwrap()
        else {
            panic!("the chat sent something else");
        };
        Sent {
            request: String::new(),
            number: id,
            photo: crate::pipe::BASE64.decode(&pictures[0]).unwrap(),
        }
    }

    async fn answers(&mut self, runtime: &mut Runtime, sent: &Sent, refusal: Option<Text>) {
        self.frames
            .send(answer(&sent.number, refusal))
            .await
            .unwrap();
        runtime.change(self.changes.recv().await.unwrap());
    }

    async fn is_lost_and_comes_back(&mut self, runtime: &mut Runtime) {
        // A connection that carried something opens again at once.
        self.frames.send(b"{}".to_vec()).await.unwrap();
        self.frames = mpsc::channel(1).0;
        pipe_ended(runtime, &mut self.changes).await;
        runtime.tend_outbox();
        runtime.keep_pipes();
        attempt_finished(runtime).await;
        self.frames = pipe_opened(&mut self.requests).await;
        runtime.tend_outbox();
    }
}

struct Sent {
    request: String,
    number: String,
    photo: Vec<u8>,
}

fn answer(number: &str, refusal: Option<Text>) -> Vec<u8> {
    let id = number.to_owned();
    serde_json::to_vec(&crate::chat::ChatFrame::Sent { id, refusal }).unwrap()
}

async fn told(events: &mut broadcast::Receiver<Event>, request: &str) -> Value {
    loop {
        let event = timeout(Duration::from_secs(30), events.recv()).await;
        let event = event.expect("an answer").unwrap();
        if event.event.request_id() == Some(request) {
            let mut event = serde_json::to_value(event).unwrap();
            crate::text::render(&mut event, crate::text::Language::English);
            return event;
        }
    }
}

#[tokio::test]
async fn a_message_leaves_without_where_its_photo_was_taken_and_its_app_hears_what_the_chat_did() {
    use crate::files::picture_fixtures::{PHOTO, assert_bare};
    let (mut runtime, root) = registry_fixture();
    let mut chat = open_chat(&mut runtime).await;
    let mut events = runtime.clients.listen();
    let photo = root.path().join("photo.jpg");
    std::fs::write(&photo, PHOTO).unwrap();

    let sent = chat.send(&mut runtime, &photo).await;
    let bare = crate::files::Picture::new(sent.photo.clone().into()).unwrap();
    assert_bare(PHOTO, &bare);
    chat.answers(&mut runtime, &sent, None).await;
    let done = told(&mut events, &sent.request).await;
    assert_eq!(done["type"], "command.done");

    let sent = chat.send(&mut runtime, &photo).await;
    let away = text!("The agent takes no messages now. Send it again once it is back.");
    chat.answers(&mut runtime, &sent, Some(away.clone())).await;
    let refused = told(&mut events, &sent.request).await;
    assert_eq!(refused["type"], "command.error");
    assert_eq!(refused["cause"], "notSent");
    assert_eq!(refused["message"], away.to_string());
    assert!(
        chat.pipe.direct.try_recv().is_err(),
        "the app hears no frame of the answers"
    );
}

#[tokio::test]
async fn a_message_without_an_answer_goes_out_again_as_the_same_one_until_it_arrived() {
    let (mut runtime, root) = registry_fixture();
    let mut chat = open_chat(&mut runtime).await;
    let mut events = runtime.clients.listen();
    let photo = root.path().join("photo.jpg");
    std::fs::write(&photo, crate::files::picture_fixtures::PHOTO).unwrap();

    let first = chat.send(&mut runtime, &photo).await;
    chat.is_lost_and_comes_back(&mut runtime).await;
    let again = chat.went_out().await;
    assert_eq!(again.number, first.number);
    let by_hand = chat.send(&mut runtime, &photo).await;
    assert_eq!(by_hand.number, first.number, "a person sends it again");
    for sent in [&first, &by_hand] {
        chat.answers(&mut runtime, sent, None).await;
        let done = told(&mut events, &sent.request).await;
        assert_eq!(done["type"], "command.done");
    }

    let next = chat.send(&mut runtime, &photo).await;
    assert_ne!(next.number, first.number, "the same words again are new");
    runtime.pipes.close(chat.pipe.pipe);
    runtime.tend_outbox();
    assert_eq!(
        told(&mut events, &next.request).await["message"],
        "Kodosi couldn’t confirm delivery. You can resend this message without creating a duplicate."
    );
}

#[tokio::test]
async fn marks_go_only_to_the_agent_of_the_chosen_run_and_leave_their_sheet_once_it_has_them() {
    let (mut runtime, root) = registry_fixture();
    let remote = remote_session(Uuid::now_v7(), Uuid::now_v7());
    let (_view, mut requests, _updates) = open_view(&mut runtime, &remote).await;
    let record = &mut runtime.remotes.get_mut(remote.id).unwrap().record;
    record.program = Some("copilot".to_owned());
    record.face = Some(crate::agents::SessionFace::Chat);
    let picture = root.path().join("marked.png");
    std::fs::write(&picture, crate::files::picture_fixtures::SCREENSHOT).unwrap();
    let give = |incarnation: Uuid, text: &str| Command::CanvasMark {
        request_id: Uuid::now_v7().to_string(),
        session_id: remote.id.to_string(),
        expected_runtime_incarnation_id: incarnation.to_string(),
        key: "/work/plan.png".into(),
        pictures: vec![picture.to_string_lossy().into_owned()],
        address: None,
        strokes: serde_json::from_value(json!([1, 2])).unwrap(),
        sheet: "sheet".into(),
        text: text.into(),
    };
    for silent in ["", " "] {
        give(remote.incarnation_id, silent).validate().unwrap();
    }
    let words = " Make this red. ";
    let marks = DraftPlace::Marks {
        session_id: remote.id.to_string(),
        key: "/work/plan.png".into(),
    };
    let written = format!("{words}And this blue.");
    let written = crate::chat::ChatDraft::from(&*written);
    runtime.save_draft(&marks, written.clone()).unwrap();
    let other = runtime.mark_canvas(&give(Uuid::now_v7(), words));
    assert!(matches!(other, Err(Error::Stale)));
    assert!(requests.try_recv().is_err());

    let mut events = runtime.clients.listen();
    let [claude, copilot] = [(); 2].map(|()| Uuid::now_v7().to_string());
    let snapshot = json!({"snapshot":{"destination":claude,"revision":0,"state":"idle","facts":{"agent":"claude"},"items":[]}});
    let update = json!({"update":{"revision":1,"changes":[
        {"change":"reset","destination":copilot},
        {"change":"facts","facts":{"agent":"copilot"}},
    ]}});
    let erase = |request: crate::network::TestRemoteRequest| match request {
        crate::network::TestRemoteRequest::Control {
            control: TerminalControl::Canvas { request },
            reply,
        } => Some((request, reply)),
        _ => None,
    };
    for refusal in [Some(Text::plain("Not now.")), None] {
        let prompt = give(remote.incarnation_id, words);
        runtime.command(
            &as_client(&runtime, prompt.clone()),
            Client::new(Origin::App),
        );
        let frames = pipe_opened(&mut requests).await;
        for frame in [&snapshot, &update] {
            let frame = serde_json::to_vec(frame).unwrap();
            frames.send(frame).await.unwrap();
        }
        let sent: Value = serde_json::from_slice(&pipe_message(&mut requests).await).unwrap();
        let number = sent["id"].as_str().unwrap().to_owned();
        let words = ["do", "destination", "promptFor", "text"].map(|part| &sent[part]);
        let about = "About /work/plan.png: Make this red.";
        assert_eq!(words, ["send", &copilot, "copilot", about]);
        assert_eq!(sent["pictures"].as_array().unwrap().len(), 1);
        frames.send(answer(&number, refusal.clone())).await.unwrap();
        let done = async {
            while runtime.jobs.len() > 0 {
                complete_next_job(&mut runtime).await;
            }
        };
        let erased = async {
            while refusal.is_none() {
                let request = requests.recv().await.unwrap();
                if let Some((request, reply)) = erase(request) {
                    drop(reply.send(Ok(json!({ "answer": "done" }))));
                    return Some(request);
                }
            }
            None
        };
        let ((), erased) = tokio::join!(done, erased);
        let left = std::iter::from_fn(|| requests.try_recv().ok());
        assert_eq!(left.filter_map(erase).count(), 0);
        let taken = crate::canvas::CanvasRequest::Erase {
            key: "/work/plan.png".into(),
            sheet: "sheet".into(),
            strokes: serde_json::from_value(json!([1, 2])).unwrap(),
        };
        assert_eq!(erased, refusal.is_none().then_some(taken));
        let left = match refusal {
            Some(_) => written.clone(),
            None => "And this blue.".into(),
        };
        assert_eq!(runtime.unsent(&marks).unwrap(), left);
        let ended = if refusal.is_none() {
            "command.done"
        } else {
            "command.error"
        };
        assert_eq!(told(&mut events, prompt.request_id()).await["type"], ended);
    }
}

#[tokio::test]
async fn a_dosi_upload_only_uses_the_chosen_owners_canvas_and_wont_join_a_replacement_chat() {
    let (mut runtime, root) = registry_fixture();
    let mut remote = remote_session(Uuid::now_v7(), Uuid::now_v7());
    let device = Uuid::now_v7().to_string();
    remote.host_device_id.clone_from(&device);
    sign_in(&mut runtime, true);
    let owner = runtime.scope.user.clone().unwrap();
    let _changes = changes_of(&mut runtime);
    let path = root.path().join("chosen.txt");
    std::fs::write(&path, "selected file").unwrap();
    let send = Command::DosiSend {
        request_id: Uuid::now_v7().to_string(),
        text: "Read this.".into(),
        context: None,
        device: Some(device),
        drafted: false,
        pictures: vec![],
        files: vec![path.to_string_lossy().into_owned()],
    };
    remote.dosi = true;
    let mut friend = remote.clone();
    friend.owner_user_id = Uuid::now_v7().to_string();
    remote.owner_user_id = owner;
    let (link, mut dosi_requests, _updates) =
        crate::network::test_remote_connection(remote.clone());
    install_remote(&mut runtime, link);
    runtime.jobs.shutdown().await;
    runtime.replace_remotes(vec![friend]);
    assert!(
        runtime.dosi_command(&send).is_err(),
        "uploads to a friend’s computer must fail"
    );
    remote.dosi = false;
    runtime.replace_remotes(vec![remote.clone()]);
    assert!(
        runtime.dosi_command(&send).is_err(),
        "uploads to an ordinary terminal must fail"
    );
    remote.dosi = true;
    runtime.replace_remotes(vec![remote.clone()]);
    let mark = Command::CanvasMark {
        request_id: Uuid::now_v7().to_string(),
        session_id: remote.id.to_string(),
        expected_runtime_incarnation_id: Uuid::now_v7().to_string(),
        key: "/work/plan.png".into(),
        pictures: vec![path.to_string_lossy().into_owned()],
        address: None,
        strokes: Vec::new(),
        sheet: String::new(),
        text: String::new(),
    };
    assert!(
        matches!(runtime.mark_canvas(&mark), Err(Error::Stale)),
        "uploads to a stale canvas must fail"
    );
    let mut events = runtime.clients.listen();
    runtime.command(&as_client(&runtime, send.clone()), Client::new(Origin::App));
    let (file, reply) = timeout(Duration::from_secs(5), async {
        loop {
            if let crate::network::TestRemoteRequest::File {
                file, to, reply, ..
            } = dosi_requests.recv().await.unwrap()
            {
                assert_eq!(to, crate::network::FileUse::Dosi);
                break (file, reply);
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(&file.bytes[..], b"selected file");
    runtime.dosi.renew().unwrap();
    reply.send(Ok(Some(file.sha256()))).unwrap();
    complete_next_job(&mut runtime).await;
    let error = timeout(Duration::from_secs(5), async {
        loop {
            let event = events.recv().await.unwrap();
            if let crate::EventBody::CommandError {
                request_id,
                message,
                cause,
                ..
            } = event.event
                && request_id == send.request_id()
            {
                assert_eq!(cause, Some(crate::protocol::ErrorCause::NotSent));
                break message;
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(error, Error::Stale.text());
}

#[tokio::test]
async fn pasted_files_go_to_a_session_of_another_computer_one_after_the_other_a_photo_without_where_it_was_taken()
 {
    let (mut runtime, root) = registry_fixture();
    let remote = remote_session(Uuid::now_v7(), Uuid::now_v7());
    let (_view, mut requests, _updates) = open_view(&mut runtime, &remote).await;
    let files = [
        ("A plan.md", &b"# Plan"[..]),
        ("photo.jpg", crate::files::picture_fixtures::PHOTO),
    ];
    let paths = files
        .iter()
        .map(|(name, bytes)| {
            let path = root.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            path.to_string_lossy().into_owned()
        })
        .collect();
    let paste = Command::Paste {
        request_id: Uuid::now_v7().to_string(),
        session_id: remote.id.to_string(),
        expected_runtime_incarnation_id: remote.incarnation_id.to_string(),
        files: paths,
        pictures: vec![],
        text: "Read these".into(),
    };
    runtime.command(&as_client(&runtime, paste), Client::new(Origin::App));
    for (name, bytes) in files {
        let (file, to, reply) = loop {
            if let crate::network::TestRemoteRequest::File { file, to, reply } =
                requests.recv().await.expect("the file")
            {
                break (file, to, reply);
            }
        };
        assert_eq!(
            (file.name.as_str(), to),
            (name, crate::network::FileUse::Paste)
        );
        if name == "photo.jpg" {
            crate::files::picture_fixtures::assert_bare(
                bytes,
                &crate::files::Picture::new(file.bytes).expect("a picture"),
            );
        } else {
            assert_eq!(&file.bytes[..], bytes);
        }
        reply.send(Ok(Some(name.to_owned()))).unwrap();
    }
    let Some(crate::network::TestRemoteRequest::Control {
        control: TerminalControl::Paste { names, text },
        reply,
    }) = requests.recv().await
    else {
        panic!("expected one paste after both files")
    };
    assert_eq!(names, ["A plan.md", "photo.jpg"]);
    assert_eq!(text, "Read these");
    reply.send(Ok(json!({"accepted":true}))).unwrap();
    complete_next_job(&mut runtime).await;
}

async fn chat_frame(chat: &mut OpenPipe) -> Value {
    match chat.direct.recv().await.unwrap() {
        Direct::Frame(pipe, frame) if pipe == chat.pipe => serde_json::from_slice(&frame).unwrap(),
        other => panic!("expected a frame of the chat, not {other:?}"),
    }
}

/// The first prompt has no sender, and neither has what somebody types in the terminal or said before others came.
#[tokio::test]
async fn words_without_a_sender_are_the_owners_in_the_session_of_somebody_else() {
    let (mut runtime, _root) = registry_fixture();
    let mut chat = open_chat(&mut runtime).await;
    let owner = &runtime
        .remotes
        .get(chat.session)
        .unwrap()
        .listed
        .owner_user_id;
    let owner = json!({"id": owner, "name": "Friend"});
    let ben = json!({"id": "ben", "name": "Ben"});
    let said = |id: &str, more: Value| {
        let mut body = json!({"kind": "person", "text": "Look at it."});
        body.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        json!({"id": id, "at": 1, "body": body})
    };
    let relayed = json!({"relay": {"person": "Sam", "agent": "codex"}});
    let items = [
        said("1", json!({})),
        said("2", json!({"by": ben})),
        said("3", relayed),
    ];
    let waits = json!({"id": "4", "text": "And this."});
    for frame in [
        json!({"snapshot": {"destination": "first", "revision": 0, "state": "idle",
            "facts": {"draftKey": null}, "items": items, "queued": [waits]}}),
        json!({"update": {"revision": 1, "changes": [{"change": "insert", "index": 0, "items": items}]}}),
        json!({"update": {"revision": 2, "changes": [{"change": "item", "item": items[0]}]}}),
        json!({"update": {"revision": 3, "changes": [{"change": "queued", "queued": [waits]}]}}),
    ] {
        chat.frames
            .send(serde_json::to_vec(&frame).unwrap())
            .await
            .unwrap();
        let shown = chat_frame(&mut chat.pipe).await;
        let mut whole = frame.clone();
        for place in [
            "/snapshot/items/0/body",
            "/snapshot/queued/0",
            "/update/changes/0/items/0/body",
            "/update/changes/0/item/body",
            "/update/changes/0/queued/0",
        ] {
            if let Some(unsigned) = whole.pointer_mut(place) {
                unsigned["by"] = owner.clone();
            }
        }
        assert_eq!(shown, whole);
    }
}

#[tokio::test]
async fn an_unsent_message_comes_before_its_conversation_and_only_to_the_app() {
    for origin in [Origin::App, Origin::Command, Origin::Device] {
        let (mut runtime, _root) = registry_fixture();
        let mut changes = changes_of(&mut runtime);
        let remote = remote_session(Uuid::now_v7(), Uuid::now_v7());
        let (_view, mut requests, _updates) = open_view(&mut runtime, &remote).await;
        let mut chat = open_pipe_as(&mut runtime, remote.id, crate::pipe::CHAT_PIPE, origin);
        attempt_finished(&mut runtime).await;
        let frames = pipe_opened(&mut requests).await;
        assert_eq!(heard(&mut chat).await.event.kind(), "pipe.opened");

        let [first, second] = [&b"first"[..], b"second"].map(crate::hex::sha256_hex);
        let place = DraftPlace::chat(remote.id, &first);
        let save = |text: &str| Command::SaveDraft {
            request_id: Uuid::now_v7().to_string(),
            place: place.clone(),
            draft: crate::chat::ChatDraft {
                text: text.to_owned(),
                literal: true,
                quote: Some("Original".into()),
            },
        };
        let append = |text: &str| Command::AppendDraft {
            request_id: Uuid::now_v7().to_string(),
            place: place.clone(),
            text: text.to_owned(),
        };
        let read = Command::ReadDraft {
            request_id: Uuid::now_v7().to_string(),
            place: place.clone(),
        };
        let app = joined(&mut runtime, Origin::App);
        for command in [save("/review\n  later"), append("last words")] {
            runtime.command(&as_client(&runtime, command), app.clone());
        }
        if origin != Origin::App {
            let mut events = runtime.clients.listen();
            for command in [save("changed"), append("from outside"), read.clone()] {
                let outside = Client {
                    origin,
                    ..chat.client.clone()
                };
                runtime.command(&as_client(&runtime, command), outside);
            }
            let refused = told(&mut events, read.request_id()).await;
            assert_eq!(refused["type"], "command.error");
        }

        let names = |key: Option<&str>| json!({"update":{"revision":1,"changes":[{"change":"facts","facts":{"draftKey":key}}]}});
        // The words of a conversation, and the session's computer, cannot ask for a draft or write one.
        let says = json!({"update":{"revision":2,"changes":[{"change":"text","id":"a","text":names(Some(&second)).to_string()}]}});
        let fakes = json!({"draft":{"key":first,"draft":{"text":"from the host"}}});
        for (frame, draft) in [
            (
                json!({"snapshot":{"destination":"chat","revision":0,"state":"idle","facts":{"draftKey":first},"items":[]}}),
                Some((&first, "/review\n  later last words")),
            ),
            (names(Some(&first)), None),
            (says, None),
            (names(None), None),
            (
                names(Some(&first)),
                Some((&first, "/review\n  later last words")),
            ),
            (names(Some(&second)), Some((&second, ""))),
        ] {
            for sent in [&fakes, &frame] {
                frames
                    .send(serde_json::to_vec_pretty(sent).unwrap())
                    .await
                    .unwrap();
            }
            if let Some((key, text)) = draft.filter(|_| origin == Origin::App) {
                let named = changes.recv().await.unwrap();
                assert!(matches!(named, SessionChange::ChatNamed { .. }));
                runtime.change(named);
                let told = chat_frame(&mut chat).await;
                assert_eq!(told["draft"]["key"], **key);
                assert_eq!(told["draft"]["draft"]["text"], text);
                assert_eq!(
                    told["draft"]["draft"]["quote"].is_string(),
                    !text.is_empty()
                );
            }
            assert_eq!(chat_frame(&mut chat).await, frame);
        }
        assert!(changes.try_recv().is_err());
    }
}
