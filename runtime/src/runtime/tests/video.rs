use super::*;

async fn watched(runtime: &mut Runtime, open: &OpenPipe) -> crate::video::VideoWatch {
    let (reply, watch) = oneshot::channel();
    runtime.watch_video(open.pipe, reply);
    watch.await.unwrap().unwrap()
}

fn picture(id: u32, kind: stream::FrameKind) -> Vec<u8> {
    let picture = stream::Encoded {
        codec: stream::Codec::H264,
        kind,
        size: [320, 200],
        mark: None,
        region: None,
        detail: None,
        data: Bytes::from_static(&[0, 0, 0, 1, 0x65]),
    };
    stream::viewer::Frame { id, picture }.encode().to_vec()
}

async fn said(requests: &mut mpsc::Receiver<crate::network::TestRemoteRequest>) -> Value {
    let message = timeout(Duration::from_secs(5), pipe_message(requests))
        .await
        .expect("timed out waiting for the viewer’s receipt or request");
    serde_json::from_slice(&message[1..]).unwrap()
}

fn acknowledged(id: u32) -> Value {
    serde_json::json!({ "type": "ack", "frame": id })
}

#[tokio::test(start_paused = true)]
async fn a_viewer_after_unwatch_cannot_decode_against_the_previous_picture() {
    use crate::video::{Shown, Took};
    use stream::FrameKind::{Delta, Key};
    let (mut runtime, _root) = registry_fixture();
    let remote = remote_session(Uuid::now_v7(), Uuid::now_v7());
    let (_view, mut requests, _updates) = open_view(&mut runtime, &remote).await;
    let video = open_pipe(&mut runtime, remote.id, "browser");
    let mut watch = watched(&mut runtime, &video).await;
    attempt_finished(&mut runtime).await;
    let frames = pipe_opened(&mut requests).await;
    timeout(Duration::from_secs(5), async {
        frames.send(picture(1, Key)).await.unwrap();
        assert_eq!(
            watch.shown.recv().await,
            Some(Shown::Frame(picture(1, Key).into()))
        );
        watch.took.send(Took::Taken).await.unwrap();
        assert_eq!(said(&mut requests).await, acknowledged(1));
        drop(watch.took);
        assert_eq!(watch.shown.recv().await, None);

        let mut next = watched(&mut runtime, &video).await;
        frames.send(picture(2, Delta)).await.unwrap();
        assert_eq!(said(&mut requests).await, json!({"type":"keyframe"}));
        assert_eq!(said(&mut requests).await, acknowledged(2));
        frames.send(picture(3, Key)).await.unwrap();
        assert_eq!(
            next.shown.recv().await,
            Some(Shown::Frame(picture(3, Key).into()))
        );
    })
    .await
    .expect("a new decoder waited on the previous viewer");
}

#[tokio::test(start_paused = true)]
async fn a_watched_video_acknowledges_each_frame_in_order_and_one_that_the_app_has_once_it_took_it()
{
    use crate::video::{Shown, Took};
    use stream::FrameKind::{Anchor, Delta, Key};
    let (mut runtime, _root) = registry_fixture();
    let remote = remote_session(Uuid::now_v7(), Uuid::now_v7());
    let (_view, mut requests, _updates) = open_view(&mut runtime, &remote).await;
    let mut video = open_pipe(&mut runtime, remote.id, "browser");
    let mut watch = watched(&mut runtime, &video).await;
    attempt_finished(&mut runtime).await;
    let frames = pipe_opened(&mut requests).await;
    assert_eq!(heard(&mut video).await.event.kind(), "pipe.opened");
    let state = b"\0{\"tabs\":[]}".to_vec();
    let sound = stream::sound::Packet {
        stream: 13,
        number: 2,
        opus: bytes::Bytes::from_static(&[0xf4, 0xff, 0xfe]),
    }
    .for_listener(13);
    for message in [
        picture(1, Key),
        sound.to_vec(),
        picture(2, Delta),
        picture(4, Delta),
        state.clone(),
        picture(5, Anchor),
    ] {
        frames.send(message).await.unwrap();
    }
    assert_eq!(
        watch.shown.recv().await,
        Some(Shown::Frame(picture(1, Key).into()))
    );
    assert_eq!(watch.shown.recv().await, Some(Shown::Sound(sound)));
    // The sound follows the frame. A marker on the same outbound pipe must
    // reach the host before any acknowledgement for the still-held frame.
    let marker = json!({"type":"marker"});
    runtime.send_frame(video.client.id, video.pipe, stream::viewer::json(&marker));
    assert_eq!(said(&mut requests).await, marker);
    watch.took.send(Took::Taken).await.unwrap();
    assert_eq!(said(&mut requests).await, acknowledged(1));
    assert_eq!(
        watch.shown.recv().await,
        Some(Shown::Frame(picture(2, Delta).into()))
    );
    watch.took.send(Took::Taken).await.unwrap();
    assert_eq!(watch.shown.recv().await, Some(Shown::Message(state.into())));
    assert_eq!(
        watch.shown.recv().await,
        Some(Shown::Frame(picture(5, Anchor).into())),
        "after the gap the anchor goes on, and the delta that the decoder cannot take does not"
    );
    watch.took.send(Took::Failed).await.unwrap();
    let mut told = Vec::new();
    for _ in 0..4 {
        told.push(said(&mut requests).await);
    }
    assert_eq!(
        told,
        [
            acknowledged(2),
            acknowledged(4),
            acknowledged(5),
            serde_json::json!({ "type": "keyframe" })
        ],
        "a decoder that cannot go on asks for a keyframe at once"
    );
    drop(frames);
}
