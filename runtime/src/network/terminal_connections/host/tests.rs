use std::sync::atomic::AtomicU64;

use super::{
    super::channel::tests::{Pipe, pair, stand_in_snapshot},
    *,
};
use crate::{identity::keys::DeviceKeys, network::CheckpointCut, terminal::Checkpoint};

struct Terminal {
    frames: broadcast::Sender<PublishedFrame>,
    sequence: Arc<AtomicU64>,
    input: mpsc::UnboundedReceiver<Vec<u8>>,
    files: mpsc::UnboundedReceiver<Bytes>,
    viewer: Channel<Pipe>,
    writer: mpsc::WeakSender<Vec<u8>>,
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
}

const VISIBLE: usize = 300;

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
    let (pasted, files) = mpsc::unbounded_channel();
    let (barrier, current) = (frames.clone(), Arc::clone(&sequence));
    tokio::spawn(async move {
        let mut saved = std::collections::HashSet::new();
        while let Some(request) = received.recv().await {
            match request {
                HostRequest::Bootstrap {
                    request_id,
                    history,
                    reply,
                    ..
                } => {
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
                HostRequest::File {
                    file, to, reply, ..
                } => {
                    let answer = match (file, to) {
                        (HostFile::Known { digest, .. }, _) if !saved.contains(&digest) => {
                            json!({"missing": true})
                        }
                        (HostFile::Known { .. }, _) => json!({"accepted": true}),
                        (HostFile::Whole(file), FileUse::Paste) => {
                            saved.insert(file.digest);
                            drop(pasted.send(file.bytes));
                            json!({"accepted": true})
                        }
                        (HostFile::Whole(file), _) => {
                            drop(pasted.send(file.bytes));
                            json!({"key": format!("/work/{}", file.name)})
                        }
                    };
                    drop(reply.send(Ok(answer)));
                }
                _ => {}
            }
        }
    });
    let writer = channel.writer().downgrade();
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
                true,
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
        files,
        viewer,
        writer,
        received: 0,
        heartbeat: 0,
        delay: Duration::ZERO,
        served,
    }
}

#[tokio::test(start_paused = true)]
async fn a_view_starts_with_the_current_screen_and_then_gets_output_in_order() {
    let mut terminal = terminal(100).await;
    let lines = (0..=256)
        .map(|i| format!("line {i}\r\n"))
        .collect::<Vec<_>>();
    terminal.write(lines[0].as_bytes());
    let (next_sequence, _) = terminal.keyframe().await;
    assert!(next_sequence <= 1);
    let mut expected = next_sequence;
    for line in &lines[1..] {
        terminal.write(line.as_bytes());
    }
    while expected < lines.len() as u64 {
        let Frame::Output {
            first_sequence,
            chunks,
        } = terminal.next().await
        else {
            panic!("output");
        };
        assert_eq!(first_sequence, expected);
        for chunk in chunks {
            assert_eq!(chunk, lines[expected as usize].as_bytes());
            expected += 1;
        }
        terminal.acknowledge().await;
    }
}

async fn stream_pair(
    requests: &mpsc::Sender<HostRequest>,
) -> (
    Channel<Pipe>,
    broadcast::Sender<PublishedFrame>,
    Stream<'_, Pipe>,
) {
    let (viewer, channel) = pair(
        &DeviceKeys::generate().unwrap(),
        &DeviceKeys::generate().unwrap(),
    )
    .await;
    let (frames, output) = broadcast::channel(4);
    let stream = Stream::new(
        channel,
        output,
        requests,
        Controller {
            connection: Uuid::now_v7(),
            authorization: CancellationToken::new(),
        },
        Finder::relay(),
        watch::channel(None).1,
        true,
    );
    (viewer, frames, stream)
}

#[tokio::test(start_paused = true)]
async fn an_interrupt_does_not_wait_for_the_host_to_prepare_a_recovery_snapshot() {
    let (requests, mut commands) = mpsc::channel(4);
    let (mut viewer, _frames, mut stream) = stream_pair(&requests).await;
    let mut serving = std::pin::pin!(stream.serve());
    assert!(futures_util::poll!(&mut serving).is_pending());
    let HostRequest::Bootstrap { reply: _held, .. } = commands.try_recv().unwrap() else {
        panic!("waiting for the snapshot")
    };
    viewer
        .send(&Frame::Input {
            offset: 0,
            heartbeat: 0,
            bytes: Bytes::from_static(b"\x03"),
        })
        .await
        .unwrap();
    assert!(futures_util::poll!(&mut serving).is_pending());
    assert!(matches!(commands.try_recv(),
        Ok(HostRequest::Control { control: TerminalControl::Input { bytes }, .. }) if bytes == b"\x03"));
}

