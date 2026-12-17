use super::*;

fn checkpoint() -> Checkpoint {
    let snapshot = ghostty_vt::Terminal::new(10, 4, ghostty_vt::TerminalPolicy::default())
        .and_then(|mut terminal| {
            terminal.visible_snapshot(crate::terminal::snapshot_limits(u64::MAX))
        })
        .expect("snapshot");
    Checkpoint::new(snapshot, false).expect("checkpoint")
}

#[tokio::test]
async fn dropping_subscription_immediately_retires_its_authorization() {
    let mut subscribers = Subscribers::default();
    let subscription = subscribers
        .subscribe(Uuid::now_v7(), checkpoint(), 0)
        .expect("subscriber");
    let id = subscription.connection_id;
    let authorization = subscribers.authorization(id).expect("live authorization");
    assert!(!authorization.is_cancelled());
    drop(subscription);
    assert!(authorization.is_cancelled());
    assert!(!subscribers.contains(id));
    subscribers.prune();
    assert!(subscribers.entries.is_empty());
}

#[tokio::test]
async fn a_view_that_falls_behind_stays_open_and_gets_a_snapshot_after_it_reads_its_queue() {
    let mut subscribers = Subscribers::default();
    let mut slow = subscribers
        .subscribe(Uuid::now_v7(), checkpoint(), 0)
        .expect("slow");
    let mut fast = subscribers
        .subscribe(Uuid::now_v7(), checkpoint(), 0)
        .expect("fast");
    let total = DATA_CAPACITY as u64 + 20;
    for sequence in 0..total {
        subscribers.data(&DataFrame {
            sequence,
            bytes: Bytes::from_static(b"x"),
        });
        assert_eq!(
            fast.data.recv().await.expect("live data").sequence,
            sequence
        );
    }
    subscribers.control(&ControlFrame::Resize {
        rows: 6,
        cols: 30,
        cell: CellPixels::default(),
        at_sequence: total,
    });
    assert!(subscribers.contains(slow.connection_id));
    assert!(!subscribers.caught_up());
    subscribers.refresh(&checkpoint(), total);
    assert!(slow.control.try_recv().is_err());
    for expected in 0..DATA_CAPACITY as u64 {
        assert_eq!(
            slow.data.recv().await.expect("queued prefix").sequence,
            expected
        );
    }
    assert!(subscribers.caught_up());
    subscribers.refresh(&checkpoint(), total);
    assert!(!subscribers.caught_up());
    assert!(matches!(
        slow.control.recv().await,
        Some(ControlFrame::Snapshot { next_sequence, .. }) if next_sequence == total
    ));
    subscribers.data(&DataFrame {
        sequence: total,
        bytes: Bytes::from_static(b"y"),
    });
    assert_eq!(slow.data.recv().await.expect("resumed").sequence, total);
    assert!(matches!(
        fast.control.recv().await,
        Some(ControlFrame::Resize { .. })
    ));
    assert!(fast.control.try_recv().is_err());
}

#[tokio::test]
async fn a_view_falls_behind_only_while_more_output_than_its_size_bound_waits_for_it() {
    let mut subscribers = Subscribers::default();
    let mut view = subscribers
        .subscribe(Uuid::now_v7(), checkpoint(), 0)
        .expect("view");
    let whole_write = Bytes::from(vec![b'x'; MAX_RAW_BYTES]);
    let write = |subscribers: &mut Subscribers, sequences: std::ops::Range<u64>| {
        for sequence in sequences {
            subscribers.data(&DataFrame {
                sequence,
                bytes: whole_write.clone(),
            });
        }
    };
    let fits = (DATA_BYTES / MAX_RAW_BYTES) as u64;
    write(&mut subscribers, 0..fits);
    for sequence in 0..fits {
        assert_eq!(view.data.recv().await.expect("read").sequence, sequence);
    }
    write(&mut subscribers, fits..fits * 2 + 1);
    assert!(subscribers.reading_behind());
    for sequence in fits..fits * 2 {
        assert_eq!(view.data.recv().await.expect("waiting").sequence, sequence);
    }
    assert!(subscribers.caught_up());
}

#[tokio::test]
async fn replay_preflights_capacity_without_partially_enqueuing() {
    let mut subscribers = Subscribers::default();
    let mut subscriber = subscribers
        .subscribe(Uuid::now_v7(), checkpoint(), 0)
        .expect("subscriber");
    let frames = (0..=DATA_CAPACITY as u64)
        .map(|sequence| DataFrame {
            sequence,
            bytes: Bytes::from_static(b"x"),
        })
        .collect::<Vec<_>>();
    assert!(!subscribers.replay(subscriber.connection_id, &frames));
    assert!(subscriber.data.try_recv().is_err());
    assert!(subscribers.replay(subscriber.connection_id, &frames[..DATA_CAPACITY]));
    for sequence in 0..DATA_CAPACITY as u64 {
        assert_eq!(
            subscriber
                .data
                .recv()
                .await
                .expect("replayed frame")
                .sequence,
            sequence
        );
    }
}

