use std::sync::atomic::AtomicU64;

use super::{
    super::channel::tests::{Pipe, noise, pair, stand_in_snapshot},
    *,
};
use crate::{
    identity::keys::DeviceKeys,
    network::CheckpointCut,
    terminal::{
        Checkpoint, TERMINAL_REMOTE_IMAGE_DATA_MAX_BYTES, TERMINAL_REMOTE_IMAGE_DATA_MIN_BYTES,
    },
};

struct Terminal {
    frames: broadcast::Sender<PublishedFrame>,
    sequence: Arc<AtomicU64>,
    input: mpsc::UnboundedReceiver<Vec<u8>>,
    pictures: mpsc::UnboundedReceiver<Bytes>,
    image_budgets: mpsc::UnboundedReceiver<u64>,
    viewer: Channel<Pipe>,
    received: u64,
    heartbeat: u32,
    delay: Duration,
    served: tokio::task::JoinHandle<Result<()>>,
}

impl Terminal {
    fn write(&self, bytes: &[u8]) {
        let sequence = self.sequence.fetch_add(1, Ordering::SeqCst);
        drop(self.frames.send(PublishedFrame::Raw {
            sequence,
            bytes: Bytes::copy_from_slice(bytes),
        }));
    }

    async fn next(&mut self) -> Frame {
        loop {
            let (frame, size) = tokio::time::timeout(Duration::from_secs(5), self.viewer.receive())
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            if frame.carries_output() {
                self.received += size as u64;
            }
            match frame {
                Frame::Heartbeat { number, .. } => self.heartbeat = number,
                frame => return frame,
            }
        }
    }

    async fn acknowledge(&mut self) {
        let received = self.received;
        self.viewer.send(&Frame::Ack { received }).await.unwrap();
    }

    async fn carry(&mut self) -> Frame {
        let before = self.received;
        let frame = self.next().await;
        let bytes = self.received - before;
        tokio::time::sleep(Duration::from_micros(bytes * 1_000_000 / LINK)).await;
        self.acknowledge().await;
        frame
    }

    async fn keyframe(&mut self) -> (u64, usize) {
        let mut size = 0;
        loop {
            match self.next().await {
                Frame::Keyframe {
                    next_sequence,
                    more,
                    part,
                } => {
                    size += part.len();
                    tokio::time::sleep(self.delay).await;
                    self.acknowledge().await;
                    if !more {
                        return (next_sequence, size);
                    }
                }
                other => panic!("expected a keyframe, got {other:?}"),
            }
        }
    }

