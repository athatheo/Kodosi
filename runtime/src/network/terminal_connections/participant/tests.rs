use super::{
    super::channel::tests::{Pipe, pair, stand_in_snapshot},
    *,
};
use crate::{identity::keys::DeviceKeys, terminal::Checkpoint};

struct View {
    host: Channel<Pipe>,
    commands: mpsc::Sender<RemoteRequest>,
    updates: mpsc::Receiver<RemoteUpdate>,
    ended: tokio::task::JoinHandle<(Result<()>, Text)>,
}

async fn view() -> View {
    view_of(true).await
}

async fn view_of(terminal: bool) -> View {
    let (host, viewer) = (
        DeviceKeys::generate().unwrap(),
        DeviceKeys::generate().unwrap(),
    );
    let (channel, host) = pair(&host, &viewer).await;
    let (commands, requests) = mpsc::channel(128);
    let (updates_tx, updates) = mpsc::channel(128);
    let ended = drive(Viewer::new(
        channel,
        requests,
        updates_tx,
        Finder::relay(),
        (
            watch::channel(false).1,
            watch::channel(Path::Relay).1,
            watch::channel(None).1,
        ),
        terminal,
    ));
    View {
        host,
        commands,
        updates,
        ended,
    }
}

fn drive<T: Transport + 'static>(
    mut viewer: Viewer<T>,
) -> tokio::task::JoinHandle<(Result<()>, Text)> {
    tokio::spawn(async move {
        let timer = tokio::time::sleep_until(tokio::time::Instant::now());
        tokio::pin!(timer);
        let mut trust = tokio::time::interval(Duration::from_hours(1));
        loop {
            if let Err(error) = viewer.step(timer.as_mut(), &mut trust).await {
                viewer.settle(&error);
                let reason = viewer.unconfirmed(Text::plain("Lost."));
                return (Err(error), reason);
            }
        }
    })
}

impl View {
    async fn keyframe(&mut self, next_sequence: u64, bytes: usize) -> u64 {
        let checkpoint = Checkpoint::new(stand_in_snapshot(bytes), false).unwrap();
        let parts = wire::snapshot_parts(&checkpoint).unwrap();
        let last = parts.len() - 1;
        let mut sent = 0;
        for (at, part) in parts.into_iter().enumerate() {
            sent += self
                .host
                .send(&Frame::Keyframe {
                    next_sequence,
                    more: at < last,
                    part,
                })
                .await
                .unwrap() as u64;
        }
        sent
    }

    async fn sent_by_view(&mut self) -> Frame {
        tokio::time::timeout(Duration::from_secs(5), self.host.receive())
            .await
            .unwrap()
            .unwrap()
            .unwrap()
            .0
    }

    async fn input(&self, bytes: &[u8]) -> Result<Value> {
        let (reply, response) = oneshot::channel();
        self.commands
            .send(RemoteRequest::Control {
                control: TerminalControl::Input {
                    bytes: bytes.to_vec(),
                },
                reply,
            })
            .await
            .unwrap();
        tokio::time::timeout(Duration::from_secs(5), response)
            .await
            .unwrap()
            .unwrap()
    }
}

#[tokio::test(start_paused = true)]
async fn a_short_output_tail_is_acknowledged_within_one_batch_interval() {
    let mut view = view().await;
    let initial = view.keyframe(7, 200).await;
    assert!(matches!(
        view.updates.recv().await,
        Some(RemoteUpdate::Checkpoint { .. })
    ));
    assert!(matches!(view.sent_by_view().await, Frame::Ack { received } if received == initial));
    let start = tokio::time::Instant::now();
    let mut total = initial;
    for sequence in 7..=8 {
        total += view
            .host
            .send(&Frame::Output {
                first_sequence: sequence,
                chunks: vec![Bytes::from_static(b"a")],
            })
            .await
            .unwrap() as u64;
        assert!(matches!(
            view.updates.recv().await,
            Some(RemoteUpdate::Raw { .. })
        ));
    }
    assert!(matches!(view.sent_by_view().await, Frame::Ack { received } if received == total));
    assert!(start.elapsed() <= Duration::from_millis(21));
}