#[tokio::test]
async fn replay_counts_output_already_waiting_for_the_reader() {
    let mut subscribers = Subscribers::default();
    let mut view = subscribers
        .subscribe(Uuid::now_v7(), checkpoint(), 0)
        .unwrap();
    let frame = |sequence| DataFrame {
        sequence,
        bytes: Bytes::from(vec![0; MAX_RAW_BYTES]),
    };
    let last = (DATA_BYTES / MAX_RAW_BYTES - 1) as u64;
    for sequence in 0..last {
        subscribers.data(&frame(sequence));
    }
    let batch = [frame(last), frame(last + 1)];
    assert!(!subscribers.replay(view.connection_id, &batch));
    assert_eq!(view.data.len(), last as usize);
    assert_eq!(next(&mut view).await, "data 0");
    assert!(subscribers.replay(view.connection_id, &batch));
}

#[tokio::test]
async fn closing_with_a_full_control_queue_drains_accepted_output() {
    let mut subscribers = Subscribers::default();
    let mut view = subscribers
        .subscribe(Uuid::now_v7(), checkpoint(), 0)
        .unwrap();
    for _ in 0..CONTROL_CAPACITY {
        resize(&mut subscribers, 0);
    }
    output(&mut subscribers, 0);
    subscribers.close(&crate::text::Text::plain("done"), 1);
    for _ in 0..CONTROL_CAPACITY {
        assert_eq!(next(&mut view).await, "resize 0");
    }
    assert_eq!(next(&mut view).await, "data 0");
    assert_eq!(next(&mut view).await, "closed 1 done");
    assert_eq!(next(&mut view).await, "ended");
}

#[tokio::test]
async fn a_view_with_a_full_control_queue_stays_open_and_gets_a_snapshot_when_it_has_room() {
    let mut subscribers = Subscribers::default();
    let mut subscriber = subscribers
        .subscribe(Uuid::now_v7(), checkpoint(), 0)
        .expect("subscriber");
    let authorization = subscribers
        .authorization(subscriber.connection_id)
        .expect("authorization");
    for at_sequence in 0..=CONTROL_CAPACITY as u64 {
        subscribers.control(&ControlFrame::Resize {
            rows: 4,
            cols: 10,
            cell: CellPixels::default(),
            at_sequence,
        });
    }
    assert!(!authorization.is_cancelled());
    assert!(subscribers.contains(subscriber.connection_id));

    assert!(!subscribers.caught_up());
    assert!(subscribers.reading_behind());
    subscribers.refresh(&checkpoint(), 20);
    assert!(!subscribers.caught_up());
    assert!(matches!(
        subscriber.control.recv().await,
        Some(ControlFrame::Resize { at_sequence: 0, .. })
    ));
    assert!(subscribers.caught_up());
    subscribers.refresh(&checkpoint(), 20);
    assert!(!subscribers.caught_up());
    let mut last = None;
    while let Ok(frame) = subscriber.control.try_recv() {
        last = Some(frame);
    }
    assert!(matches!(
        last,
        Some(ControlFrame::Snapshot {
            next_sequence: 20,
            ..
        })
    ));
}

fn output(subscribers: &mut Subscribers, sequence: u64) {
    subscribers.data(&DataFrame {
        sequence,
        bytes: Bytes::from_static(b"x"),
    });
}

fn resize(subscribers: &mut Subscribers, at_sequence: u64) {
    subscribers.control(&ControlFrame::Resize {
        rows: 6,
        cols: 30,
        cell: CellPixels::default(),
        at_sequence,
    });
}

async fn next(subscription: &mut Subscription) -> String {
    match subscription.recv().await {
        Ok(Some(Frame::Data(frame))) => format!("data {}", frame.sequence),
        Ok(Some(Frame::Control(ControlFrame::Resize { at_sequence, .. }))) => {
            format!("resize {at_sequence}")
        }
        Ok(Some(Frame::Control(ControlFrame::Snapshot { next_sequence, .. }))) => {
            format!("snapshot {next_sequence}")
        }
        Ok(Some(Frame::Control(ControlFrame::Closed {
            reason,
            final_sequence,
        }))) => format!("closed {final_sequence} {reason}"),
        Ok(None) => "ended".to_owned(),
        Err(error) => format!("failed {error}"),
    }
}