#[tokio::test]
async fn a_browser_opened_during_a_route_change_offers_only_the_current_media_flow_once() {
    let lanes = super::super::peers::tests::local_lanes().await;
    for direct in [true, false] {
        let (requests, mut commands) = mpsc::channel(4);
        let (mut viewer, _output, mut stream) = stream_pair(&requests).await;
        stream.live = true;
        let (route, link) = watch::channel(lanes.host.media());
        stream.link = link;
        if direct {
            stream.link.mark_changed();
        }
        let pipe = Uuid::now_v7();
        stream
            .received(Frame::PipeOpen {
                pipe,
                key: crate::canvas::BROWSER_PIPE.into(),
                name: "Ada".into(),
            })
            .await
            .unwrap();
        let (_input, _frames) = answer_pipe(&mut commands).await;
        if !direct {
            assert!(matches!(
                stream.pipes.queued.front(),
                Some(Frame::MediaOffer { .. })
            ));
            route.send(None).unwrap();
        }
        let mut serving = std::pin::pin!(stream.serve());
        assert!(futures_util::poll!(&mut serving).is_pending());
        let mut offers = 0;
        while let std::task::Poll::Ready(frame) =
            futures_util::poll!(std::pin::pin!(viewer.receive()))
        {
            match frame.unwrap().unwrap().0 {
                Frame::MediaOffer { pipe: id, .. } => {
                    assert_eq!(id, pipe);
                    offers += 1;
                }
                Frame::Heartbeat { .. } => {}
                other => panic!("unexpected {other:?}"),
            }
        }
        assert_eq!(offers, usize::from(direct));
    }
}

#[tokio::test(start_paused = true)]
async fn a_canvas_file_reply_yields_to_terminal_input_and_output_between_parts() {
    use base64::Engine as _;

    let (requests, mut commands) = mpsc::channel(4);
    let (mut viewer, output, mut stream) = stream_pair(&requests).await;
    stream.live = true;
    let request_id = Uuid::now_v7();
    viewer
        .send(&Frame::Control {
            request_id,
            control: TerminalControl::Canvas {
                request: crate::canvas::CanvasRequest::Read {
                    key: "plot.png".into(),
                    revision: 1,
                    offset: 0,
                },
            },
        })
        .await
        .unwrap();
    let mut serving = std::pin::pin!(stream.serve());
    assert!(futures_util::poll!(&mut serving).is_pending());
    let HostRequest::Control { reply, .. } = commands.try_recv().unwrap() else {
        panic!("expected a canvas read")
    };
    let data = base64::engine::general_purpose::STANDARD.encode(
        super::super::channel::tests::noise(crate::canvas::PART_BYTES),
    );
    reply
        .send(Ok(json!({"answer":"part","data":data})))
        .unwrap();
    assert!(futures_util::poll!(&mut serving).is_pending());
    let mut received = 0;
    while let std::task::Poll::Ready(frame) = futures_util::poll!(std::pin::pin!(viewer.receive()))
    {
        let (frame, size) = frame.unwrap().unwrap();
        if matches!(frame, Frame::Heartbeat { .. }) {
            continue;
        }
        assert!(
            matches!(frame, Frame::CanvasPart { request_id: id, more: true, .. } if id == request_id)
        );
        assert!(
            frame.carries_output(),
            "file bytes must use the output window"
        );
        received += size as u64;
    }
    assert!(received > 0 && received < data.len() as u64);
    viewer
        .send(&Frame::Input {
            offset: 0,
            heartbeat: 0,
            bytes: Bytes::from_static(b"x"),
        })
        .await
        .unwrap();
    assert!(futures_util::poll!(&mut serving).is_pending());
    let HostRequest::Control {
        control: TerminalControl::Input { bytes },
        reply,
        ..
    } = commands.try_recv().unwrap()
    else {
        panic!("expected a keystroke before the file finished")
    };
    assert!(
        output
            .send(PublishedFrame::Raw {
                sequence: 0,
                bytes: bytes.into()
            })
            .is_ok()
    );
    reply.send(Ok(Value::Null)).unwrap();
    assert!(futures_util::poll!(&mut serving).is_pending());
    assert!(matches!(
        viewer.receive().await.unwrap().unwrap().0,
        Frame::InputAck { offset: 1 }
    ));
    viewer.send(&Frame::Ack { received }).await.unwrap();
    assert!(futures_util::poll!(&mut serving).is_pending());
    assert!(matches!(viewer.receive().await.unwrap().unwrap().0,
        Frame::Output { chunks, .. } if chunks == [Bytes::from_static(b"x")]));
}

