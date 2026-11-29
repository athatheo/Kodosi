use serde_json::{Value, json};
use tokio::time::timeout;

use super::*;
use crate::network::NotesServer;

const TODAY: &str = "2026-11-28";
const DAY: &str = "day:2026-11-28";
const PATIENCE: Duration = Duration::from_secs(20);

struct Device {
    notebook: Notebook,
    network: BackendClient,
    root: tempfile::TempDir,
}

impl Device {
    async fn sign_in(server: &NotesServer) -> Self {
        let (root, network) = server.device().await;
        let mut notebook = Notebook::load(&kodosi_os::fs::canonicalize(root.path()).unwrap());
        assert!(notebook.account(Some(server.user()), &network));
        let device = Self {
            notebook,
            network,
            root,
        };
        device.day();
        device
    }

    fn send(&self, message: &Value) -> Vec<Value> {
        self.notebook
            .frame(&message.to_string())
            .iter()
            .map(|frame| serde_json::from_str(frame).unwrap())
            .collect()
    }

    /// The day's revision and text as a view receives them when it opens.
    fn day(&self) -> (u64, String) {
        let book = &self.send(&json!({"type": "open", "view": "view", "today": TODAY}))[0];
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

    fn text(&self) -> String {
        self.day().1
    }

    fn write_on(&self, text: &str) {
        let base = self.day().0;
        self.send(
            &json!({"type": "edit", "view": "view", "leaf": DAY, "seq": 1, "base": base, "text": text}),
        );
    }

    /// Writes the day as a person who then leaves the app would, so the change is pushed without
    /// the debounce.
    fn write(&self, text: &str) {
        self.write_on(text);
        self.notebook.hurry();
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
    fn start_again_without_the_notebook(&mut self, server: &NotesServer) {
        self.notebook.account(None, &self.network);
        let folder = self.root.path().join(FOLDER);
        std::fs::remove_dir_all(folder.join(server.user().to_string())).unwrap();
        assert!(self.notebook.account(Some(server.user()), &self.network));
        self.day();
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

#[tokio::test]
async fn a_note_written_on_one_device_shows_on_the_other() {
    let server = NotesServer::start().await;
    let mac = Device::sign_in(&server).await;
    mac.write("Finish the total\n[ ] Ask Leo");
    until("the server has the note", || server.versions() == [1]).await;

    let mut phone = Device::sign_in(&server).await;
    until("the phone has the note", || {
        phone.text() == "Finish the total\n[ ] Ask Leo"
    })
    .await;

    mac.write("Finish the total\n[x] Ask Leo");
    until("the server has the change", || server.versions() == [2]).await;
    phone.notebook.project_changed(Some(2));
    let told = timeout(PATIENCE, async {
        loop {
            let frames = phone.notebook.said().await;
            let ticked = frames.iter().any(|frame| {
                let frame: Value = serde_json::from_str(frame).unwrap();
                frame["type"] == "leaf"
                    && frame["leaf"] == DAY
                    && frame["body"]["text"] == "Finish the total\n[x] Ask Leo"
            });
            if ticked {
                break;
            }
        }
    });
    assert!(told.await.is_ok(), "the view of the phone never heard");
}

#[tokio::test]
async fn what_a_person_writes_goes_out_once_when_they_pause() {
    let server = NotesServer::start().await;
    let mac = Device::sign_in(&server).await;
    until("the Mac read the empty project", || mac.read_the_project()).await;

    mac.write_on("One coupon");
    tokio::time::sleep(QUIET / 2).await;
    mac.write_on("One coupon for each order");
    until("the server has the note", || !server.versions().is_empty()).await;
    tokio::time::sleep(QUIET / 4).await;
    assert_eq!(server.versions(), [1]);

    let phone = Device::sign_in(&server).await;
    until("the phone has the note", || {
        phone.text() == "One coupon for each order"
    })
    .await;
}

#[tokio::test]
async fn two_devices_that_wrote_the_same_day_while_apart_keep_both_writings() {
    let server = NotesServer::start().await;
    let mac = Device::sign_in(&server).await;
    let phone = Device::sign_in(&server).await;
    until("both devices read the empty project", || {
        mac.read_the_project() && phone.read_the_project()
    })
    .await;

    mac.write("Finish the total");
    until("the server has the note of the Mac", || {
        server.versions() == [1]
    })
    .await;
    phone.write("Gift cards are not coupons");
    until("the server has both writings", || server.versions() == [2]).await;
    assert_eq!(server.conflicts(), 1);
    let both = "Finish the total\nGift cards are not coupons";
    assert_eq!(phone.text(), both);

    mac.notebook.project_changed(None);
    until("the Mac has both writings", || mac.text() == both).await;
    assert_eq!(server.versions(), [2]);
}

#[tokio::test]
async fn a_write_whose_answer_never_came_is_not_taken_for_a_change_of_another_device() {
    let server = NotesServer::start().await;
    let mac = Device::sign_in(&server).await;
    until("the Mac read the empty project", || mac.read_the_project()).await;

    server.lose_an_answer();
    mac.write("One coupon for each");
    until("the server took the note", || server.versions() == [1]).await;
    mac.write("One coupon for each order");
    until("the server has what the person wrote on", || {
        server.versions() == [2]
    })
    .await;
    assert_eq!(server.conflicts(), 1);
    assert_eq!(mac.text(), "One coupon for each order");

    let phone = Device::sign_in(&server).await;
    until("the phone has the note", || {
        phone.text() == "One coupon for each order"
    })
    .await;
}

#[tokio::test]
async fn a_server_that_lost_the_notes_gets_them_again_and_the_device_keeps_them() {
    let server = NotesServer::start().await;
    let mac = Device::sign_in(&server).await;
    mac.write("Finish the total");
    until("the server has the note", || server.versions() == [1]).await;

    server.lose_the_notes();
    mac.notebook.project_changed(None);
    until("the server has the note again", || server.versions() == [1]).await;
    assert_eq!(mac.text(), "Finish the total");
}

#[tokio::test]
async fn a_device_that_lost_its_notebook_gets_the_notes_again_when_it_starts() {
    let server = NotesServer::start().await;
    let mac = Device::sign_in(&server).await;
    mac.write("Finish the total");
    until("the server has the note", || server.versions() == [1]).await;
    let mut phone = Device::sign_in(&server).await;
    until("the phone has the note", || {
        phone.text() == "Finish the total"
    })
    .await;

    phone.start_again_without_the_notebook(&server);
    until("the phone has the note again", || {
        phone.text() == "Finish the total"
    })
    .await;
}

#[tokio::test]
async fn a_note_that_a_device_heard_of_and_has_no_longer_merges_with_what_the_person_writes() {
    let server = NotesServer::start().await;
    let mac = Device::sign_in(&server).await;
    mac.write("Finish the total");
    until("the server has the note", || server.versions() == [1]).await;
    let mut phone = Device::sign_in(&server).await;
    until("the phone has the note", || {
        phone.text() == "Finish the total"
    })
    .await;

    let file = phone.heard_file(&server);
    let mut heard: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    heard["units"] = json!(0);
    phone.notebook.account(None, &phone.network);
    std::fs::write(&file, heard.to_string()).unwrap();
    phone.start_again_without_the_notebook(&server);
    phone.write("Gift cards are not coupons");
    until("the server has both writings", || server.versions() == [2]).await;
    assert_eq!(phone.text(), "Finish the total\nGift cards are not coupons");
}

#[tokio::test]
async fn a_device_whose_notes_project_is_gone_gives_the_notes_to_a_new_one() {
    let server = NotesServer::start().await;
    let mac = Device::sign_in(&server).await;
    mac.write("Finish the total");
    until("the server has the note", || server.versions() == [1]).await;

    server.lose_the_project();
    mac.write("Finish the total\n[ ] Ask Leo");
    until("a new project has the note", || {
        server.made() == 2 && server.versions() == [1]
    })
    .await;
    assert_eq!(mac.text(), "Finish the total\n[ ] Ask Leo");

    let phone = Device::sign_in(&server).await;
    until("the phone has the note", || {
        phone.text() == "Finish the total\n[ ] Ask Leo"
    })
    .await;
}

#[tokio::test]
async fn a_full_project_is_not_gone_and_gets_the_note_once_it_has_room() {
    let server = NotesServer::start().await;
    let mac = Device::sign_in(&server).await;
    until("the Mac read the empty project", || mac.read_the_project()).await;

    server.fill(true);
    mac.write("Finish the total");
    until("the server refused the note", || {
        server.refused_as_full() == 1
    })
    .await;
    tokio::time::sleep(Duration::from_millis(2500)).await;
    assert_eq!(server.refused_as_full(), 1);

    server.fill(false);
    mac.notebook.project_changed(None);
    until("the server has the note", || server.versions() == [1]).await;
    assert_eq!(server.made(), 1);
    assert_eq!(mac.network.notes_read(None).await.unwrap().units.len(), 1);
}