    async fn flood(&self) {
        let line = noise(4096);
        for _ in 0..200 {
            self.write(&line);
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

const VISIBLE: usize = 300;
/// Simulated viewer link bandwidth in bytes per second.
const LINK: u64 = 1024 * 1024;

fn echo_pipe() -> crate::canvas::PipeEnds {
    let (sender, mut sent) = mpsc::channel(8);
    let (answers, answered) = mpsc::channel(8);
    tokio::spawn(async move {
        while let Some(frame) = sent.recv().await {
            drop(answers.send(frame).await);
        }
    });
    crate::canvas::PipeEnds {
        sender,
        receiver: answered,
    }
}

fn busy_pipe() -> crate::canvas::PipeEnds {
    let (sender, heard) = mpsc::channel(8);
    let (frames, receiver) = mpsc::channel(8);
    tokio::spawn(async move {
        let _heard = heard;
        while frames.send(vec![7; 64 * 1024]).await.is_ok() {}
    });
    crate::canvas::PipeEnds { sender, receiver }
}

async fn terminal(snapshot_bytes: usize) -> Terminal {
    let (keys, viewer) = (
        DeviceKeys::generate().unwrap(),
        DeviceKeys::generate().unwrap(),
    );
    let (viewer, channel) = pair(&keys, &viewer).await;
    let (frames, output) = broadcast::channel(512);
    let (requests, mut received) = mpsc::channel(64);
    let sequence = Arc::new(AtomicU64::new(0));
    let (typed, input) = mpsc::unbounded_channel();
    let (pasted, pictures) = mpsc::unbounded_channel();
    let (image_budget, image_budgets) = mpsc::unbounded_channel();
    let (barrier, current) = (frames.clone(), Arc::clone(&sequence));
    tokio::spawn(async move {
        let mut saved = std::collections::HashSet::new();
        while let Some(request) = received.recv().await {
            match request {
                HostRequest::Bootstrap {
                    request_id,
                    history,
                    image_data_bytes,
                    reply,
                } => {
                    let _ = image_budget.send(image_data_bytes);
                    let body = stand_in_snapshot(if history { snapshot_bytes } else { VISIBLE });
                    let checkpoint = Checkpoint::new(body, false).unwrap();
                    drop(barrier.send(PublishedFrame::BootstrapBarrier { request_id }));
                    drop(reply.send(Ok(CheckpointCut {
                        checkpoint,
                        next_sequence: current.load(Ordering::SeqCst),
                    })));
                }
                HostRequest::Control {
                    control: TerminalControl::Input { bytes },
                    reply,
                    ..
                } => {
                    drop(typed.send(bytes));
                    drop(reply.send(Ok(json!({"accepted":true}))));
                }
                HostRequest::Control { reply, .. } => {
                    drop(reply.send(Err(Text::plain("The terminal refused the size."))));
                }
                HostRequest::Document { key, reply, .. } => {
                    let pipe = if key == "busy" {
                        busy_pipe()
                    } else {
                        echo_pipe()
                    };
                    drop(reply.send(Ok(pipe)));
                }
                HostRequest::Picture { picture, reply, .. } => {
                    let answer = match picture {
                        HostPicture::Known { digest, .. } if !saved.contains(&digest) => {
                            json!({"missing": true})
                        }
                        HostPicture::Known { .. } => json!({"accepted": true}),
                        HostPicture::Whole(picture) => {
                            saved.insert(picture.digest);
                            drop(pasted.send(picture.bytes));
                            json!({"accepted": true})
                        }
                    };
                    drop(reply.send(Ok(answer)));
                }
                _ => {}
            }
        }
    });
    let served = tokio::spawn(async move {
        let (result, channel) = {
            let mut stream = Stream::new(
                channel,
                output,
                &requests,
                Controller {
                    connection: Uuid::now_v7(),
                    authorization: CancellationToken::new(),
                },
                Finder::relay(),
                watch::channel(None).1,
            );
            (stream.serve().await, stream.channel)
        };
        channel.close().await;
        result
    });
    Terminal {
        frames,
        sequence,
        input,
        pictures,
        image_budgets,
        viewer,
        received: 0,
        heartbeat: 0,
        delay: Duration::ZERO,
        served,
    }
}

#[tokio::test]
async fn a_view_starts_with_the_current_screen_and_then_gets_output_in_order() {
    let mut terminal = terminal(100).await;
    terminal.write(b"before the view");
    let (next_sequence, _) = terminal.keyframe().await;
    assert!(next_sequence <= 1);
    let mut expected = next_sequence;
    let mut received = Vec::new();
    for word in [&b"one "[..], b"two ", b"three"] {
        terminal.write(word);
    }
    while received.len() < 3 {
        let Frame::Output {
            first_sequence,
            chunks,
        } = terminal.next().await
        else {
            panic!("output");
        };
        assert_eq!(first_sequence, expected);
        expected += chunks.len() as u64;
        received.extend(chunks.iter().map(|chunk| chunk.to_vec()));
    }
    assert_eq!(&received[received.len() - 3..].concat(), b"one two three");
}

#[tokio::test]
async fn a_write_larger_than_the_window_of_a_far_view_reaches_it_as_output() {
    let mut terminal = terminal(100).await;
    terminal.delay = Duration::from_millis(100);
    let (next_sequence, _) = terminal.keyframe().await;
    let write = noise(40 * 1024);
    terminal.write(&write);
    let Frame::Output {
        first_sequence,
        chunks,
    } = terminal.next().await
    else {
        panic!("output");
    };
    assert_eq!((first_sequence, chunks.concat()), (next_sequence, write));
}

#[tokio::test]
async fn terminal_output_goes_before_the_frames_of_a_document() {
    let mut terminal = terminal(100).await;
    terminal.keyframe().await;
    let lines = 8;
    for _ in 0..lines {
        terminal.write(&noise(1024));
    }
    let pipe = Uuid::now_v7();
    let opening = Frame::PipeOpen {
        pipe,
        key: "notes.docx".to_owned(),
        name: "Ana".to_owned(),
    };
    terminal.viewer.send(&opening).await.unwrap();
    let frame = Frame::PipeData {
        pipe,
        more: false,
        part: Bytes::from_static(b"join"),
    };
    terminal.viewer.send(&frame).await.unwrap();
    let mut seen = 0;
    loop {
        let frame = terminal.next().await;
        terminal.acknowledge().await;
        match frame {
            Frame::Output {
                first_sequence,
                chunks,
            } => seen = first_sequence + chunks.len() as u64,
            Frame::PipeData { part, .. } => {
                assert_eq!(part, Bytes::from_static(b"join"));
                break;
            }
            _ => {}
        }
    }
    assert_eq!(seen, lines);
}

#[tokio::test(start_paused = true)]
async fn while_a_person_types_the_echo_waits_behind_only_a_moment_of_a_busy_document() {
    let mut terminal = terminal(100).await;
    terminal.keyframe().await;
    let pipe = Uuid::now_v7();
    let opening = Frame::PipeOpen {
        pipe,
        key: "busy".to_owned(),
        name: "Ana".to_owned(),
    };
    terminal.viewer.send(&opening).await.unwrap();
    let mut carried = 0;
    while carried < 2 * LINK {
        if let Frame::PipeData { part, .. } = terminal.carry().await {
            carried += part.len() as u64;
        }
    }
    let mut ahead = Vec::new();
    for (offset, key) in [(0, b"l"), (1, b"s")] {
        let typed = Frame::Input {
            offset,
            heartbeat: terminal.heartbeat,
            bytes: Bytes::from_static(key),
        };
        terminal.viewer.send(&typed).await.unwrap();
        assert_eq!(terminal.input.recv().await.unwrap(), key);
        terminal.write(key);
        let mut bytes = 0;
        loop {
            match terminal.carry().await {
                Frame::Output { .. } => break,
                Frame::PipeData { part, .. } => bytes += part.len(),
                _ => {}
            }
        }
        ahead.push(bytes);
    }
    let moment = LINK / 20 + wire::PIPE_PART as u64;
    assert!(ahead[1] as u64 <= moment, "{ahead:?}");
}

#[tokio::test]
async fn a_view_that_falls_behind_gets_the_current_screen_and_not_the_backlog() {
    let mut terminal = terminal(100).await;
    terminal.delay = Duration::from_millis(100);
    let (first, _) = terminal.keyframe().await;
    assert_eq!(first, 0);
    terminal.flood().await;
    let mut expected = first;
    loop {
        let frame = terminal.next().await;
        terminal.acknowledge().await;
        match frame {
            Frame::Output {
                first_sequence,
                chunks,
            } => {
                assert_eq!(first_sequence, expected);
                expected += chunks.len() as u64;
            }
            Frame::Keyframe { next_sequence, .. } => {
                assert!(expected < 100, "{expected} chunks were delivered");
                assert_eq!(next_sequence, 200);
                expected = next_sequence;
                break;
            }
            _ => {}
        }
    }
    terminal.write(b"last");
    let Frame::Output {
        first_sequence,
        chunks,
    } = terminal.next().await
    else {
        panic!("output");
    };
    assert_eq!((first_sequence, &chunks[0][..]), (expected, &b"last"[..]));
}

#[tokio::test]
async fn a_view_gets_the_visible_screen_first_and_the_history_when_output_is_quiet() {
    let mut terminal = terminal(400_000).await;
    terminal.delay = Duration::from_millis(50);
    let (first, visible) = terminal.keyframe().await;
    assert!(visible < 1024, "the first snapshot had {visible} bytes");
    terminal.viewer.send(&Frame::Refresh).await.unwrap();
    assert_eq!(terminal.keyframe().await, (first, visible));
    terminal.flood().await;
    let mut expected = first;
    let screen = loop {
        let frame = terminal.next().await;
        terminal.acknowledge().await;
        match frame {
            Frame::Output {
                first_sequence,
                chunks,
            } => {
                assert_eq!(first_sequence, expected);
                expected += chunks.len() as u64;
            }
            Frame::Keyframe {
                next_sequence,
                more: false,
                part,
            } => {
                assert_eq!(part.len(), visible);
                break next_sequence;
            }
            other => panic!("a slow view got {other:?} in place of the visible screen"),
        }
    };
    assert_eq!(screen, 200);
    terminal.write(b"after the screen");
    let Frame::Output { first_sequence, .. } = terminal.next().await else {
        panic!("output");
    };
    assert_eq!(first_sequence, screen);
    terminal.acknowledge().await;
    let (next_sequence, exact) = terminal.keyframe().await;
    assert_eq!(next_sequence, screen + 1);
    assert!(exact > 300_000, "the exact snapshot had {exact} bytes");
}

#[tokio::test(start_paused = true)]
async fn a_snapshot_holds_the_image_pixels_that_the_link_of_the_view_carries() {
    for (delay, image_data_bytes) in [
        (
            Duration::from_millis(1),
            TERMINAL_REMOTE_IMAGE_DATA_MAX_BYTES,
        ),
        (Duration::from_secs(1), TERMINAL_REMOTE_IMAGE_DATA_MIN_BYTES),
    ] {
        let mut terminal = terminal(400_000).await;
        terminal.delay = delay;
        terminal.keyframe().await;
        let (_, exact) = terminal.keyframe().await;
        assert!(exact > 300_000, "the exact snapshot had {exact} bytes");
        terminal.viewer.send(&Frame::Refresh).await.unwrap();
        terminal.keyframe().await;
        let mut budgets = Vec::new();
        while let Ok(budget) = terminal.image_budgets.try_recv() {
            budgets.push(budget);
        }
        assert_eq!(
            budgets,
            [
                TERMINAL_REMOTE_IMAGE_DATA_MIN_BYTES,
                TERMINAL_REMOTE_IMAGE_DATA_MIN_BYTES,
                image_data_bytes
            ]
        );
    }
}

#[tokio::test]
async fn a_large_snapshot_waits_for_the_viewer_between_its_parts() {
    let mut terminal = terminal(400_000).await;
    terminal.delay = Duration::from_millis(100);
    terminal.keyframe().await;
    let mut parts = 0;
    while let Ok(Ok(Some((frame, _)))) =
        tokio::time::timeout(Duration::from_millis(1500), terminal.viewer.receive()).await
    {
        parts += usize::from(matches!(frame, Frame::Keyframe { .. }));
    }
    assert!(
        (1..=2).contains(&parts),
        "{parts} parts went without an acknowledgement"
    );
}

#[tokio::test]
async fn input_is_confirmed_in_order_and_input_out_of_order_ends_the_channel() {
    let mut terminal = terminal(100).await;
    terminal.keyframe().await;
    terminal.write(b"prompt");
    assert!(matches!(terminal.next().await, Frame::Output { .. }));
    let heartbeat = terminal.heartbeat;
    for (offset, bytes) in [(0, &b"ls"[..]), (2, b"\r")] {
        terminal
            .viewer
            .send(&Frame::Input {
                offset,
                heartbeat,
                bytes: Bytes::copy_from_slice(bytes),
            })
            .await
            .unwrap();
    }
    assert!(matches!(
        terminal.next().await,
        Frame::InputAck { offset: 2 }
    ));
    assert!(matches!(
        terminal.next().await,
        Frame::InputAck { offset: 3 }
    ));
    assert_eq!(terminal.input.recv().await.unwrap(), b"ls");
    assert_eq!(terminal.input.recv().await.unwrap(), b"\r");

    let request_id = Uuid::now_v7();
    terminal
        .viewer
        .send(&Frame::Control {
            request_id,
            control: TerminalControl::Interrupt,
        })
        .await
        .unwrap();
    let Frame::ControlResult(result) = terminal.next().await else {
        panic!("control result");
    };
    assert_eq!((result.request_id, result.accepted), (request_id, false));

    terminal
        .viewer
        .send(&Frame::Input {
            offset: 9,
            heartbeat,
            bytes: Bytes::from_static(b"x"),
        })
        .await
        .unwrap();
    assert!(terminal.served.await.unwrap().is_err());
    assert!(terminal.input.try_recv().is_err());
}

#[tokio::test(start_paused = true)]
async fn input_that_is_more_than_two_heartbeats_old_ends_the_channel_and_is_not_typed() {
    let mut terminal = terminal(400_000).await;
    terminal.keyframe().await;
    while terminal.heartbeat < 4 {
        let (frame, size) = terminal.viewer.receive().await.unwrap().unwrap();
        if frame.carries_output() {
            terminal.received += size as u64;
        }
        if let Frame::Heartbeat { number, .. } = frame {
            terminal.heartbeat = number;
        }
        terminal.acknowledge().await;
    }
    terminal
        .viewer
        .send(&Frame::Input {
            offset: 0,
            heartbeat: terminal.heartbeat - LATE_HEARTBEATS,
            bytes: Bytes::from_static(b"a"),
        })
        .await
        .unwrap();
    assert!(matches!(
        terminal.next().await,
        Frame::InputAck { offset: 1 }
    ));
    assert_eq!(terminal.input.recv().await.unwrap(), b"a");

    terminal
        .viewer
        .send(&Frame::Input {
            offset: 1,
            heartbeat: terminal.heartbeat - LATE_HEARTBEATS - 1,
            bytes: Bytes::from_static(b"b"),
        })
        .await
        .unwrap();
    assert!(terminal.served.await.unwrap().is_err());
    assert!(terminal.input.try_recv().is_err());
}

#[tokio::test(start_paused = true)]
async fn a_view_stays_while_it_answers_and_ends_once_it_falls_silent() {
    let mut terminal = terminal(100).await;
    terminal.keyframe().await;
    let mut answered = 0;
    while answered < 4 {
        let (frame, size) = terminal.viewer.receive().await.unwrap().unwrap();
        if frame.carries_output() {
            terminal.received += size as u64;
        }
        if matches!(frame, Frame::Heartbeat { .. }) {
            answered += 1;
        }
        terminal.acknowledge().await;
    }
    assert!(!terminal.served.is_finished());
    let ended = tokio::time::timeout(Duration::from_mins(2), &mut terminal.served)
        .await
        .expect("the host keeps a silent view");
    assert!(ended.unwrap().is_err());
}

#[tokio::test]
async fn the_end_reaches_the_view_after_the_output_that_waits() {
    let mut terminal = terminal(100).await;
    terminal.keyframe().await;
    terminal.write(b"goodbye");
    drop(terminal.frames.send(PublishedFrame::Closed {
        reason: Text::plain("Terminal closed."),
        final_sequence: 1,
    }));
    assert!(matches!(
        terminal.next().await,
        Frame::Output {
            first_sequence: 0,
            ..
        }
    ));
    let Frame::End(end) = terminal.next().await else {
        panic!("end");
    };
    assert_eq!(end.final_sequence, 1);
    assert!(terminal.served.await.unwrap().is_ok());
    assert!(terminal.viewer.receive().await.unwrap().is_none());
}

impl Terminal {
    async fn picture_state(&mut self) -> PictureState {
        loop {
            match self.next().await {
                Frame::PictureState(state) => return state,
                Frame::Keyframe { .. } | Frame::Output { .. } => self.acknowledge().await,
                _ => {}
            }
        }
    }

    async fn offer(&mut self, picture: &Picture, sha256: String) -> PictureState {
        let id = Uuid::now_v7();
        self.viewer
            .send(&Frame::Picture(PictureOffer {
                id,
                size: picture.bytes.len() as u64,
                sha256,
                format: picture.format,
            }))
            .await
            .unwrap();
        let state = self.picture_state().await;
        assert_eq!(state.id, id);
        state
    }

    async fn send_parts(&mut self, id: Uuid, bytes: &[u8]) -> PictureState {
        let mut offset = 0;
        for part in bytes.chunks(wire::PICTURE_PART) {
            self.viewer
                .send(&Frame::PicturePart {
                    id,
                    offset,
                    bytes: Bytes::copy_from_slice(part),
                })
                .await
                .unwrap();
            offset += part.len() as u64;
            let state = self.picture_state().await;
            assert_eq!(
                (state.step, state.received),
                (PictureStep::Receiving, offset)
            );
        }
        self.picture_state().await
    }
}

fn picture(fill: u8) -> Picture {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.resize(2 * wire::PICTURE_PART + 99, fill);
    Picture::new(Bytes::from(bytes)).unwrap()
}

#[tokio::test]
async fn a_picture_is_pasted_once_all_its_parts_arrive_and_later_again_from_its_file() {
    let mut terminal = terminal(100).await;
    terminal.keyframe().await;
    let first = picture(1);
    let asked = terminal.offer(&first, first.sha256()).await;
    assert_eq!((asked.step, asked.received), (PictureStep::Receiving, 0));
    let done = terminal.send_parts(asked.id, &first.bytes).await;
    assert_eq!(done.step, PictureStep::Pasted);
    assert_eq!(terminal.pictures.recv().await.unwrap(), first.bytes);

    let again = terminal.offer(&first, first.sha256()).await;
    assert_eq!(again.step, PictureStep::Pasted);
    assert!(terminal.pictures.try_recv().is_err());

    let damaged = picture(2);
    let asked = terminal.offer(&damaged, picture(3).sha256()).await;
    assert_eq!(asked.step, PictureStep::Receiving);
    let refused = terminal.send_parts(asked.id, &damaged.bytes).await;
    assert_eq!(
        (
            refused.step,
            refused.message.map(|message| message.to_string())
        ),
        (
            PictureStep::Refused,
            Some(text!("The picture arrived damaged. Paste it again.").to_string())
        )
    );
    assert!(terminal.pictures.try_recv().is_err());
}

/// A server that opens a device session for whoever asks and answers each other request with the
/// status and body that `answer` gives for its first line.
async fn server(answer: impl Fn(&str) -> (u16, String) + Send + 'static) -> String {
    use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let mut reader = tokio::io::BufReader::new(stream);
            let (mut first, mut length) = (String::new(), 0);
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).await.unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length: ") {
                    length = value.trim().parse().unwrap();
                }
                if first.is_empty() {
                    first = line;
                }
            }
            drop(reader.read_exact(&mut vec![0; length]).await);
            let (status, body) = if first.starts_with("GET /health/ready") {
                (200, crate::network::current_versions().to_string())
            } else if first.starts_with("POST /api/me/devices/challenge") {
                let challenge = json!({"challengeId":Uuid::now_v7(),"challengeBytes":"BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc="});
                (200, challenge.to_string())
            } else if first.starts_with("POST /api/me/device-sessions") {
                (200, json!({"session":"session"}).to_string())
            } else {
                answer(first.trim_end())
            };
            let reply = format!(
                "HTTP/1.1 {status} Answer\r\ncontent-type: application/json\r\netag: \"answer\"\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            drop(reader.get_mut().write_all(reply.as_bytes()).await);
        }
    });
    address
}

