use serde_json::{Value, json};
use tokio::time::timeout;

use super::*;
use crate::network::NotesServer;

const TODAY: &str = "2026-11-28";
const DAY: &str = "day:2026-11-28";
const PATIENCE: Duration = Duration::from_secs(20);

const PAUSE: Duration = Duration::from_millis(10);

struct Device {
    seq: u32,
    notebook: Notebook,
    network: BackendClient,
    root: tempfile::TempDir,
}

impl Device {
    async fn sign_in(server: &NotesServer) -> Self {
        Self::sign_in_pausing(server, PAUSE).await
    }

    async fn sign_in_pausing(server: &NotesServer, pause: Duration) -> Self {
        let mut device = Self::new(server, true, pause);
        server.sign_in(&device.network).await;
        device.signed_in(server);
        device.day().await;
        device
    }

    fn new(server: &NotesServer, computer: bool, pause: Duration) -> Self {
        let (root, network) = server.device_without_account();
        let mut notebook =
            Notebook::load(&kodosi_os::fs::canonicalize(root.path()).unwrap(), computer);
        notebook.quiet = pause;
        Self {
            seq: 0,
            notebook,
            network,
            root,
        }
    }

    fn without_account(server: &NotesServer, computer: bool) -> Self {
        let mut device = Self::new(server, computer, PAUSE);
        device.signed_out();
        device
    }

    fn signed_in(&mut self, server: &NotesServer) {
        self.notebook
            .follow(Some(server.user()), Reach::Synced, &self.network);
    }

    fn signed_out(&mut self) {
        self.notebook.follow(None, Reach::SignIn, &self.network);
    }

    fn send(&self, frame: &Value) {
        let notebook = self.notebook.state().expect("no notebook is open");
        self.notebook.frame(notebook, &frame.to_string());
    }

    async fn hear(&mut self, wanted: impl Fn(&Value) -> bool + Send + Sync) -> Value {
        let heard = timeout(PATIENCE, async {
            loop {
                for frame in self.notebook.said().await.frames {
                    let frame: Value = serde_json::from_str(&frame).unwrap();
                    if wanted(&frame) {
                        return frame;
                    }
                }
            }
        });
        heard.await.expect("the views never heard")
    }

    async fn day(&mut self) -> (u64, String) {
        let book = self.book().await;
        book["leaves"]
            .as_array()
            .unwrap()
            .iter()
            .find(|leaf| leaf["leaf"] == DAY)
            .map_or((1, String::new()), |leaf| {
                (
                    leaf["rev"].as_u64().unwrap(),
                    leaf["body"]["text"].as_str().unwrap().to_owned(),
                )
            })
    }

    async fn book(&mut self) -> Value {
        self.send(&json!({"type": "open", "view": "view", "today": TODAY}));
        self.hear(|frame| frame["type"] == "book").await
    }

    async fn text(&mut self) -> String {
        self.day().await.1
    }

    async fn write(&mut self, text: &str) {
        let book = self.book().await;
        let day = book["leaves"]
            .as_array()
            .unwrap()
            .iter()
            .find(|l| l["leaf"] == DAY);
        let base = day.and_then(|l| l["rev"].as_u64()).unwrap_or(1);
        let remove = day
            .and_then(|l| l["body"]["text"].as_str())
            .unwrap_or("")
            .encode_utf16()
            .count();
        self.seq += 1;
        self.send(&json!({"type": "edit", "view": "view", "leaf": DAY, "seq": self.seq, "epoch": book["epoch"], "base": base, "change": {"text": {"at": 0, "remove": remove, "insert": text}}}));
        self.hear(|frame| frame["type"] == "saved").await;
    }

    async fn full(&mut self) -> bool {
        let room = self.hear(|frame| frame["type"] == "room").await;
        room["full"].as_bool().unwrap()
    }

    fn heard_file(&self, server: &NotesServer) -> PathBuf {
        let folder = self.root.path().join(FOLDER);
        folder.join(format!("{}.heard.json", server.user()))
    }

    fn read_the_project(&self) -> bool {
        std::fs::read_dir(self.root.path().join(FOLDER))
            .unwrap()
            .flatten()
            .any(|file| file.path().extension().is_some_and(|kind| kind == "json"))
    }