#[tokio::test(start_paused = true)]
async fn a_busy_canvas_allows_a_due_terminal_snapshot_to_drain() {
    for live in [false, true] {
        let (requests, mut commands) = mpsc::channel(4);
        let (mut viewer, _frames, mut stream) = stream_pair(&requests).await;
        stream.live = live;
        let frames = watch_pipe(&mut stream, &mut commands, Uuid::now_v7()).await;
        frames.send(vec![1; wire::PIPE_PART * 6]).await.unwrap();
        stream.pipes.read().await;
        tokio::time::advance(EXACT_AFTER_QUIET).await;
        stream.pacer.sent(128, tokio::time::Instant::now());
        viewer.send(&Frame::Ack { received: 128 }).await.unwrap();
        let mut serving = std::pin::pin!(stream.serve());
        assert!(futures_util::poll!(&mut serving).is_pending());
        assert!(
            matches!(commands.try_recv(), Ok(HostRequest::Bootstrap { history, .. }) if history == live)
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_continuous_canvas_transfer_can_grow_past_the_initial_window() {
    let (requests, mut commands) = mpsc::channel(4);
    let (_viewer, _frames, mut stream) = stream_pair(&requests).await;
    stream.live = true;
    let frames = watch_pipe(&mut stream, &mut commands, Uuid::now_v7()).await;
    frames.send(vec![1; wire::PIPE_PART * 16]).await.unwrap();
    stream.pipes.read().await;
    let initial = stream.pacer.window();
    let mut received = 0;
    for _ in 0..5 {
        let mut budget = SEND_BURST;
        stream.send_ready(&mut budget).await.unwrap();
        tokio::time::advance(Duration::from_millis(60)).await;
        received += wire::PIPE_PART as u64;
        stream.received(Frame::Ack { received }).await.unwrap();
    }
    assert!(stream.pacer.window() > initial);
}

#[tokio::test(start_paused = true)]
async fn terminal_output_gives_a_ready_canvas_a_turn_before_the_next_burst() {
    let (requests, mut commands) = mpsc::channel(4);
    let (mut viewer, _frames, mut stream) = stream_pair(&requests).await;
    stream.live = true;
    let frames = watch_pipe(&mut stream, &mut commands, Uuid::now_v7()).await;
    frames.send(b"cursor".to_vec()).await.unwrap();
    stream.pipes.read().await;
    for sequence in 0..SEND_BURST {
        let bytes = Bytes::from(vec![1; wire::OUTPUT_FRAME / 2 + 1]);
        stream.waiting_bytes += bytes.len();
        stream.waiting.push_back(Waiting::Output {
            sequence: sequence as u64,
            bytes,
        });
    }
    let mut serving = std::pin::pin!(stream.serve());
    assert!(futures_util::poll!(&mut serving).is_pending());
    let mut seen = 0;
    for _ in 0..SEND_BURST {
        match viewer.receive().await.unwrap().unwrap().0 {
            Frame::Output { first_sequence, .. } => {
                assert_eq!(first_sequence, seen);
                seen += 1;
            }
            Frame::PipeData { part, .. } => {
                assert_eq!(part, b"cursor"[..]);
                assert!(seen > 0);
                return;
            }
            _ => panic!("unexpected frame"),
        }
    }
    panic!("no room for the canvas");
}

#[tokio::test(start_paused = true)]
async fn a_canvas_transfer_cannot_overtake_newly_published_terminal_output() {
    let (requests, mut commands) = mpsc::channel(4);
    let (mut viewer, output, mut stream) = stream_pair(&requests).await;
    stream.live = true;
    let frames = watch_pipe(&mut stream, &mut commands, Uuid::now_v7()).await;
    frames.send(vec![1; wire::PIPE_PART * 6]).await.unwrap();
    stream.pipes.read().await;
    assert!(
        output
            .send(PublishedFrame::Raw {
                sequence: 0,
                bytes: Bytes::from_static(b"echo"),
            })
            .is_ok()
    );
    let mut serving = std::pin::pin!(stream.serve());
    assert!(futures_util::poll!(&mut serving).is_pending());
    loop {
        match viewer.receive().await.unwrap().unwrap().0 {
            Frame::Heartbeat { .. } => {}
            Frame::Output {
                first_sequence: 0,
                chunks,
            } => {
                assert_eq!(chunks, [Bytes::from_static(b"echo")]);
                break;
            }
            _ => panic!("the echo must come first"),
        }
    }
}

#[tokio::test(start_paused = true)]
async fn typing_reaches_the_terminal_while_a_snapshot_or_output_is_stuck_in_the_channel() {
    for checkpoint in [true, false] {
        let host = DeviceKeys::generate().unwrap();
        let peer = DeviceKeys::generate().unwrap();
        let (mut viewer, channel) = pair(&host, &peer).await;
        let writer = channel.writer();
        let (_frames, output) = broadcast::channel(4);
        let (requests, mut commands) = mpsc::channel(4);
        let authorization = CancellationToken::new();
        let mut stream = Stream::new(
            channel,
            output,
            &requests,
            Controller {
                connection: Uuid::now_v7(),
                authorization: authorization.clone(),
            },
            Finder::relay(),
            watch::channel(None).1,
            true,
        );
        stream.live = true;
        let block = Bytes::from(super::super::channel::tests::noise(if checkpoint {
            wire::KEYFRAME_PART
        } else {
            wire::RAW_CHUNK_LIMIT
        }));
        if checkpoint {
            stream.parts.push_back(block.clone());
        } else {
            stream.waiting_bytes = block.len();
            stream.waiting.push_back(Waiting::Output {
                sequence: 0,
                bytes: block.clone(),
            });
        }

        let held = writer
            .reserve_many(writer.capacity() - usize::from(!checkpoint))
            .await
            .unwrap();
        let mut serving = std::pin::pin!(stream.serve());
        assert!(futures_util::poll!(&mut serving).is_pending());
        assert_eq!(writer.capacity(), 0);
        for (offset, key) in [(0, b'x'), (1, 3)] {
            viewer
                .send(&Frame::Input {
                    offset,
                    heartbeat: 0,
                    bytes: Bytes::from(vec![key]),
                })
                .await
                .unwrap();
            assert!(futures_util::poll!(&mut serving).is_pending());
            let HostRequest::Control {
                control: TerminalControl::Input { bytes },
                reply,
                ..
            } = commands
                .try_recv()
                .expect("typing must not wait for the viewer to read")
            else {
                panic!("expected input");
            };
            assert_eq!(bytes, [key]);
            reply.send(Ok(json!({"accepted":true}))).unwrap();
        }
        drop(held);
        assert!(futures_util::poll!(&mut serving).is_pending());
        match viewer.receive().await.unwrap().unwrap().0 {
            Frame::Keyframe {
                part, more: false, ..
            } if checkpoint => assert_eq!(part, block),
            Frame::Output {
                first_sequence: 0,
                chunks,
            } if !checkpoint => assert_eq!(chunks, [block]),
            _ => panic!("lost the pending frame"),
        }
        for expected in 1..=2 {
            assert!(matches!(viewer.receive().await.unwrap().unwrap().0,
                Frame::InputAck { offset } if offset == expected));
        }
        authorization.cancel();
        serving.await.unwrap();
    }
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

impl Terminal {
    async fn arrival(&mut self) -> FileArrival {
        loop {
            match self.next().await {
                Frame::FileArrival(arrival) => return arrival,
                Frame::Keyframe { .. } | Frame::Output { .. } => self.acknowledge().await,
                _ => {}
            }
        }
    }

    async fn offer(&mut self, file: &SentFile, sha256: String, to: FileUse) -> FileArrival {
        let id = Uuid::now_v7();
        self.viewer
            .send(&Frame::File(FileOffer {
                id,
                size: file.bytes.len() as u64,
                sha256,
                name: file.name.clone(),
                to,
                following: false,
            }))
            .await
            .unwrap();
        let arrival = self.arrival().await;
        assert_eq!(arrival.id, id);
        arrival
    }

    async fn send_parts(&mut self, id: Uuid, bytes: &[u8]) -> FileArrival {
        let mut offset = 0;
        for part in bytes.chunks(wire::FILE_PART) {
            self.viewer
                .send(&Frame::FilePart {
                    id,
                    offset,
                    bytes: Bytes::copy_from_slice(part),
                })
                .await
                .unwrap();
            offset += part.len() as u64;
            let arrival = self.arrival().await;
            assert_eq!(
                (arrival.step, arrival.received),
                (FileStep::Receiving, offset)
            );
        }
        self.arrival().await
    }
}

fn file(name: &str, fill: u8) -> SentFile {
    SentFile::new(
        Bytes::from(vec![fill; 2 * wire::FILE_PART + 99]),
        name.to_owned(),
    )
    .unwrap()
}

#[tokio::test(start_paused = true)]
async fn upload_progress_never_blocks_typing_and_the_final_receipt_follows_all_bytes() {
    let mut terminal = terminal(100).await;
    terminal.keyframe().await;
    let upload = file("log.txt", 5);
    let offer = terminal
        .offer(&upload, upload.sha256(), FileUse::Paste)
        .await;
    let writer = terminal.writer.upgrade().unwrap();
    let held = writer.reserve_many(writer.capacity()).await.unwrap();
    let mut offset = 0;
    for part in upload.bytes.chunks(wire::FILE_PART) {
        terminal
            .viewer
            .send(&Frame::FilePart {
                id: offer.id,
                offset,
                bytes: Bytes::copy_from_slice(part),
            })
            .await
            .unwrap();
        offset += part.len() as u64;
    }
    terminal
        .viewer
        .send(&Frame::Input {
            offset: 0,
            heartbeat: terminal.heartbeat,
            bytes: Bytes::from_static(b"\x03"),
        })
        .await
        .unwrap();
    let typed = tokio::time::timeout(Duration::from_secs(1), terminal.input.recv())
        .await
        .unwrap();
    assert_eq!(typed.as_deref(), Some(&b"\x03"[..]));
    assert_eq!(terminal.files.recv().await.unwrap(), upload.bytes);
    drop(held);

    let mut confirmed = 0;
    loop {
        let arrival = terminal.arrival().await;
        assert_eq!(arrival.id, offer.id);
        if arrival.step == FileStep::Done {
            assert_eq!(confirmed, offset);
            break;
        }
        assert_eq!(arrival.step, FileStep::Receiving);
        assert!(arrival.received > confirmed);
        confirmed = arrival.received;
    }
}

#[tokio::test(start_paused = true)]
async fn a_viewer_can_disconnect_while_the_host_has_no_outgoing_capacity() {
    let mut terminal = terminal(100).await;
    terminal.keyframe().await;
    let writer = terminal.writer.upgrade().unwrap();
    let _held = writer.reserve_many(writer.capacity()).await.unwrap();
    terminal.write(b"busy");
    terminal
        .viewer
        .send(&Frame::Input {
            offset: 0,
            heartbeat: terminal.heartbeat,
            bytes: Bytes::from_static(b"x"),
        })
        .await
        .unwrap();
    assert_eq!(terminal.input.recv().await.unwrap(), b"x");
    terminal.viewer.close().await;
    let result = tokio::time::timeout(Duration::from_secs(3), terminal.served)
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(result, Err(Error::Closed)));
}

#[tokio::test]
async fn a_file_is_pasted_once_all_its_parts_arrive_and_later_again_from_its_file() {
    let mut terminal = terminal(100).await;
    terminal.keyframe().await;
    let first = file("notes.txt", 1);
    assert_eq!(
        terminal
            .offer(&first, first.sha256(), FileUse::Dosi)
            .await
            .step,
        FileStep::Refused
    );
    let asked = terminal.offer(&first, first.sha256(), FileUse::Paste).await;
    assert_eq!((asked.step, asked.received), (FileStep::Receiving, 0));
    let done = terminal.send_parts(asked.id, &first.bytes).await;
    assert_eq!((done.step, done.key), (FileStep::Done, None));
    assert_eq!(terminal.files.recv().await.unwrap(), first.bytes);

    let again = terminal.offer(&first, first.sha256(), FileUse::Paste).await;
    assert_eq!(again.step, FileStep::Done);
    assert!(terminal.files.try_recv().is_err());

    let damaged = file("notes.txt", 2);
    let asked = terminal
        .offer(&damaged, file("notes.txt", 3).sha256(), FileUse::Paste)
        .await;
    assert_eq!(asked.step, FileStep::Receiving);
    let refused = terminal.send_parts(asked.id, &damaged.bytes).await;
    assert_eq!(
        (
            refused.step,
            refused.message.map(|message| message.to_string())
        ),
        (
            FileStep::Refused,
            Some(text!("The file arrived damaged. Send it again.").to_string())
        )
    );
    assert!(terminal.files.try_recv().is_err());
}

async fn server(answer: impl Fn(&str) -> (u16, Value) + Send + 'static) -> String {
    crate::network::fake_backend::serve(move |request| {
        crate::network::fake_backend::admits(&request.line).unwrap_or_else(|| answer(&request.line))
    })
    .await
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

fn published(owner: &str, device: &str, project: Option<Uuid>, listed: &[&str]) -> Value {
    json!({
        "id":Uuid::now_v7(),"incarnationId":Uuid::now_v7(),"name":"Terminal","ownerUserId":owner,"ownerName":"Owner",
        "hostDeviceId":device,"hostName":"Laptop","projectId":project,"projectName":project.map(|_| "Team"),
        "sharedWith":listed,"authorizationRevision":1,"hostOnline":true,
        "projectSequence":u64::from(project.is_some()),"hidden":false,"markedUnread":false,"dosi":false
    })
}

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
        dosi: false,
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
    let address = server(|_| (304, Value::Null)).await;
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
    let said = Arc::new(std::sync::Mutex::new(Value::Null));
    let given = Arc::clone(&said);
    let address = server(move |_| (200, given.lock().unwrap().clone())).await;
    let (network, credentials, laptop, owner, _) = owner_on_a_laptop(&address, storage.path(), &[]);
    let terminal = published(&owner, &laptop.device_id, None, &[]);
    let (publication, _host) = publication(&terminal, &[]);

    *said.lock().unwrap() = terminal.clone();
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
        *said.lock().unwrap() = changed;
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
        (200, Value::Null),
        (304, Value::Null),
    ]));
    let given = Arc::clone(&answers);
    let address = server(move |request| {
        let terminal = request.starts_with("GET /api/sessions/");
        given.lock().unwrap()[usize::from(!terminal)].clone()
    })
    .await;
    let (network, credentials, laptop, owner, _) = owner_on_a_laptop(&address, storage.path(), &[]);
    let terminal = published(&owner, &laptop.device_id, None, &["friend"]);
    let answer = |terminal: (u16, Value), identity: (u16, Value)| {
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

    answer((200, terminal.clone()), (304, Value::Null));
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
        ((503, Value::Null), (304, Value::Null)),
        ((200, terminal.clone()), (503, Value::Null)),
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
        (200, terminal.clone()),
        (200, serde_json::to_value(&another_account).unwrap()),
    );
    review(&network, &publication, &credentials, &viewers)
        .await
        .unwrap();
    assert!(
        own.is_cancelled(),
        "a view ends when the server gives an identity that does not hold"
    );

    answer((404, Value::Null), (304, Value::Null));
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
            return (200, json!({}));
        }
        (*status.lock().unwrap(), Value::Null)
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
        let said = Arc::new(std::sync::Mutex::new(None::<Value>));
        let given = Arc::clone(&said);
        let address = server(move |request| {
            let identity = given.lock().unwrap().clone();
            identity
                .filter(|_| request.starts_with("GET /api/me/identity"))
                .map_or_else(|| (304, Value::Null), |identity| (200, identity))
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
        *said.lock().unwrap() = Some(serde_json::to_value(&with_the_phone).unwrap());
        assert_eq!(enters(&phone).await, Ok(()));

        let with_the_tablet = approving(&with_the_phone, &laptop, &tablet);
        *said.lock().unwrap() = Some(serde_json::to_value(&with_the_tablet).unwrap());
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
    for (published_project, chosen_project, same_project) in [
        (None, None, false),
        (None, Some(project), false),
        (Some(project), None, false),
        (Some(project), Some(Uuid::now_v7()), false),
        (Some(project), Some(project), true),
    ] {
        for listed in [&[][..], &["friend", "listed"][..]] {
            for chosen in [&[][..], &["friend"][..]] {
                let (session, _host) = publication(
                    &published("owner", "laptop", published_project, listed),
                    chosen,
                );
                session.info.write().await.project_id = chosen_project;
                let may_enter =
                    listed.contains(&"friend") && (chosen.contains(&"friend") || same_project);
                assert_eq!(
                    allowed(&network, &session, &credentials, "friend").await,
                    may_enter
                );
                assert!(!allowed(&network, &session, &credentials, "listed").await);
                session.info.write().await.dosi = true;
                assert!(!allowed(&network, &session, &credentials, "friend").await);
                assert!(allowed(&network, &session, &credentials, "owner").await);
            }
        }
    }
}

#[tokio::test]
async fn an_unapproved_host_refuses_to_publish_without_calling_the_server() {
    let storage = tempfile::tempdir().unwrap();
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = Arc::clone(&calls);
    let address = server(move |_| {
        counted.fetch_add(1, Ordering::Relaxed);
        (403, json!({"error": "This device is not approved."}))
    })
    .await;
    let network = client(&address, storage.path());
    network.assume_identity(crate::network::Identity {
        user_id: "owner".into(),
        device_id: "laptop".into(),
        display_name: "Owner".into(),
        enrolled: false,
    });
    let generation = network.generation();
    for project in [None, Some(Uuid::now_v7())] {
        for members in [&[][..], &["friend"][..]] {
            let (session, _host) =
                publication(&published("owner", "laptop", project, members), members);
            let session = Arc::new(session);
            let mut output = session.output.lock().await.take().unwrap();
            for _ in 0..3 {
                let result = run(&network, &session, &mut output, generation).await;
                assert!(matches!(result, Err(Error::EnrollmentRequired)));
            }
        }
    }
    assert_eq!(calls.load(Ordering::Relaxed), 0);
}

struct CanvasView {
    viewer: Channel<Pipe>,
    _place: crate::canvas::Place,
    _folder: tempfile::TempDir,
    _changes: mpsc::Receiver<crate::terminal::SessionChange>,
    served: tokio::task::JoinHandle<Result<()>>,
}

impl CanvasView {
    async fn next(&mut self) -> Frame {
        loop {
            let frame = tokio::time::timeout(Duration::from_secs(5), self.viewer.receive())
                .await
                .unwrap()
                .unwrap()
                .unwrap()
                .0;
            if !matches!(frame, Frame::Heartbeat { .. }) {
                return frame;
            }
        }
    }

    async fn ask(&mut self, control: TerminalControl) -> Frame {
        let request_id = Uuid::now_v7();
        let asked = Frame::Control {
            request_id,
            control,
        };
        self.viewer.send(&asked).await.unwrap();
        loop {
            match self.next().await {
                Frame::Metadata(_) => {}
                answer => return answer,
            }
        }
    }
}

const CANVAS_OWNER: &str = "01992e43-53db-7040-8e02-f6ebf4149b28";

async fn canvas_view(user: &str) -> CanvasView {
    let (keys, viewer) = (
        DeviceKeys::generate().unwrap(),
        DeviceKeys::generate().unwrap(),
    );
    let (viewer, channel) = pair(&keys, &viewer).await;
    let folder = tempfile::tempdir().unwrap();
    let services = crate::canvas::CanvasServices::new(folder.path(), true, watch::channel(None).1);
    let id = Uuid::now_v7();
    let canvas = crate::canvas::CanvasHandle::spawn(id, folder.path(), services);
    let (told, _changes) = mpsc::channel(8);
    let place = crate::canvas::Place::open(
        id,
        kodosi_os::fs::canonicalize(folder.path()).unwrap(),
        canvas,
        told,
    );
    let (requests, output) = (place.host_requests.clone(), place.output());
    let connection = Uuid::now_v7();
    requests
        .send(HostRequest::ResetPresence {
            owner: Some(CANVAS_OWNER.to_owned()),
        })
        .await
        .unwrap();
    requests
        .send(HostRequest::Connected {
            connection_id: connection,
            user_id: user.to_owned(),
            device_id: Uuid::now_v7().to_string(),
            lifetime: CancellationToken::new(),
        })
        .await
        .unwrap();
    let served = tokio::spawn(async move {
        let (result, channel) = {
            let mut stream = Stream::new(
                channel,
                output,
                &requests,
                Controller {
                    connection,
                    authorization: CancellationToken::new(),
                },
                Finder::relay(),
                watch::channel(None).1,
                false,
            );
            (stream.serve().await, stream.channel)
        };
        channel.close().await;
        result
    });
    CanvasView {
        viewer,
        _place: place,
        _folder: folder,
        _changes: _changes,
        served,
    }
}

#[tokio::test]
async fn a_canvas_with_no_terminal_answers_for_its_canvas_and_refuses_the_work_of_a_terminal() {
    let mut view = canvas_view(CANVAS_OWNER).await;
    let removal = TerminalControl::Canvas {
        request: crate::canvas::CanvasRequest::Remove { keys: Vec::new() },
    };
    assert!(matches!(
        view.ask(removal).await,
        Frame::ControlValue { .. }
    ));
    let Frame::ControlResult(refused) = view.ask(TerminalControl::Interrupt).await else {
        panic!("an answer to the interrupt");
    };
    assert!(!refused.accepted);
    view.viewer.send(&Frame::Refresh).await.unwrap();
    assert!(view.served.await.unwrap().is_err());
}

#[tokio::test]
async fn only_the_owner_can_stage_an_attachment_on_dosis_channel() {
    let file = SentFile::new(
        Bytes::from_static(b"the actual shared file"),
        "agenda.txt".into(),
    )
    .unwrap();
    for (user, accepted) in [(CANVAS_OWNER, true), ("another person", false)] {
        let mut view = canvas_view(user).await;
        let id = Uuid::now_v7();
        view.viewer
            .send(&Frame::File(FileOffer {
                id,
                size: file.bytes.len() as u64,
                sha256: file.sha256(),
                name: file.name.clone(),
                to: FileUse::Dosi,
                following: false,
            }))
            .await
            .unwrap();
        while !matches!(
            view.next().await,
            Frame::FileArrival(FileArrival {
                step: FileStep::Receiving,
                ..
            })
        ) {}
        view.viewer
            .send(&Frame::FilePart {
                id,
                offset: 0,
                bytes: file.bytes.clone(),
            })
            .await
            .unwrap();
        let arrival = loop {
            if let Frame::FileArrival(answer) = view.next().await
                && answer.step != FileStep::Receiving
            {
                break answer;
            }
        };
        let path = view
            ._folder
            .path()
            .join("attachments")
            .join(CANVAS_OWNER)
            .join(file.sha256())
            .join(&file.name);
        if accepted {
            assert_eq!(arrival.step, FileStep::Done, "{:?}", arrival.message);
            assert_eq!(arrival.key.as_deref(), Some(file.sha256().as_str()));
            assert_eq!(std::fs::read(path).unwrap(), file.bytes);
        } else {
            assert_eq!(arrival.step, FileStep::Refused);
            assert!(!path.exists());
        }
    }
}

async fn canvas_stream(requests: &mpsc::Sender<HostRequest>) -> Stream<'_, Pipe> {
    let (_, channel) = pair(
        &DeviceKeys::generate().unwrap(),
        &DeviceKeys::generate().unwrap(),
    )
    .await;
    Stream::new(
        channel,
        broadcast::channel(4).1,
        requests,
        Controller {
            connection: Uuid::now_v7(),
            authorization: CancellationToken::new(),
        },
        Finder::relay(),
        watch::channel(None).1,
        false,
    )
}