#[tokio::test]
async fn a_view_installs_each_whole_snapshot_and_acknowledges_what_it_received() {
    let mut view = view().await;
    let sent = view.keyframe(7, 100_000).await;
    let Some(RemoteUpdate::Checkpoint {
        checkpoint,
        next_sequence: 7,
    }) = view.updates.recv().await
    else {
        panic!("snapshot");
    };
    assert_eq!(checkpoint.snapshot().len(), 100_000);
    let mut acknowledged = 0;
    while let Ok(frame) =
        tokio::time::timeout(Duration::from_millis(300), view.host.receive()).await
    {
        let Some((Frame::Ack { received }, _)) = frame.unwrap() else {
            panic!("acknowledgement");
        };
        assert!(received > acknowledged);
        acknowledged = received;
    }
    assert!(sent > 100_000);
    assert_eq!(acknowledged, sent);

    view.host
        .send(&Frame::Output {
            first_sequence: 7,
            chunks: vec![Bytes::from_static(b"a"), Bytes::from_static(b"b")],
        })
        .await
        .unwrap();
    assert!(matches!(
        view.updates.recv().await,
        Some(RemoteUpdate::Raw { sequence: 7, .. })
    ));
    assert!(matches!(
        view.updates.recv().await,
        Some(RemoteUpdate::Raw { sequence: 8, .. })
    ));
    assert!(matches!(view.sent_by_view().await, Frame::Ack { .. }));

    view.keyframe(40, 200).await;
    assert!(matches!(
        view.updates.recv().await,
        Some(RemoteUpdate::Resync)
    ));
    assert!(matches!(
        view.updates.recv().await,
        Some(RemoteUpdate::Checkpoint {
            next_sequence: 40,
            ..
        })
    ));
}

#[tokio::test]
async fn a_view_refuses_a_snapshot_that_does_not_end() {
    let (host, viewer) = (
        DeviceKeys::generate().unwrap(),
        DeviceKeys::generate().unwrap(),
    );
    let (channel, _host) = pair(&host, &viewer).await;
    let (_commands, requests) = mpsc::channel(1);
    let (updates, _updates) = mpsc::channel(1);
    let mut viewer = Viewer::new(
        channel,
        requests,
        updates,
        Finder::relay(),
        (
            watch::channel(false).1,
            watch::channel(Path::Relay).1,
            watch::channel(None).1,
        ),
        true,
    );
    viewer.snapshot_sequence = Some(1);
    viewer.snapshot = vec![0; wire::PACKED_SNAPSHOT_LIMIT - wire::KEYFRAME_PART / 2];
    let part = Frame::Keyframe {
        next_sequence: 1,
        more: true,
        part: Bytes::from(vec![0; wire::KEYFRAME_PART]),
    };
    assert!(viewer.frame(part, 0).await.is_err());
}

#[tokio::test]
async fn input_goes_at_once_in_order_and_waits_only_when_too_much_is_not_confirmed() {
    let mut view = view().await;
    assert!(view.input(b"early").await.is_err());
    view.keyframe(0, 200).await;
    view.updates.recv().await.unwrap();
    assert!(matches!(view.sent_by_view().await, Frame::Ack { .. }));
    view.host
        .send(&Frame::Heartbeat {
            number: 4,
            next_sequence: 0,
        })
        .await
        .unwrap();
    assert!(matches!(view.sent_by_view().await, Frame::Ack { .. }));

    view.input(b"ls").await.unwrap();
    view.input(b"\r").await.unwrap();
    assert!(matches!(
        view.sent_by_view().await,
        Frame::Input { offset: 0, heartbeat: 4, bytes } if &bytes[..] == b"ls"
    ));
    assert!(matches!(
        view.sent_by_view().await,
        Frame::Input { offset: 2, .. }
    ));

    let block = vec![b'x'; 32 * 1024];
    view.input(&block).await.unwrap();
    view.input(&block).await.unwrap();
    let (reply, mut held) = oneshot::channel();
    view.commands
        .send(RemoteRequest::Control {
            control: TerminalControl::Input {
                bytes: b"z".to_vec(),
            },
            reply,
        })
        .await
        .unwrap();
    for offset in [3, 3 + 32 * 1024] {
        assert!(matches!(
            view.sent_by_view().await,
            Frame::Input { offset: at, bytes, .. } if at == offset && bytes.as_ref() == block
        ));
    }
    view.host
        .send(&Frame::Heartbeat {
            number: 5,
            next_sequence: 0,
        })
        .await
        .unwrap();
    assert!(matches!(view.sent_by_view().await, Frame::Ack { .. }));
    assert!(matches!(
        held.try_recv(),
        Err(oneshot::error::TryRecvError::Empty)
    ));
    view.host
        .send(&Frame::InputAck {
            offset: 3 + 64 * 1024,
        })
        .await
        .unwrap();
    assert!(
        tokio::time::timeout(Duration::from_secs(5), held)
            .await
            .unwrap()
            .unwrap()
            .is_ok()
    );
    assert!(matches!(
        view.sent_by_view().await,
        Frame::Input { offset, heartbeat: 5, bytes } if offset == 3 + 64 * 1024 && bytes.as_ref() == b"z"
    ));
}