fn client(address: &str, storage: &std::path::Path) -> BackendClient {
    BackendClient::new(crate::network::BackendConfig {
        api_url: format!("{address}/").parse().unwrap(),
        issuer: address.to_owned(),
        client_id: "test".into(),
        scopes: vec![],
        data_root: storage.to_owned(),
        secret_service: "test".into(),
        isolated: true,
    })
    .unwrap()
}

/// What the server says of a terminal of `owner` on `device`, with the people that it lists.
fn published(owner: &str, device: &str, project: Option<Uuid>, listed: &[&str]) -> Value {
    json!({
        "id":Uuid::now_v7(),"incarnationId":Uuid::now_v7(),"name":"Terminal","ownerUserId":owner,"ownerName":"Owner",
        "hostDeviceId":device,"hostName":"Laptop","projectId":project,"projectName":project.map(|_| "Team"),
        "sharedWith":listed,"authorizationRevision":1,"hostOnline":true,
        "projectSequence":u64::from(project.is_some()),"hidden":false
    })
}

/// The host's side of a published terminal, with the people that the owner chose on this computer.
fn publication(published: &Value, chosen: &[&str]) -> (Publication, mpsc::Receiver<HostRequest>) {
    let dto: SessionDto = serde_json::from_value(published.clone()).unwrap();
    let info = LocalPublication {
        session_id: dto.id,
        incarnation_id: dto.incarnation_id,
        name: "Terminal".into(),
        project_id: dto.project_id,
        project_sequence: dto.project_sequence,
        shared_with: chosen.iter().map(|&user| user.to_owned()).collect(),
        restored_from: None,
    };
    let (requests, host) = mpsc::channel(1);
    let (_frames, output) = broadcast::channel(1);
    (
        Publication::new(info, requests, output, watch::channel(None).1, dto),
        host,
    )
}