async fn answer_pipe(
    requests: &mut mpsc::Receiver<HostRequest>,
) -> (mpsc::Receiver<Vec<u8>>, mpsc::Sender<Vec<u8>>) {
    let HostRequest::Document { reply, .. } = requests.recv().await.unwrap() else {
        panic!("open canvas")
    };
    let (sender, commands) = mpsc::channel(4);
    let (frames, receiver) = mpsc::channel(4);
    reply
        .send(Ok(crate::canvas::PipeEnds { sender, receiver }))
        .unwrap();
    (commands, frames)
}

#[tokio::test(start_paused = true)]
async fn closing_a_pipe_while_opening_drains_accepted_input_and_releases_idle_output() {
    let (requests, mut commands) = mpsc::channel(4);
    let mut stream = canvas_stream(&requests).await;
    let pipe = Uuid::now_v7();
    stream
        .received(Frame::PipeOpen {
            pipe,
            key: "document".into(),
            name: "Ada".into(),
        })
        .await
        .unwrap();
    stream
        .pipes
        .accept(pipe, false, Bytes::from_static(b"last edit"))
        .unwrap();
    stream.received(Frame::PipeClose { pipe }).await.unwrap();
    let (mut edits, frames) = answer_pipe(&mut commands).await;
    assert_eq!(edits.recv().await.unwrap(), b"last edit");
    assert!(edits.recv().await.is_none());
    tokio::time::timeout(Duration::from_secs(1), frames.closed())
        .await
        .expect("idle producer kept alive after close");
}

