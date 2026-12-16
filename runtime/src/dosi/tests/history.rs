use crate::dosi::{
    DosiBody, DosiEntry, DosiItem, DosiLog, DosiRecord, Output,
    chat::{Account, Chat},
    conversation::{Conversation, MAX_TEXT_BYTES},
    store::{Book, Store},
};

fn reply(sequence: u64) -> DosiItem {
    DosiItem {
        id: sequence.to_string(),
        turn: "turn".into(),
        at: 1,
        computer: None,
        body: DosiBody::Text {
            text: "🌊".repeat(MAX_TEXT_BYTES / 4),
            live: false,
            emotion: None,
        },
    }
}

fn entry(sequence: u64) -> DosiEntry {
    DosiEntry {
        sequence,
        mine: true,
        device: String::new(),
        record: DosiRecord::Item {
            conversation: "chat".into(),
            item: reply(sequence),
        },
    }
}

#[test]
fn a_large_history_keeps_the_newest_complete_replies_after_reopening() {
    let parent = kodosi_os::fs::canonicalize(&std::env::temp_dir()).unwrap();
    let dir = tempfile::tempdir_in(parent).unwrap();
    let store = Store::open(dir.path());
    store.append(Book::Local, &[entry(1)]);
    assert_eq!(store.log(Book::Local).sequence, 1);
    let entries = (2..=34).map(entry).collect::<Vec<_>>();
    store.append(Book::Local, &entries);
    let log = Store::open(dir.path()).log(Book::Local);
    assert_eq!(log.sequence, 34);
    assert!(log.entries.len() >= 2);
    assert!(entries.ends_with(&log.entries));
    store.append(Book::Local, &[entry(35)]);
    let next = Store::open(dir.path()).log(Book::Local);
    assert_eq!(next.sequence, 35);
    assert!(next.entries.starts_with(&log.entries));
    let (chat, _messages) = Chat::load(dir.path());
    assert_eq!(chat.conversation_snapshot().1, [reply(35)]);
    assert_eq!(chat.page("35").items, [reply(34)]);
}

#[test]
fn the_first_sync_opens_one_snapshot_and_the_next_reply_still_streams() {
    let parent = kodosi_os::fs::canonicalize(&std::env::temp_dir()).unwrap();
    let dir = tempfile::tempdir_in(parent).unwrap();
    let (mut chat, _messages) = Chat::load(dir.path());
    let mut opening = Output::default();
    chat.share(
        Some(Account {
            user: uuid::Uuid::now_v7(),
            device: "phone".into(),
            computer: String::new(),
        }),
        &mut opening,
    );
    assert_eq!(opening.sync, Some(0));
    let read = |start, end| DosiLog {
        entries: (start..=end)
            .map(|sequence| DosiEntry {
                device: "host".into(),
                mine: false,
                ..entry(sequence)
            })
            .collect(),
        devices: ["phone".into(), "host".into()].into(),
        sequence: end,
        ..DosiLog::default()
    };
    let mut out = Output::default();
    chat.synced(chat.generation(), Ok(read(1, 3)), &mut out)
        .unwrap();
    assert!(out.snapshot);
    assert!(out.events.is_empty());
    assert_eq!(chat.conversation_snapshot().1, [reply(3)]);
    assert_eq!(chat.page("3").items, [reply(2)]);

    let mut next = Output::default();
    chat.nudge(Some(4), &mut next);
    assert_eq!(next.sync, Some(3));
    chat.synced(chat.generation(), Ok(read(4, 4)), &mut next)
        .unwrap();
    assert_eq!(next.events.len(), 1);
    assert_eq!(next.events[0]["type"], "dosi.item");
    assert_eq!(next.events[0]["item"]["id"], "4");
}

#[test]
fn earlier_pages_keep_whole_replies_in_order_within_the_snapshot_budget() {
    let mut chat = Conversation::begun("chat".into());
    for sequence in 1..=4 {
        chat.place(reply(sequence));
    }
    assert_eq!(chat.window(), (vec![reply(4)], true));
    for sequence in (1..=3).rev() {
        let page = chat.page(&(sequence + 1).to_string());
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.items[0], reply(sequence));
        assert_eq!(page.earlier, sequence > 1);
    }
    assert!(chat.page("gone").items.is_empty());
}

#[test]
fn small_messages_keep_the_existing_page_sizes_and_skip_withdrawn_turns() {
    let mut chat = Conversation::begun("chat".into());
    for sequence in 1..=102 {
        let id = sequence.to_string();
        chat.place(DosiItem {
            turn: id.clone(),
            id,
            at: sequence,
            body: DosiBody::Text {
                text: "ok".into(),
                live: false,
                emotion: None,
            },
            computer: None,
        });
    }
    chat.withdraw("42");
    let (window, earlier) = chat.window();
    assert!(earlier);
    assert_eq!(window.len(), 60);
    assert_eq!(window[0].id, "43");
    let page = chat.page(&window[0].id);
    assert!(page.earlier);
    assert_eq!(page.items.len(), 40);
    assert_eq!(page.items[0].id, "2");
    assert_eq!(page.items[39].id, "41");
    let first = chat.page(&page.items[0].id);
    assert!(!first.earlier);
    assert_eq!(first.items[0].id, "1");
}