#[tokio::test]
async fn a_viewer_whose_device_the_host_cannot_check_is_asked_to_try_again() {
    let storage = tempfile::tempdir().unwrap();
    let network = client("http://127.0.0.1:9", storage.path());
    network.assume_identity(crate::network::Identity {
        user_id: "owner".into(),
        device_id: "laptop".into(),
        display_name: "Owner".into(),
        enrolled: true,
    });
    let (publication, _host) = publication(
        &published("owner", "laptop", None, &["friend"]),
        &["friend"],
    );
    let credentials = network.credentials().unwrap();
    credentials.cancel.cancel();
    let refused = admit(
        &network,
        &publication,
        &credentials,
        ("friend", "phone"),
        &[1; 32],
        &Viewers::default(),
    )
    .await
    .unwrap_err();
    assert_eq!(refused.code, "busy");
}

/// The owner of a terminal on an approved laptop, with the client of that laptop. The client knows
/// the identity of the owner and of each other person in `known`.
fn owner_on_a_laptop(
    address: &str,
    storage: &std::path::Path,
    known: &[&crate::identity::pins::IdentityBundle],
) -> (
    BackendClient,
    Credentials,
    DeviceKeys,
    String,
    crate::identity::pins::IdentityBundle,
) {
    let network = client(address, storage);
    let (laptop, bundle) = crate::projects::crypto_tests::person();
    let owner = bundle.user_id.clone();
    network.assume_identity(crate::network::Identity {
        user_id: owner.clone(),
        device_id: laptop.device_id.clone(),
        display_name: "Owner".into(),
        enrolled: true,
    });
    let credentials = network.credentials().unwrap();
    for bundle in std::iter::once(&bundle).chain(known.iter().copied()) {
        let identity =
            crate::identity::pins::Pins::without_time(bundle, &bundle.root().unwrap()).unwrap();
        network.keep_identity(&credentials, &bundle.user_id, &identity, "kept".to_owned());
    }
    (network, credentials, laptop, owner, bundle)
}