    async fn start_again_without_the_notebook(&mut self, server: &NotesServer) {
        self.notebook.shutdown().await;
        let root = kodosi_os::fs::canonicalize(self.root.path()).unwrap();
        std::fs::remove_dir_all(root.join(FOLDER).join(server.user().to_string())).unwrap();
        self.notebook = Notebook::load(&root, false);
        self.signed_in(server);
        self.day().await;
    }
}

async fn until(what: &str, mut done: impl FnMut() -> bool) {
    let waited = timeout(PATIENCE, async {
        while !done() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    });
    assert!(waited.await.is_ok(), "never happened: {what}");
}

async fn until_text(what: &str, device: &mut Device, text: &str) {
    let waited = timeout(PATIENCE, async {
        while device.text().await != text {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    });
    assert!(waited.await.is_ok(), "never happened: {what}");
}

#[tokio::test]
async fn a_note_written_on_one_device_shows_on_the_other() {
    let server = NotesServer::start().await;
    let mut mac = Device::sign_in(&server).await;
    mac.write("Finish the total\n[ ] Ask Leo").await;
    until("the server has the note", || server.versions() == [1]).await;

    let mut phone = Device::sign_in(&server).await;
    until_text(
        "the phone has the note",
        &mut phone,
        "Finish the total\n[ ] Ask Leo",
    )
    .await;

    mac.write("Finish the total\n[x] Ask Leo").await;
    until("the server has the change", || server.versions() == [2]).await;
    phone.notebook.project_changed(Some(2));
    phone
        .hear(|frame| {
            frame["type"] == "leaf"
                && frame["leaf"] == DAY
                && frame["body"]["text"] == "Finish the total\n[x] Ask Leo"
        })
        .await;
}

#[tokio::test]
async fn what_a_person_writes_goes_out_once_when_they_pause() {
    let server = NotesServer::start().await;
    let mut mac = Device::sign_in_pausing(&server, Duration::from_hours(1)).await;
    until("the Mac read the empty project", || mac.read_the_project()).await;

    mac.write("One coupon").await;
    mac.write("One coupon for each order").await;
    assert_eq!(server.versions(), Vec::<u64>::new());
    mac.notebook.hurry();
    until("the server has the note", || !server.versions().is_empty()).await;
    assert_eq!(server.versions(), [1]);

    let mut phone = Device::sign_in(&server).await;
    until_text(
        "the phone has the note",
        &mut phone,
        "One coupon for each order",
    )
    .await;
}

#[tokio::test]
async fn writing_reaches_another_device_without_waiting_for_a_quiet_pause() {
    let server = NotesServer::start().await;
    let mut mac = Device::sign_in_pausing(&server, Duration::from_hours(1)).await;
    until("the Mac read the empty project", || mac.read_the_project()).await;
    mac.write("The meeting").await;
    mac.write("The meeting is at four").await;
    assert!(server.versions().is_empty());
    tokio::time::pause();
    tokio::time::advance(SYNC_WITHIN + Duration::from_millis(1)).await;
    tokio::time::resume();
    until(
        "the server received the writing without a hurry or close",
        || !server.versions().is_empty(),
    )
    .await;
    let mut phone = Device::sign_in(&server).await;
    until_text(
        "the other device got the latest words",
        &mut phone,
        "The meeting is at four",
    )
    .await;
}

#[tokio::test]
async fn two_devices_that_wrote_the_same_day_while_apart_keep_both_writings() {
    let server = NotesServer::start().await;
    let mut mac = Device::sign_in(&server).await;
    let mut phone = Device::sign_in(&server).await;
    until("both devices read the empty project", || {
        mac.read_the_project() && phone.read_the_project()
    })
    .await;

    mac.write("Finish the total").await;
    until("the server has the note of the Mac", || {
        server.versions() == [1]
    })
    .await;
    phone.write("Gift cards are not coupons").await;
    until("the server has both writings", || server.versions() == [2]).await;
    assert_eq!(server.conflicts(), 1);
    let both = "Finish the total\nGift cards are not coupons";
    assert_eq!(phone.text().await, both);

    mac.notebook.project_changed(None);
    until_text("the Mac has both writings", &mut mac, both).await;
    assert_eq!(server.versions(), [2]);
}

#[tokio::test]
async fn a_server_that_lost_the_notes_gets_them_again_and_the_device_keeps_them() {
    let server = NotesServer::start().await;
    let mut mac = Device::sign_in(&server).await;
    mac.write("Finish the total").await;
    until("the server has the note", || server.versions() == [1]).await;

    server.lose_the_notes();
    mac.notebook.project_changed(None);
    until("the server has the note again", || server.versions() == [1]).await;
    assert_eq!(mac.text().await, "Finish the total");
}

#[tokio::test]
async fn a_device_that_lost_its_notebook_gets_the_notes_again_when_it_starts() {
    let server = NotesServer::start().await;
    let mut mac = Device::sign_in(&server).await;
    mac.write("Finish the total").await;
    until("the server has the note", || server.versions() == [1]).await;
    let mut phone = Device::sign_in(&server).await;
    until_text("the phone has the note", &mut phone, "Finish the total").await;

    phone.start_again_without_the_notebook(&server).await;
    until_text(
        "the phone has the note again",
        &mut phone,
        "Finish the total",
    )
    .await;
}

#[tokio::test]
async fn a_note_that_a_device_heard_of_and_has_no_longer_merges_with_what_the_person_writes() {
    let server = NotesServer::start().await;
    let mut mac = Device::sign_in(&server).await;
    mac.write("Finish the total").await;
    until("the server has the note", || server.versions() == [1]).await;
    let mut phone = Device::sign_in(&server).await;
    until_text("the phone has the note", &mut phone, "Finish the total").await;

    let file = phone.heard_file(&server);
    until("the phone kept how far it read", || file.exists()).await;
    let mut heard: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    heard["units"] = json!(0);
    phone.notebook.shutdown().await;
    std::fs::write(&file, heard.to_string()).unwrap();
    phone.start_again_without_the_notebook(&server).await;
    phone.write("Gift cards are not coupons").await;
    until("the server has both writings", || server.versions() == [2]).await;
    assert_eq!(
        phone.text().await,
        "Finish the total\nGift cards are not coupons"
    );
}

#[tokio::test]
async fn the_devices_of_a_person_who_started_fresh_bring_all_their_notes_to_a_new_project() {
    let server = NotesServer::start().await;
    let mut mac = Device::sign_in(&server).await;
    mac.write("Finish the total").await;
    until("the server has the note", || server.versions() == [1]).await;
    let mut phone = Device::sign_in(&server).await;
    until_text("the phone has the note", &mut phone, "Finish the total").await;

    server.lose_the_project();
    mac.write("Finish the total\nGift cards are not coupons")
        .await;
    until("a new project has the notes of the Mac", || {
        server.made() == 2 && server.versions() == [1]
    })
    .await;
    phone.write("Finish the total\n[ ] Ask Leo").await;
    until("the new project has the notes of both", || {
        server.versions() == [2]
    })
    .await;
    let all = "Finish the total\nGift cards are not coupons\n[ ] Ask Leo";
    assert_eq!(phone.text().await, all);
    mac.notebook.project_changed(None);
    until_text("the Mac has the notes of both", &mut mac, all).await;
}

#[tokio::test]
async fn a_full_project_is_not_gone_and_gets_the_note_once_it_has_room() {
    let server = NotesServer::start().await;
    let mut mac = Device::sign_in(&server).await;
    until("the Mac read the empty project", || mac.read_the_project()).await;

    server.fill(true);
    mac.write("Finish the total").await;
    assert!(mac.full().await);
    assert_eq!(server.refused_as_full(), 1);

    server.fill(false);
    mac.notebook.project_changed(None);
    assert!(!mac.full().await);
    assert_eq!(server.versions(), [1]);
    assert_eq!(server.made(), 1);
    let read = mac.network.notes_read(server.user(), None).await.unwrap();
    assert_eq!(read.units.len(), 1);
}

#[tokio::test]
async fn notes_that_a_computer_kept_without_an_account_join_the_account_that_signs_in() {
    let server = NotesServer::start().await;
    let writing = |name| {
        (0..640)
            .map(|n| crate::hex::sha256_hex(format!("{name}{n}").as_bytes()))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let signed_in = format!("Finish the total\n{}", writing("Mac"));
    let offline = format!("Gift cards are not coupons\n{}", writing("Laptop"));
    let mut mac = Device::sign_in(&server).await;
    mac.write(&signed_in).await;
    until("the server has the note of the Mac", || {
        server.versions() == [1]
    })
    .await;

    let mut laptop = Device::without_account(&server, true);
    assert_eq!(laptop.book().await["reach"], "here");
    laptop.write(&offline).await;
    server.sign_in(&laptop.network).await;
    laptop.signed_in(&server);
    let both = format!("{signed_in}\n{offline}");
    until_text("the laptop has both writings", &mut laptop, &both).await;
    until("the server has both writings", || server.versions() == [2]).await;
    mac.notebook.project_changed(None);
    until_text("the Mac has both writings", &mut mac, &both).await;
    assert!(!laptop.root.path().join(FOLDER).join(LOCAL).exists());
}

#[tokio::test]
async fn a_notebook_stays_open_after_sign_out_and_sends_what_it_took_at_the_next_sign_in() {
    let server = NotesServer::start().await;
    let mut mac = Device::sign_in(&server).await;
    mac.write("Finish the total").await;
    // A server write can precede its acknowledgment on this device. The next
    // edit switches unsent from false to true only after both have happened.
    mac.hear(|frame| frame["type"] == "sync" && frame["unsent"] == false)
        .await;
    assert_eq!(server.versions(), [1]);

    let open = mac.notebook.state();
    mac.signed_out();
    assert_eq!(mac.notebook.state(), open);
    mac.write("Finish the total\n[ ] Ask Leo").await;
    let waits = mac
        .hear(|frame| frame["type"] == "sync" && frame["unsent"] == true)
        .await;
    assert_eq!(waits["reach"], "signIn");
    assert_eq!(server.versions(), [1]);

    mac.signed_in(&server);
    assert_eq!(mac.notebook.state(), open);
    until("the server has the change", || server.versions() == [2]).await;
    let sent = mac
        .hear(|frame| frame["type"] == "sync" && frame["unsent"] == false)
        .await;
    assert_eq!(sent["reach"], "synced");
}

#[tokio::test]
async fn signing_out_between_a_write_and_its_reply_keeps_the_following_edit() {
    let server = NotesServer::start().await;
    let mut mac = Device::sign_in(&server).await;
    let reply = server.hold_next_write_reply();
    mac.write("Finish the total").await;
    until("the server has the first edit", || server.versions() == [1]).await;

    mac.signed_out();
    let book = mac.book().await;
    assert_eq!(book["reach"], "signIn");
    assert_eq!(book["unsent"], true);
    let final_text = "Finish the total\n[ ] Ask Leo";
    mac.write(final_text).await;
    // An already unsent notebook stays unsent without a second notification.
    assert_eq!(mac.book().await["unsent"], true);
    assert_eq!(server.versions(), [1]);
    let _ = reply.send(());

    mac.signed_in(&server);
    mac.hear(|frame| frame["type"] == "sync" && frame["unsent"] == false)
        .await;
    assert_eq!(server.versions(), [2]);
    assert_eq!(mac.text().await, final_text);

    let mut phone = Device::sign_in(&server).await;
    until_text("the phone has both edits", &mut phone, final_text).await;
}

#[tokio::test]
async fn each_account_has_its_own_notebook_on_a_device_and_a_page_of_one_writes_in_no_other() {
    let (ana, ben) = (NotesServer::start().await, NotesServer::start().await);
    let mut mac = Device::sign_in(&ana).await;
    mac.write("Finish the total").await;
    until("the server of Ana has her note", || ana.versions() == [1]).await;
    let (of_ana, book) = (mac.notebook.state().unwrap(), mac.book().await);

    let (_storage, network) = ben.device().await;
    mac.notebook
        .follow(Some(ben.user()), Reach::Synced, &network);
    assert_ne!(mac.notebook.state(), Some(of_ana));
    assert_eq!(mac.text().await, "");
    let late = json!({"type": "edit", "view": "view", "leaf": DAY, "seq": 2, "epoch": book["epoch"], "base": book["leaves"][0]["rev"], "change": {"text": {"at": 16, "remove": 0, "insert": " today"}}});
    mac.notebook.frame(of_ana, &late.to_string());
    mac.write("Gift cards are not coupons").await;
    until("the server of Ben has his note", || ben.versions() == [1]).await;
    assert_eq!(mac.text().await, "Gift cards are not coupons");

    mac.signed_in(&ana);
    assert_eq!(mac.text().await, "Finish the total");
    assert_eq!(ana.versions(), [1]);
}

#[tokio::test]
async fn an_account_that_waits_for_approval_writes_into_no_other_accounts_notebook() {
    let (ana, ben) = (NotesServer::start().await, NotesServer::start().await);
    let mut mac = Device::sign_in(&ana).await;
    mac.write("Finish the total").await;
    until("the server of Ana has her note", || ana.versions() == [1]).await;
    mac.signed_out();

    let (_storage, network) = ben.device().await;
    mac.notebook
        .follow(Some(ben.user()), Reach::Approval, &network);
    assert_eq!(mac.text().await, "");
    mac.write("Gift cards are not coupons").await;
    mac.notebook
        .follow(Some(ben.user()), Reach::Synced, &network);
    until("the server of Ben has his note", || ben.versions() == [1]).await;

    mac.signed_in(&ana);
    assert_eq!(mac.text().await, "Finish the total");
}

#[tokio::test]
async fn a_write_that_a_stopped_sync_left_without_an_answer_goes_out_at_the_next_sign_in() {
    let server = NotesServer::start().await;
    let mut mac = Device::sign_in(&server).await;
    until("the Mac read the empty project", || mac.read_the_project()).await;
    mac.signed_out();
    mac.write("Finish the total").await;
    let desk = Arc::clone(&mac.notebook.open.as_ref().unwrap().desk);
    desk.work(Notes::push).await.unwrap();

    mac.signed_in(&server);
    until("the server has the note", || server.versions() == [1]).await;
}

#[tokio::test]
async fn the_notes_of_a_deleted_account_stay_on_the_device_and_join_the_next_account() {
    let (ana, ben) = (NotesServer::start().await, NotesServer::start().await);
    let mut mac = Device::sign_in(&ana).await;
    mac.write("Finish the total").await;
    until("the server of Ana has her note", || ana.versions() == [1]).await;

    assert!(mac.notebook.orphan(Some(ana.user())));
    mac.signed_out();
    let book = mac.book().await;
    assert_eq!(
        (&book["reach"], &book["leaves"][0]["body"]["text"]),
        (&json!("here"), &json!("Finish the total"))
    );

    let (_storage, network) = ben.device().await;
    mac.notebook
        .follow(Some(ben.user()), Reach::Synced, &network);
    until_text("Ben has the note", &mut mac, "Finish the total").await;
    until("the server of Ben has the note", || ben.versions() == [1]).await;
}

#[tokio::test]
async fn a_phone_has_a_notebook_only_after_an_account_brought_one() {
    let server = NotesServer::start().await;
    let mut phone = Device::without_account(&server, false);
    assert_eq!(phone.notebook.state(), None);

    server.sign_in(&phone.network).await;
    phone.signed_in(&server);
    phone.write("Finish the total").await;
    phone.signed_out();
    assert_eq!(phone.text().await, "Finish the total");

    let root = kodosi_os::fs::canonicalize(phone.root.path()).unwrap();
    phone.notebook.shutdown().await;
    phone.notebook = Notebook::load(&root, false);
    phone.signed_out();
    assert_eq!(phone.text().await, "Finish the total");
}

#[tokio::test]
async fn shutdown_keeps_queued_edits_even_when_the_view_stopped_reading() {
    let server = NotesServer::start().await;
    let mut mac = Device::without_account(&server, true);
    let book = mac.book().await;
    for _ in 0..=SAID {
        mac.send(&json!({"type": "open", "view": "view", "today": TODAY}));
    }
    mac.send(&json!({
        "type": "edit", "view": "view", "leaf": DAY, "seq": 1,
        "epoch": book["epoch"], "base": 1,
        "change": {"text": {"at": 0, "remove": 0, "insert": "Before quitting"}}
    }));
    timeout(PATIENCE, mac.notebook.shutdown()).await.unwrap();
    let root = kodosi_os::fs::canonicalize(mac.root.path()).unwrap();
    mac.notebook = Notebook::load(&root, true);
    mac.signed_out();
    assert_eq!(mac.text().await, "Before quitting");
}