#[cfg(feature = "host")]
#[tokio::test(start_paused = true)]
async fn interleaved_canvas_reads_complete_only_their_own_request() {
    let mut view = view_of(false).await;
    let mut reads = Vec::new();
    for key in ["cedar.png", "dune.png"] {
        let (reply, response) = oneshot::channel();
        view.commands
            .send(RemoteRequest::Control {
                control: TerminalControl::Canvas {
                    request: crate::canvas::CanvasRequest::Read {
                        key: key.into(),
                        revision: 1,
                        offset: 0,
                    },
                },
                reply,
            })
            .await
            .unwrap();
        let Frame::Control { request_id, .. } = view.sent_by_view().await else {
            panic!("expected a read")
        };
        let value = json!({"answer":"stale","key":key,"revision":2});
        let mut packed = wire::pack_canvas_read(&value).unwrap();
        let first = packed.split_to(packed.len() / 2);
        view.host
            .send(&Frame::CanvasPart {
                request_id,
                more: true,
                part: first,
            })
            .await
            .unwrap();
        reads.push((request_id, packed, value, response));
    }
    for (request_id, part, value, response) in reads.into_iter().rev() {
        view.host
            .send(&Frame::CanvasPart {
                request_id,
                more: false,
                part,
            })
            .await
            .unwrap();
        assert_eq!(response.await.unwrap().unwrap(), value);
    }
}

#[tokio::test(start_paused = true)]
async fn a_control_without_an_answer_fails_in_time_and_a_silent_host_ends_the_view() {
    let mut view = view().await;
    view.keyframe(0, 200).await;
    view.updates.recv().await.unwrap();
    let started = tokio::time::Instant::now();
    let (reply, answer) = oneshot::channel();
    view.commands
        .send(RemoteRequest::Control {
            control: TerminalControl::Interrupt,
            reply,
        })
        .await
        .unwrap();
    assert!(answer.await.unwrap().is_err());
    assert_eq!(started.elapsed().as_secs(), CONTROL_TIMEOUT.as_secs());
    let (result, _) = view.ended.await.unwrap();
    assert!(result.is_err());
    assert_eq!(started.elapsed().as_secs(), CHANNEL_SILENCE.as_secs());
}

fn sent_file(bytes: Vec<u8>) -> crate::terminal::SentFile {
    crate::terminal::SentFile::new(Bytes::from(bytes), "plan.md".to_owned()).unwrap()
}

#[tokio::test]
async fn a_view_sends_the_parts_of_a_file_only_when_the_host_asks_and_ends_when_it_is_there() {
    let mut view = view().await;
    view.keyframe(0, 200).await;
    view.updates.recv().await.unwrap();
    assert!(matches!(view.sent_by_view().await, Frame::Ack { .. }));
    let bytes = vec![7; 3 * FILE_PART + 10];
    let file = sent_file(bytes.clone());
    let (reply, pasted) = oneshot::channel();
    view.commands
        .send(RemoteRequest::File {
            file: file.clone(),
            to: FileUse::Canvas,
            following: false,
            reply,
        })
        .await
        .unwrap();
    let Frame::File(offer) = view.sent_by_view().await else {
        panic!("file offer");
    };
    assert_eq!(
        (offer.size, offer.sha256.as_str(), offer.name.as_str()),
        (bytes.len() as u64, file.sha256().as_str(), "plan.md")
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(200), view.host.receive())
            .await
            .is_err()
    );
    let answer = |received, step, key: Option<&str>| {
        Frame::FileArrival(FileArrival {
            id: offer.id,
            received,
            at: 0,
            step,
            message: None,
            key: key.map(str::to_owned),
        })
    };
    view.host
        .send(&answer(0, FileStep::Receiving, None))
        .await
        .unwrap();
    let mut arrived = Vec::new();
    while arrived.len() < bytes.len() {
        let Frame::FilePart { id, offset, bytes } = view.sent_by_view().await else {
            panic!("file part");
        };
        assert_eq!((id, offset), (offer.id, arrived.len() as u64));
        arrived.extend_from_slice(&bytes);
        view.host
            .send(&answer(arrived.len() as u64, FileStep::Receiving, None))
            .await
            .unwrap();
    }
    assert_eq!(arrived, bytes);
    view.host
        .send(&answer(
            bytes.len() as u64,
            FileStep::Done,
            Some("/work/plan.md"),
        ))
        .await
        .unwrap();
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(5), pasted)
            .await
            .unwrap()
            .unwrap()
            .unwrap()
            .as_deref(),
        Some("/work/plan.md")
    );
    let mut last = None;
    while let Ok(Some(RemoteUpdate::File { sent, total })) =
        tokio::time::timeout(Duration::from_millis(100), view.updates.recv()).await
    {
        last = Some((sent, total));
    }
    assert_eq!(last, Some((bytes.len() as u64, bytes.len() as u64)));
}