/// The identity of `bundle` after its device `by` approved the device `new`.
fn approving(
    bundle: &crate::identity::pins::IdentityBundle,
    by: &DeviceKeys,
    new: &DeviceKeys,
) -> crate::identity::pins::IdentityBundle {
    use crate::identity::{
        device_cert::build_cert_for,
        pins::{CertificateEnvelope, DeviceListEnvelope},
        signed_device_list::{DeviceListEntry, SignedDeviceList, build_replacement_list},
    };
    use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
    let current =
        SignedDeviceList::parse_body(&BASE64.decode(&bundle.device_list.body).unwrap()).unwrap();
    let issued = current.issued_at_ms + 100;
    let certificate = build_cert_for(
        &bundle.user_id,
        &new.device_id,
        "Approved",
        new.signing_public(),
        &by.device_id,
        by.signing_key(),
        issued,
        None,
    )
    .unwrap();
    let mut entries = current.entries.clone();
    entries.push(DeviceListEntry {
        device_id: new.device_id.clone(),
        signer_device_id: by.device_id.clone(),
    });
    let list = build_replacement_list(
        &bundle.user_id,
        current.generation,
        &current.entries,
        entries,
        &by.device_id,
        by.signing_key(),
        issued,
        None,
    )
    .unwrap();
    let mut devices = bundle.devices.clone();
    devices.push(CertificateEnvelope {
        certificate: BASE64.encode(certificate.body_bytes),
        certificate_signature: BASE64.encode(certificate.signature),
    });
    crate::identity::pins::IdentityBundle {
        device_list: DeviceListEnvelope {
            body: BASE64.encode(list.body_bytes),
            signature: BASE64.encode(list.signature),
        },
        devices,
        ..bundle.clone()
    }
}

