use super::*;
use crate::{book::PAGES, notes::leaves::MOST_UNIT_BYTES};

#[test]
fn devices_that_wrote_while_apart_keep_all_of_it_and_have_the_same_after_a_restart() {
    let (mut mac, mut phone, mut server) = (Device::new(), Device::new(), Server::default());
    mac.write(DAY, "Finish the total\n[ ] Ask Leo");
    server.trade(&mut mac, &mut phone);
    assert_eq!(phone.text(DAY), "Finish the total\n[ ] Ask Leo");
    mac.write(DAY, "Finish the total\n[x] Ask Leo");
    phone.send(&json!({"type": "add", "day": TODAY, "text": "  Gift cards\r\nare not coupons \n"}));
    server.trade(&mut mac, &mut phone);
    server.trade(&mut phone, &mut mac);
    for device in [&mut mac, &mut phone] {
        assert!(device.notes.push().unwrap().is_none());
        device.restart();
        let both = "Finish the total\n[x] Ask Leo\nGift cards\nare not coupons";
        assert_eq!(device.text(DAY), both);
    }
}

#[test]
fn unsent_words_bring_back_a_page_that_another_device_removed() {
    let (mut mac, mut phone, mut server) = (Device::new(), Device::new(), Server::default());
    mac.list("v", 1, &["shop", "ideas"]);
    mac.write("page:shop", "Bread");
    let mut edit = mac.edit("v", "page:ideas", &whole("", "words\n![](file:duck)"));
    edit["change"]["files"] = json!({"duck": {"name": "duck.png", "mime": "image/png", "size": 3}});
    edit["bytes"] = json!({"duck": "AAAA"});
    mac.send(&edit);
    server.trade(&mut mac, &mut phone);

    let more = "words\nmore words\n![](file:duck)";
    phone.write("page:ideas", more);
    let base = mac.notes.past.rev(PAGES);
    mac.list("v", base, &[]);
    server.trade(&mut mac, &mut phone);
    server.trade(&mut phone, &mut mac);
    let picture = json!({"type": "getFile", "view": "v", "id": "duck"});
    for device in [&mut mac, &mut phone] {
        assert_eq!(device.listed(), ["ideas"]);
        assert_eq!(
            (device.text("page:ideas"), device.text("page:shop")),
            (more.to_owned(), String::new())
        );
        assert_eq!(device.send(&picture)[0]["data"], "AAAA");
    }
}

#[test]
fn a_write_that_arrived_without_its_answer_is_no_change_from_elsewhere() {
    for restarts in [false, true] {
        let mut device = Device::new();
        let leaf = "page:ideas";
        device.write(leaf, "One coupon");
        device.notes.push().unwrap().unwrap();
        device.notes.pushed(1).unwrap();
        device.write(leaf, "One coupon for each");
        let lost = device.notes.push().unwrap().unwrap();
        if restarts {
            device.restart();
        } else {
            device.notes.dropped(true).unwrap();
        }
        device.write(leaf, "One coupon for each order");
        device.notes.push().unwrap().unwrap();
        device.notes.dropped(true).unwrap();
        device.write(leaf, "One coupon for each order\n[ ] Ask Leo");
        device.notes.fetched(leaf, 2, &lost.bytes).unwrap();
        assert_eq!(device.text(leaf), "One coupon for each order\n[ ] Ask Leo");
        assert_eq!(device.notes.push().unwrap().unwrap().expected, 2);
    }
}

#[test]
fn what_somebody_writes_during_a_push_goes_out_after_any_answer() {
    let answers: [fn(&mut Notes) -> io::Result<()>; 4] = [
        |notes| notes.dropped(false),
        |notes| notes.dropped(true),
        Notes::too_large,
        |notes| notes.pushed(1),
    ];
    for answer in answers {
        let (mut device, mut peer) = (Device::new(), Device::new());
        device.write("page:ideas", "one");
        device.notes.push().unwrap().unwrap();
        device.write("page:ideas", "short 🚀");
        answer(&mut device.notes).unwrap();
        let next = device.notes.push().unwrap().unwrap();
        peer.notes.fetched("page:ideas", 1, &next.bytes).unwrap();
        assert_eq!(peer.text("page:ideas"), "short 🚀");
    }
}

#[test]
fn a_page_that_the_backend_refuses_stays_here_keeps_none_waiting_and_goes_once_it_is_shorter() {
    let mut device = Device::new();
    device.write("page:a", "long writing");
    device.write("page:b", "another page");
    assert_eq!(device.notes.push().unwrap().unwrap().unit, "page:a");
    device.notes.too_large().unwrap();
    assert_eq!(device.notes.push().unwrap().unwrap().unit, "page:b");
    device.notes.pushed(1).unwrap();
    assert!(device.notes.push().unwrap().is_none());
    assert_eq!(said(&device.notes.sync())[0]["oversized"], "page:a");
    device.write("page:a", "short");
    let told = said(&device.notes.sync()).swap_remove(0);
    assert!(told["unsent"] == true && told.get("oversized").is_none());

    // What the others have meanwhile goes together with it.
    device.notes.push().unwrap().unwrap();
    device.notes.dropped(false).unwrap();
    let theirs = Body {
        text: "theirs".to_owned(),
        ..Body::default()
    };
    device
        .notes
        .fetched("page:a", 1, &Unit::Page { body: theirs }.encode())
        .unwrap();
    assert_eq!(device.text("page:a"), "theirs\nshort");
    assert_eq!(device.notes.push().unwrap().unwrap().expected, 1);
    device.notes.pushed(2).unwrap();
    assert_eq!(said(&device.notes.sync())[0]["unsent"], false);
}