#[tokio::test]
async fn closing_a_pipe_discards_only_its_unsent_parts_and_offers() {
    let (requests, mut commands) = mpsc::channel(4);
    let mut stream = canvas_stream(&requests).await;
    let pipe = Uuid::now_v7();
    let other = Uuid::now_v7();
    let output = watch_pipe(&mut stream, &mut commands, pipe).await;
    output.send(b"late".to_vec()).await.unwrap();
    stream.pipes.read().await;
    stream.pipes.queued.extend([
        Frame::MediaOffer { pipe, flow: 4 },
        Frame::PipeClose { pipe: other },
    ]);
    stream.received(Frame::PipeClose { pipe }).await.unwrap();
    assert!(matches!(stream.pipes.take(), Some(Frame::PipeClose { pipe }) if pipe == other));
    assert!(stream.pipes.take().is_none());
}

async fn watch_pipe(
    stream: &mut Stream<'_, Pipe>,
    requests: &mut mpsc::Receiver<HostRequest>,
    pipe: Uuid,
) -> mpsc::Sender<Vec<u8>> {
    stream
        .received(Frame::PipeOpen {
            pipe,
            key: "document".into(),
            name: "Ada".into(),
        })
        .await
        .unwrap();
    let (_, frames) = answer_pipe(requests).await;
    frames
}