/// Puts into what the server says of the terminal a request to close it, which `signer` signed in
/// the name of `device`.
async fn asks_to_close(publication: &Publication, user: &str, device: &str, signer: &DeviceKeys) {
    use crate::network::{crypto, wire::CloseRequest};
    use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
    let mut dto = publication.dto.write().await;
    let preimage = crypto::terminal_close_preimage(
        &dto.owner_user_id,
        dto.id,
        dto.incarnation_id,
        user,
        device,
    )
    .unwrap();
    dto.close_request = Some(CloseRequest {
        user_id: user.to_owned(),
        device_id: device.to_owned(),
        signature: BASE64.encode(crypto::sign(signer.signing_key(), &preimage).unwrap()),
    });
}

#[tokio::test]
async fn only_a_device_with_the_key_that_the_identity_of_its_person_names_enters_a_terminal() {
    let address = server(|_| (304, String::new())).await;
    let storage = tempfile::tempdir().unwrap();
    let (network, credentials, laptop, owner, _) = owner_on_a_laptop(&address, storage.path(), &[]);
    let (publication, _host) = publication(&published(&owner, &laptop.device_id, None, &[]), &[]);
    let viewers = Viewers::default();
    let enters = async |device: &str, key: &[u8]| {
        admit(
            &network,
            &publication,
            &credentials,
            (&owner, device),
            key,
            &viewers,
        )
        .await
        .map_err(|refused| refused.code)
    };

    assert_eq!(
        enters(&laptop.device_id, laptop.signing_public()).await,
        Ok(())
    );
    let stranger = DeviceKeys::generate().unwrap();
    assert_eq!(
        enters(&laptop.device_id, stranger.signing_public()).await,
        Err("access".to_owned()),
        "a device that shows another key than its certificate is refused"
    );
    assert_eq!(
        enters(&stranger.device_id, laptop.signing_public()).await,
        Err("access".to_owned()),
        "a device that the identity does not list is refused"
    );
}

#[tokio::test]
async fn the_host_serves_a_terminal_only_while_the_server_names_this_computer_this_owner_and_this_run()
 {
    let storage = tempfile::tempdir().unwrap();
    let said = Arc::new(std::sync::Mutex::new(String::new()));
    let given = Arc::clone(&said);
    let address = server(move |_| (200, given.lock().unwrap().clone())).await;
    let (network, credentials, laptop, owner, _) = owner_on_a_laptop(&address, storage.path(), &[]);
    let terminal = published(&owner, &laptop.device_id, None, &[]);
    let (publication, _host) = publication(&terminal, &[]);

    *said.lock().unwrap() = terminal.to_string();
    current_publication(&network, &publication, &credentials)
        .await
        .unwrap();
    for (field, another) in [
        ("incarnationId", json!(Uuid::now_v7())),
        ("hostDeviceId", json!("another computer")),
        ("ownerUserId", json!("another person")),
    ] {
        let mut changed = terminal.clone();
        changed[field] = another;
        *said.lock().unwrap() = changed.to_string();
        assert!(
            matches!(
                current_publication(&network, &publication, &credentials).await,
                Err(Error::Stale)
            ),
            "{field}"
        );
    }
}