#[tokio::test]
async fn resizes_and_close_stay_at_their_output_boundaries_across_a_refresh() {
    let screen = checkpoint();
    for mask in 0..1_u32 << 5 {
        for cut in 0..=4 {
            let mut subscribers = Subscribers::default();
            let mut view = subscribers
                .subscribe(Uuid::now_v7(), screen.clone(), 0)
                .unwrap();
            let mut expected = Vec::new();
            view.refresh(CheckpointCut {
                checkpoint: screen.clone(),
                next_sequence: cut,
            });
            for sequence in 0..=4 {
                if sequence == cut {
                    expected.push(format!("snapshot {sequence}"));
                }
                if mask & (1 << sequence) != 0 {
                    resize(&mut subscribers, sequence);
                    expected.push(format!("resize {sequence}"));
                }
                if sequence < 4 {
                    output(&mut subscribers, sequence);
                    expected.push(format!("data {sequence}"));
                }
            }
            subscribers.close(&crate::text::Text::plain("ended"), 4);
            expected.push("closed 4 ended".to_owned());
            for frame in expected {
                assert_eq!(next(&mut view).await, frame, "mask {mask:b}, cut {cut}");
            }
            assert_eq!(next(&mut view).await, "ended");
        }
    }
}

#[tokio::test]
async fn a_snapshot_replaces_older_output_and_waiting_resizes() {
    let mut subscribers = Subscribers::default();
    let mut view = subscribers
        .subscribe(Uuid::now_v7(), checkpoint(), 0)
        .expect("view");
    resize(&mut subscribers, 4);
    output(&mut subscribers, 0);
    assert_eq!(next(&mut view).await, "data 0");
    subscribers.control(&ControlFrame::Snapshot {
        checkpoint: checkpoint(),
        next_sequence: 5,
    });
    assert_eq!(next(&mut view).await, "snapshot 5");
    output(&mut subscribers, 3);
    output(&mut subscribers, 5);
    assert_eq!(next(&mut view).await, "data 5");
}

#[tokio::test]
async fn a_refreshed_snapshot_waits_for_the_output_before_it() {
    let mut subscribers = Subscribers::default();
    let mut view = subscribers
        .subscribe(Uuid::now_v7(), checkpoint(), 0)
        .expect("view");
    assert!(view.can_refresh());
    view.refresh(CheckpointCut {
        checkpoint: checkpoint(),
        next_sequence: 2,
    });
    assert!(!view.can_refresh());
    resize(&mut subscribers, 2);
    for sequence in 0..3 {
        output(&mut subscribers, sequence);
    }
    for expected in ["data 0", "data 1", "snapshot 2", "resize 2", "data 2"] {
        assert_eq!(next(&mut view).await, expected);
    }
    view.refresh(CheckpointCut {
        checkpoint: checkpoint(),
        next_sequence: 1,
    });
    assert_eq!(
        next(&mut view).await,
        "failed terminal refresh snapshot regressed"
    );
}

#[tokio::test]
async fn only_the_view_that_fell_behind_reports_missing_output() {
    let mut subscribers = Subscribers::default();
    let mut slow = subscribers
        .subscribe(Uuid::now_v7(), checkpoint(), 0)
        .unwrap();
    let mut current = subscribers
        .subscribe(Uuid::now_v7(), checkpoint(), 0)
        .unwrap();
    let last = DATA_CAPACITY as u64;
    for sequence in 0..=last {
        output(&mut subscribers, sequence);
        assert_eq!(next(&mut current).await, format!("data {sequence}"));
    }
    subscribers.close(&crate::text::Text::plain("Exited."), last + 1);
    assert_eq!(
        next(&mut current).await,
        format!("closed {} Exited.", last + 1)
    );
    for sequence in 0..last {
        assert_eq!(next(&mut slow).await, format!("data {sequence}"));
    }
    assert_eq!(
        next(&mut slow).await,
        format!("closed {} Exited. Some output is missing.", last + 1)
    );
    assert_eq!(next(&mut slow).await, "ended");
}

#[tokio::test]
async fn a_view_fails_on_lost_output_and_reports_a_close_before_its_last_output() {
    let mut subscribers = Subscribers::default();
    let mut view = subscribers
        .subscribe(Uuid::now_v7(), checkpoint(), 0)
        .expect("view");
    output(&mut subscribers, 1);
    assert_eq!(
        next(&mut view).await,
        "failed terminal output needs a fresh snapshot"
    );

    let mut view = subscribers
        .subscribe(Uuid::now_v7(), checkpoint(), 0)
        .expect("view");
    output(&mut subscribers, 0);
    subscribers.close(&crate::text::Text::plain("ended"), 3);
    assert_eq!(next(&mut view).await, "data 0");
    assert_eq!(
        next(&mut view).await,
        "closed 3 ended Some output is missing."
    );

    let mut view = subscribers
        .subscribe(Uuid::now_v7(), checkpoint(), 0)
        .expect("view");
    subscribers.remove(view.connection_id);
    assert_eq!(next(&mut view).await, "ended");
}