#[test]
fn a_notebook_taken_into_another_adds_its_writing_once_and_reaches_the_other_devices() {
    let folders = tempfile::tempdir().unwrap();
    let copy = folders.path().join("copy");
    let (mut mine, mut phone, mut server) = (Device::new(), Device::new(), Server::default());
    let (long, longer) = (lines(8, 700), lines(9, 700));
    let names = |side: &str| (0..70).map(|at| format!("{side}{at}")).collect::<Vec<_>>();
    let list = |device: &mut Device, side| {
        let names = names(side);
        device.list(
            "v",
            1,
            &names.iter().map(String::as_str).collect::<Vec<_>>(),
        );
    };
    list(&mut mine, "a");
    mine.write(DAY, &format!("[ ] Call Leo\n{long}"));
    server.trade(&mut mine, &mut phone);
    let mut alone = Device::new();
    list(&mut alone, "o");
    alone.write("page:o0", "A boat");
    alone.write(DAY, &format!("[ ] Buy milk\n{longer}"));
    let pen = |color| json!({"tip": "pen", "color": color, "width": "thin"});
    let mut tools = json!({
        "type": "tools", "pens": [pen("red"), pen("blue"), pen("green")], "held": 1,
        "eraser": "large", "once": true, "side": "right", "sketch": false, "folded": true
    });
    alone.send(&tools);
    std::fs::create_dir(&copy).unwrap();
    for file in std::fs::read_dir(alone.folder.path()).unwrap() {
        let file = file.unwrap();
        std::fs::copy(file.path(), copy.join(file.file_name())).unwrap();
    }
    for from in [alone.folder.path(), &copy] {
        Notes::take_in(mine.folder.path(), from).unwrap();
        assert!(!from.exists());
    }
    mine.restart();
    tools.as_object_mut().unwrap().remove("type");
    assert_eq!(mine.open("v", TODAY)["tools"], tools);
    server.trade(&mut mine, &mut phone);
    assert!(phone.open("v", TODAY)["tools"].is_null());
    // A day and a list that are longer than an edit may make them arrive whole all the same.
    let week = &mine.notes.units["week:2026-11-23"].local;
    assert!(week.encode().len() > MOST_UNIT_BYTES);
    for device in [&mine, &phone] {
        let joined = format!("[ ] Call Leo\n{long}\n[ ] Buy milk\n{longer}");
        assert_eq!(device.text(DAY), joined);
        assert_eq!(device.text("page:o0"), "A boat");
        assert_eq!(device.listed().len(), 140);
    }
    let fewer: Vec<_> = mine.listed()[1..]
        .iter()
        .map(|id| (*id).to_owned())
        .collect();
    let base = mine.notes.past.rev(PAGES);
    mine.list(
        "v",
        base,
        &fewer.iter().map(String::as_str).collect::<Vec<_>>(),
    );
    assert_eq!(mine.listed().len(), 139);
}

#[test]
fn copies_that_meet_again_after_a_fresh_start_keep_their_order_and_a_ticked_task_stays_done() {
    let (mut mac, mut phone) = (Device::on("2026-11-27"), Device::on("2026-11-27"));
    let (plan, yesterday) = ("page:plan", "day:2026-11-27");
    mac.write(plan, "Monday\nOne\nTwo\nThree\nFriday");
    mac.write(yesterday, "[ ] Thank Leo");
    Server::default().trade(&mut mac, &mut phone);
    mac.write(plan, "Monday\nOne\nOne and a half\nTwo\nThree\nFriday");
    phone.write(plan, "Monday\nOne\nTwo\nThree\nThree and a half\nFriday");
    mac.open("v", TODAY);
    mac.write(DAY, "\n[x] Thank Leo");
    mac.notes.start_over().unwrap();
    phone.notes.start_over().unwrap();
    let mut server = Server::default();
    server.trade(&mut mac, &mut phone);
    phone.open("v", TODAY);
    server.trade(&mut phone, &mut mac);
    for device in [&mac, &phone] {
        let all = "Monday\nOne\nOne and a half\nTwo\nThree\nThree and a half\nFriday";
        assert_eq!(device.text(plan), all);
        assert_eq!(
            (device.text(yesterday), device.text(DAY)),
            (String::new(), "\n[x] Thank Leo".to_owned())
        );
    }
}