#[tokio::test]
async fn the_review_cuts_each_view_that_lost_its_access_and_keeps_the_views_while_no_answer_comes()
{
    let (_, another_account) = crate::projects::crypto_tests::person();
    let storage = tempfile::tempdir().unwrap();
    let answers = Arc::new(std::sync::Mutex::new([
        (200, String::new()),
        (304, String::new()),
    ]));
    let given = Arc::clone(&answers);
    let address = server(move |request| {
        let terminal = request.starts_with("GET /api/sessions/");
        given.lock().unwrap()[usize::from(!terminal)].clone()
    })
    .await;
    let (network, credentials, laptop, owner, _) = owner_on_a_laptop(&address, storage.path(), &[]);
    let terminal = published(&owner, &laptop.device_id, None, &["friend"]);
    let answer = |terminal: (u16, String), identity: (u16, String)| {
        *answers.lock().unwrap() = [terminal, identity];
    };
    let (publication, _host) = publication(&terminal, &[]);
    let viewers = Viewers::default();
    let view = |user: &str, device: &str, key: &[u8]| {
        let cancel = CancellationToken::new();
        viewers.lock().unwrap().insert(
            Uuid::now_v7(),
            Admitted {
                user: user.to_owned(),
                device: device.to_owned(),
                key: key.to_vec(),
                cancel: cancel.clone(),
            },
        );
        cancel
    };
    let stranger = DeviceKeys::generate().unwrap();
    let own = view(&owner, &laptop.device_id, laptop.signing_public());
    let another_key = view(&owner, &laptop.device_id, stranger.signing_public());
    let removed_device = view(&owner, &stranger.device_id, stranger.signing_public());
    let not_chosen = view("friend", "phone", &[1; 32]);

    answer((200, terminal.to_string()), (304, String::new()));
    review(&network, &publication, &credentials, &viewers)
        .await
        .unwrap();
    assert!(!own.is_cancelled());
    assert!(
        another_key.is_cancelled(),
        "a view whose device now has another key ends"
    );
    assert!(
        removed_device.is_cancelled(),
        "a view of a device that left the identity ends"
    );
    assert!(
        not_chosen.is_cancelled(),
        "a view of a person whom only the server lists ends"
    );

    for silent in [
        ((503, String::new()), (304, String::new())),
        ((200, terminal.to_string()), (503, String::new())),
    ] {
        answer(silent.0, silent.1);
        review(&network, &publication, &credentials, &viewers)
            .await
            .unwrap();
        assert!(
            !own.is_cancelled(),
            "a check that got no answer ends no view"
        );
    }

    answer(
        (200, terminal.to_string()),
        (200, serde_json::to_string(&another_account).unwrap()),
    );
    review(&network, &publication, &credentials, &viewers)
        .await
        .unwrap();
    assert!(
        own.is_cancelled(),
        "a view ends when the server gives an identity that does not hold"
    );

    answer((404, String::new()), (304, String::new()));
    assert!(
        review(&network, &publication, &credentials, &viewers)
            .await
            .is_err(),
        "a terminal that the server refuses ends the review"
    );
}

#[tokio::test]
async fn a_terminal_closes_only_on_a_request_that_a_device_of_a_person_with_access_signed() {
    let (phone, outsider) = crate::projects::crypto_tests::person();
    let storage = tempfile::tempdir().unwrap();
    let friend_identity = Arc::new(std::sync::Mutex::new(503));
    let removed = Arc::new(AtomicU64::new(0));
    let (status, deleted) = (Arc::clone(&friend_identity), Arc::clone(&removed));
    let address = server(move |request| {
        if request.starts_with("DELETE /api/sessions/") && request.contains("/close-request?") {
            deleted.fetch_add(1, Ordering::Relaxed);
            return (200, "{}".to_owned());
        }
        (*status.lock().unwrap(), String::new())
    })
    .await;
    let (network, credentials, laptop, owner, _) =
        owner_on_a_laptop(&address, storage.path(), &[&outsider]);
    let (publication, mut host) = publication(
        &published(&owner, &laptop.device_id, None, &["friend"]),
        &["friend"],
    );
    let asked = async |user: &str, device: &str, signer: &DeviceKeys| {
        asks_to_close(&publication, user, device, signer).await;
        close_when_asked(&network, &publication, &credentials)
            .await
            .unwrap();
    };

    asked("friend", "phone", &phone).await;
    assert_eq!(
        removed.load(Ordering::Relaxed),
        0,
        "a request stays while the identity of its person got no answer"
    );
    *friend_identity.lock().unwrap() = 304;
    asked("friend", "phone", &phone).await;
    assert_eq!(
        removed.load(Ordering::Relaxed),
        1,
        "a request of a person whose identity the host cannot have is removed"
    );
    asked(&outsider.user_id, &phone.device_id, &phone).await;
    assert_eq!(
        removed.load(Ordering::Relaxed),
        2,
        "a request of a person without access is removed, although their own device signed it"
    );
    asked(&owner, &laptop.device_id, &phone).await;
    assert_eq!(
        removed.load(Ordering::Relaxed),
        3,
        "a request that another key signed than the key of its device is removed"
    );
    assert!(host.try_recv().is_err());

    asked(&owner, &laptop.device_id, &laptop).await;
    assert!(matches!(
        host.try_recv(),
        Ok(HostRequest::Control {
            control: TerminalControl::Close,
            ..
        })
    ));
    assert_eq!(removed.load(Ordering::Relaxed), 3);
}

