use serde_json::{Value, json};
use tokio::time::timeout;

use super::*;
use crate::network::NotesServer;

const TODAY: &str = "2026-11-28";
const DAY: &str = "day:2026-11-28";
const PATIENCE: Duration = Duration::from_secs(20);

/// How long the person pauses in the tests, so that what they write goes out at once.
const PAUSE: Duration = Duration::from_millis(10);

struct Device {
    notebook: Notebook,
    network: BackendClient,
    root: tempfile::TempDir,
}

impl Device {
    async fn sign_in(server: &NotesServer) -> Self {
        Self::sign_in_pausing(server, PAUSE).await
    }

    async fn sign_in_pausing(server: &NotesServer, pause: Duration) -> Self {
        let (root, network) = server.device().await;
        let mut notebook = Notebook::load(&kodosi_os::fs::canonicalize(root.path()).unwrap());
        notebook.quiet = pause;
        assert!(notebook.account(Some(server.user()), &network));
        let mut device = Self {
            notebook,
            network,
            root,
        };
        device.day().await;
        device
    }

    /// Waits for the next message for the views that matches.
    async fn hear(&mut self, wanted: impl Fn(&Value) -> bool + Send + Sync) -> Value {
        let heard = timeout(PATIENCE, async {
            loop {
                for frame in self.notebook.said().await {
                    let frame: Value = serde_json::from_str(&frame).unwrap();
                    if wanted(&frame) {
                        return frame;
                    }
                }
            }
        });
        heard.await.expect("the views never heard")
    }

    /// The day's revision and text as a view receives them when it opens.
    async fn day(&mut self) -> (u64, String) {
        let open = json!({"type": "open", "view": "view", "today": TODAY});
        self.notebook.frame(&open.to_string());
        let book = self.hear(|frame| frame["type"] == "book").await;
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

    async fn text(&mut self) -> String {
        self.day().await.1
    }

    /// Writes the day and waits until the notebook keeps it. It goes out once the person pauses.
    async fn write(&mut self, text: &str) {
        let base = self.day().await.0;
        let edit = json!({"type": "edit", "view": "view", "leaf": DAY, "seq": 1, "base": base, "text": text});
        self.notebook.frame(&edit.to_string());
        self.hear(|frame| frame["type"] == "saved").await;
    }

    /// Waits until the views hear whether the other devices have room for more notes.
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

    /// Simulates the app quitting, the device losing the notebook's files, and the app restarting.
    async fn start_again_without_the_notebook(&mut self, server: &NotesServer) {
        self.notebook.account(None, &self.network);
        let folder = self.root.path().join(FOLDER);
        std::fs::remove_dir_all(folder.join(server.user().to_string())).unwrap();
        assert!(self.notebook.account(Some(server.user()), &self.network));
        self.day().await;
    }
}

/// Waits until `done` holds, which checks the server or the files of a device.
async fn until(what: &str, mut done: impl FnMut() -> bool) {
    let waited = timeout(PATIENCE, async {
        while !done() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    });
    assert!(waited.await.is_ok(), "never happened: {what}");
}

/// Waits until a device's text of the day is `text`.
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
async fn a_write_whose_answer_never_came_is_not_taken_for_a_change_of_another_device() {
    let server = NotesServer::start().await;
    let mut mac = Device::sign_in(&server).await;
    until("the Mac read the empty project", || mac.read_the_project()).await;

    server.lose_an_answer();
    mac.write("One coupon for each").await;
    until("the server took the note", || server.versions() == [1]).await;
    mac.write("One coupon for each order").await;
    until("the server has what the person wrote on", || {
        server.versions() == [2]
    })
    .await;
    assert_eq!(server.conflicts(), 1);
    assert_eq!(mac.text().await, "One coupon for each order");

    let mut phone = Device::sign_in(&server).await;
    until_text(
        "the phone has the note",
        &mut phone,
        "One coupon for each order",
    )
    .await;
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
    phone.notebook.account(None, &phone.network);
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
async fn a_device_whose_notes_project_is_gone_gives_the_notes_to_a_new_one() {
    let server = NotesServer::start().await;
    let mut mac = Device::sign_in(&server).await;
    mac.write("Finish the total").await;
    until("the server has the note", || server.versions() == [1]).await;

    server.lose_the_project();
    mac.write("Finish the total\n[ ] Ask Leo").await;
    until("a new project has the note", || {
        server.made() == 2 && server.versions() == [1]
    })
    .await;
    assert_eq!(mac.text().await, "Finish the total\n[ ] Ask Leo");

    let mut phone = Device::sign_in(&server).await;
    until_text(
        "the phone has the note",
        &mut phone,
        "Finish the total\n[ ] Ask Leo",
    )
    .await;
}

/// The server drops the notes project of a person who starts fresh, and each device that the
/// person approves again brings what it kept to the new one.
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
    assert_eq!(mac.network.notes_read(None).await.unwrap().units.len(), 1);
}