#[tokio::test]
async fn a_large_transfer_yields_to_another_canvas_between_parts() {
    let (requests, mut commands) = mpsc::channel(4);
    let mut stream = canvas_stream(&requests).await;
    let large = Uuid::now_v7();
    let small = Uuid::now_v7();
    let first = watch_pipe(&mut stream, &mut commands, large).await;
    first.send(vec![4; wire::PIPE_PART * 8]).await.unwrap();
    stream.pipes.read().await;
    let second = watch_pipe(&mut stream, &mut commands, small).await;
    second.send(b"cursor".to_vec()).await.unwrap();
    stream.pipes.read().await;
    assert!(
        matches!(stream.pipes.take(), Some(Frame::PipeData { pipe, more:true, .. }) if pipe == large)
    );
    assert!(
        matches!(stream.pipes.take(), Some(Frame::PipeData { pipe, more:false, .. }) if pipe == small)
    );
    stream
        .received(Frame::PipeClose { pipe: large })
        .await
        .unwrap();
    assert!(stream.pipes.take().is_none());
}

#[tokio::test(start_paused = true)]
async fn reopening_drops_the_old_producer_and_sends_the_last_reply_before_close() {
    let (requests, mut commands) = mpsc::channel(4);
    let mut stream = canvas_stream(&requests).await;
    let pipe = Uuid::now_v7();
    let old = watch_pipe(&mut stream, &mut commands, pipe).await;
    old.send(b"stale".to_vec()).await.unwrap();
    stream.pipes.read().await;
    let current = watch_pipe(&mut stream, &mut commands, pipe).await;
    tokio::time::timeout(Duration::from_secs(1), old.closed())
        .await
        .unwrap();
    current.send(b"saved".to_vec()).await.unwrap();
    drop(current);
    stream.pipes.read().await;
    assert!(
        matches!(stream.pipes.take(), Some(Frame::PipeData { pipe: id, more:false, part }) if id == pipe && part == b"saved"[..])
    );
    stream.pipes.read().await;
    assert!(matches!(stream.pipes.take(), Some(Frame::PipeClose { pipe:id }) if id == pipe));
    assert!(stream.pipes.take().is_none());
}