#[tokio::test]
async fn the_host_reads_the_identity_again_when_the_one_that_it_keeps_does_not_name_a_device() {
    for project in [None, Some(Uuid::now_v7())] {
        let storage = tempfile::tempdir().unwrap();
        let said = Arc::new(std::sync::Mutex::new(None::<String>));
        let given = Arc::clone(&said);
        let address = server(move |request| {
            let identity = given.lock().unwrap().clone();
            identity
                .filter(|_| request.starts_with("GET /api/me/identity"))
                .map_or_else(|| (304, String::new()), |identity| (200, identity))
        })
        .await;
        let (network, credentials, laptop, owner, bundle) =
            owner_on_a_laptop(&address, storage.path(), &[]);
        network
            .verify_bundle(&bundle, Some(bundle.root().unwrap()))
            .await
            .unwrap();
        let (publication, mut host) =
            publication(&published(&owner, &laptop.device_id, project, &[]), &[]);
        let (phone, tablet) = (
            DeviceKeys::generate().unwrap(),
            DeviceKeys::generate().unwrap(),
        );
        let viewers = Viewers::default();
        let enters = async |device: &DeviceKeys| {
            admit(
                &network,
                &publication,
                &credentials,
                (&owner, &device.device_id),
                device.signing_public(),
                &viewers,
            )
            .await
            .map_err(|refused| refused.code)
        };

        assert_eq!(enters(&phone).await, Err("access".to_owned()));
        let with_the_phone = approving(&bundle, &laptop, &phone);
        *said.lock().unwrap() = Some(serde_json::to_string(&with_the_phone).unwrap());
        assert_eq!(enters(&phone).await, Ok(()));

        let with_the_tablet = approving(&with_the_phone, &laptop, &tablet);
        *said.lock().unwrap() = Some(serde_json::to_string(&with_the_tablet).unwrap());
        asks_to_close(&publication, &owner, &tablet.device_id, &tablet).await;
        close_when_asked(&network, &publication, &credentials)
            .await
            .unwrap();
        assert!(matches!(
            host.try_recv(),
            Ok(HostRequest::Control {
                control: TerminalControl::Close,
                ..
            })
        ));
    }
}

#[tokio::test]
async fn a_person_enters_only_by_the_choice_of_the_owner_and_never_by_the_list_of_the_server() {
    let storage = tempfile::tempdir().unwrap();
    let network = client("http://127.0.0.1:9", storage.path());
    network.assume_identity(crate::network::Identity {
        user_id: "owner".into(),
        device_id: "laptop".into(),
        display_name: "Owner".into(),
        enrolled: true,
    });
    network.sign_friends(&["friend"]).await;
    let credentials = network.credentials().unwrap();
    let project = Uuid::now_v7();
    let (in_project, _host) = publication(
        &published("owner", "laptop", Some(project), &["friend", "listed"]),
        &[],
    );
    assert!(allowed(&network, &in_project, &credentials, "friend").await);
    assert!(
        !allowed(&network, &in_project, &credentials, "listed").await,
        "a member whom only the server counts as a friend stays out"
    );
    let (alone, _host) = publication(&published("owner", "laptop", None, &["friend"]), &[]);
    assert!(
        !allowed(&network, &alone, &credentials, "friend").await,
        "outside a project a friend whom only the server lists stays out"
    );
}

#[test]
fn the_status_carries_the_mark_only_with_the_state_that_it_was_made_for() {
    use crate::terminal::{ProgramState, Waiting};
    let reported = |state| {
        Some(TerminalStatus {
            program: Some("claude".to_owned()),
            state: Some(state),
            ..TerminalStatus::default()
        })
    };
    let mut shared = Shared {
        reported: reported(ProgramState::Done),
        marked: None,
        held: None,
        due: tokio::time::Instant::now(),
    };
    let sent = |shared: &Shared| serde_json::to_value(shared.wanted()).unwrap();
    assert_eq!(sent(&shared), json!({"program":"claude","state":"done"}));
    shared.held = shared.wanted();
    shared.marked = Some(Waiting::Done);
    assert!(shared.waiting());
    assert_eq!(
        sent(&shared),
        json!({"program":"claude","state":"done","attention":true})
    );
    shared.reported = reported(ProgramState::Error);
    assert_eq!(sent(&shared), json!({"program":"claude","state":"error"}));
}

fn canvas(shown: Value) -> Box<crate::canvas::Canvas> {
    Box::new(serde_json::from_value(shown).unwrap())
}

async fn next_metadata(terminal: &mut Terminal) -> TerminalMetadata {
    loop {
        if let Frame::Metadata(metadata) = terminal.next().await {
            return metadata;
        }
    }
}

#[tokio::test(start_paused = true)]
async fn what_a_canvas_shows_anew_reaches_the_view_at_once_and_its_edits_keep_the_pace() {
    let mut terminal = terminal(100).await;
    terminal.keyframe().await;
    let titled = TerminalMetadata {
        title: Some("zsh".to_owned()),
        ..TerminalMetadata::default()
    };
    drop(
        terminal
            .frames
            .send(PublishedFrame::Metadata(titled.clone())),
    );
    next_metadata(&mut terminal).await;

    let asked = tokio::time::Instant::now();
    let screen =
        json!({"sequence": 1, "screen": {"shared": true}, "open": {"key": "screen", "at": 5}});
    drop(
        terminal
            .frames
            .send(PublishedFrame::Metadata(TerminalMetadata {
                canvas: Some(canvas(screen.clone())),
                ..titled.clone()
            })),
    );
    let shown = next_metadata(&mut terminal).await;
    assert!(shown.canvas.is_some_and(|canvas| canvas.screen.is_some()));
    assert_eq!(asked.elapsed(), Duration::ZERO);

    let edited = tokio::time::Instant::now();
    let mut change = screen;
    change["sequence"] = json!(2);
    change["change"] = json!({"key": "screen", "at": 6});
    drop(
        terminal
            .frames
            .send(PublishedFrame::Metadata(TerminalMetadata {
                canvas: Some(canvas(change)),
                ..titled
            })),
    );
    next_metadata(&mut terminal).await;
    assert!(edited.elapsed() >= Duration::from_millis(500));
}