#[tokio::test(start_paused = true)]
async fn a_closed_canvas_stops_sending_even_if_local_commands_are_still_queued() {
    let mut view = view_of(false).await;
    let pipe = Uuid::now_v7();
    let (frames, mut reader) = mpsc::channel(1);
    view.commands
        .send(RemoteRequest::PipeOpen {
            pipe,
            key: "canvas".into(),
            name: "Ada".into(),
            frames,
            lifetime: CancellationToken::new(),
        })
        .await
        .unwrap();
    assert!(matches!(view.sent_by_view().await, Frame::PipeOpen { .. }));
    view.host.send(&Frame::PipeClose { pipe }).await.unwrap();
    assert!(reader.recv().await.is_none());
    view.commands
        .send(RemoteRequest::PipeData {
            pipe,
            more: false,
            part: Bytes::from_static(b"late"),
        })
        .await
        .unwrap();
    view.commands
        .send(RemoteRequest::PipeClose { pipe })
        .await
        .unwrap();
    let (frames, _other) = mpsc::channel(1);
    let new = Uuid::now_v7();
    view.commands
        .send(RemoteRequest::PipeOpen {
            pipe: new,
            key: "canvas".into(),
            name: "Ada".into(),
            frames,
            lifetime: CancellationToken::new(),
        })
        .await
        .unwrap();
    assert!(matches!(view.sent_by_view().await, Frame::PipeOpen { pipe, .. } if pipe == new));
}

#[tokio::test(start_paused = true)]
async fn the_host_closing_a_pipe_stops_its_forwarder_even_if_the_app_keeps_the_writer() {
    let mut view = view_of(false).await;
    let pipe = Uuid::now_v7();
    let connection = CancellationToken::new();
    let (mut ends, carrying) = super::super::open_pipe(
        view.commands.clone(),
        connection.clone(),
        (pipe, "notes".into(), "Ada".into()),
    );
    assert!(matches!(view.sent_by_view().await, Frame::PipeOpen { .. }));
    view.host.send(&Frame::PipeClose { pipe }).await.unwrap();
    assert!(ends.receiver.recv().await.is_none());
    tokio::time::timeout(Duration::from_secs(1), carrying)
        .await
        .expect("closed canvas still prevents idle")
        .unwrap();
    assert!(ends.sender.is_closed());
    assert!(!connection.is_cancelled());
}

#[cfg(feature = "host")]
#[tokio::test]
async fn an_early_offer_waits_for_the_route_but_does_not_outlive_it() {
    let lanes = super::super::peers::tests::local_lanes().await;
    let media = lanes.viewer.media().unwrap();
    let host = DeviceKeys::generate().unwrap();
    let viewer = DeviceKeys::generate().unwrap();
    let (channel, _host) = pair(&host, &viewer).await;
    let (_link, link) = watch::channel(None);
    let mut viewer = Viewer::new(
        channel,
        mpsc::channel(1).1,
        mpsc::channel(1).0,
        Finder::relay(),
        (watch::channel(false).1, watch::channel(Path::Relay).1, link),
        false,
    );
    let id = Uuid::now_v7();
    let (frames, _reader) = mpsc::channel(2);
    let lifetime = CancellationToken::new();
    viewer.pipes.insert(
        id,
        ViewerPipe {
            incoming: pipe::Incoming::new(frames),
            _forwarder: lifetime.clone().drop_guard(),
            video: Video::Idle,
        },
    );
    viewer
        .frame(Frame::MediaOffer { pipe: id, flow: 8 }, 0)
        .await
        .unwrap();
    let pipe = viewer.pipes.get_mut(&id).unwrap();
    pipe.relink(None);
    pipe.relink(Some(&media));
    assert!(matches!(pipe.video, Video::Idle));

    viewer
        .frame(Frame::MediaOffer { pipe: id, flow: 9 }, 0)
        .await
        .unwrap();
    let mut pipe = viewer.pipes.remove(&id).unwrap();
    pipe.relink(Some(&media));
    let Video::Playing {
        _receiver: task, ..
    } = &pipe.video
    else {
        panic!("no receiver on the direct route")
    };
    assert!(media.view(9).is_none(), "active flow cannot be overwritten");
    let active = task.abort_handle();
    pipe.relink(Some(&media));
    let Video::Playing {
        _receiver: same, ..
    } = &pipe.video
    else {
        panic!("late route notification stopped a live receiver")
    };
    assert_eq!(same.abort_handle().id(), active.id());
    pipe.relink(lanes.host.media().as_ref());
    assert!(matches!(pipe.video, Video::Idle));
    tokio::time::timeout(Duration::from_secs(1), async {
        while !active.is_finished() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert!(!lifetime.is_cancelled());
    drop(pipe);
    assert!(lifetime.is_cancelled());
}