#[tokio::test(start_paused = true)]
async fn a_cancelled_empty_open_releases_the_pending_request() {
    let (requests, mut commands) = mpsc::channel(4);
    let mut stream = canvas_stream(&requests).await;
    let pipe = Uuid::now_v7();
    stream
        .received(Frame::PipeOpen {
            pipe,
            key: "document".into(),
            name: "Ada".into(),
        })
        .await
        .unwrap();
    let HostRequest::Document { mut reply, .. } = commands.recv().await.unwrap() else {
        panic!("open canvas")
    };
    stream.received(Frame::PipeClose { pipe }).await.unwrap();
    tokio::time::timeout(Duration::from_secs(1), reply.closed())
        .await
        .unwrap();
    assert!(stream.pipes.take().is_none());
}

#[tokio::test(start_paused = true)]
async fn typing_and_other_canvases_progress_while_a_busy_canvas_is_waiting_for_acknowledgements() {
    let mut terminal = terminal(100).await;
    terminal.keyframe().await;
    let busy = Uuid::now_v7();
    let doc = Uuid::now_v7();
    terminal
        .viewer
        .send(&Frame::PipeOpen {
            pipe: busy,
            key: "busy".into(),
            name: "Ada".into(),
        })
        .await
        .unwrap();
    for _ in 0..2 {
        assert!(matches!(terminal.next().await, Frame::PipeData { pipe, .. } if pipe == busy));
    }
    terminal
        .viewer
        .send(&Frame::PipeOpen {
            pipe: doc,
            key: "echo".into(),
            name: "Ada".into(),
        })
        .await
        .unwrap();
    terminal
        .viewer
        .send(&Frame::PipeData {
            pipe: doc,
            more: false,
            part: Bytes::from_static(b"edit"),
        })
        .await
        .unwrap();
    terminal
        .viewer
        .send(&Frame::Input {
            offset: 0,
            heartbeat: terminal.heartbeat,
            bytes: Bytes::from_static(b"\x03"),
        })
        .await
        .unwrap();
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(1), terminal.input.recv())
            .await
            .unwrap()
            .unwrap(),
        b"\x03"
    );
    terminal.acknowledge().await;
    let mut pieces = 0;
    loop {
        match terminal.next().await {
            Frame::PipeData {
                pipe,
                part,
                more: false,
            } if pipe == doc => {
                assert_eq!(part, b"edit"[..]);
                break;
            }
            Frame::PipeData { pipe, .. } if pipe == busy => {
                pieces += 1;
                assert!(pieces <= SEND_BURST, "busy canvas starved the edit");
            }
            Frame::InputAck { offset: 1 } => {}
            other => panic!("unexpected {other:?}"),
        }
        terminal.acknowledge().await;
    }
    terminal
        .viewer
        .send(&Frame::PipeClose { pipe: busy })
        .await
        .unwrap();
}
