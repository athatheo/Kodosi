//! `SOUL.md` and `MEMORY.md`: no edit is lost, none silently replaces another one, and none reaches
//! another account.

use super::rig::*;
use crate::dosi::{
    MAX_MEMORY_BYTES, MAX_MEMORY_LINES, WorkspaceResult, engine::folder::DEFAULT_MEMORY,
    store::Store,
};

const SOUL: DosiFile = DosiFile::Instructions;
const MEMORY: DosiFile = DosiFile::Memory;

impl Rig {
    /// An edit in Settings, which goes to the server later.
    fn edit(&mut self, file: DosiFile, text: Option<&str>) {
        let revision = self.engine.read_file(file).revision;
        self.engine.write_file(file, &revision, text).unwrap();
    }

    fn text(&mut self, file: DosiFile) -> String {
        self.engine.read_file(file).text
    }

    fn path(&self, name: &str) -> std::path::PathBuf {
        self.base.join("home/.kodosi/dosi").join(name)
    }

    /// An edit in the folder, by the person or the agent.
    fn write(&self, file: DosiFile, text: &str) {
        std::fs::write(self.path(file.name()), text).unwrap();
    }

    fn on_disk(&self, file: DosiFile) -> String {
        std::fs::read_to_string(self.path(file.name())).unwrap()
    }

    fn has_file_problem(&self) -> bool {
        let snapshot = self.engine.snapshot();
        snapshot.memory_problem.is_some() || snapshot.instructions_problem.is_some()
    }

    /// The save that goes to the server now, and what comes of it.
    fn saves(&mut self, result: network::Result<WorkspaceResult>) -> Option<String> {
        let edit = self.engine.next_saves().pop().unwrap().edit;
        let generation = self.engine.chat.generation();
        self.engine.saved(generation, &edit, result);
        edit.text
    }
}

#[tokio::test(start_paused = true)]
async fn the_last_edit_reaches_the_server_whatever_became_of_the_ones_before() {
    type Case = (fn(&mut Rig, &Net), Option<&'static str>);
    let not_answered: Case = (
        |rig, _| {
            rig.edit(MEMORY, Some("Edited."));
            rig.saves(Err(unanswered()));
        },
        Some("Edited."),
    );
    let not_answered_but_there: Case = (
        |rig, net| {
            rig.edit(MEMORY, Some("Sent."));
            net.set_text(MEMORY, "Sent.");
            rig.write(MEMORY, "Later.\n");
        },
        Some("Later."),
    );
    let replaced_on_its_way: Case = (
        |rig, net| {
            rig.edit(MEMORY, Some("First."));
            let first = rig.engine.next_saves().pop().unwrap().edit;
            rig.edit(MEMORY, Some("Second."));
            let generation = rig.engine.chat.generation();
            let confirmed = Ok(WorkspaceResult::Confirmed(1));
            rig.engine.saved(generation, &first, confirmed);
            let second = rig.saves(Err(unanswered())).unwrap();
            net.set_text(MEMORY, &second);
            rig.write(MEMORY, "Third.\n");
        },
        Some("Third."),
    );
    let refused: Case = (
        |rig, _| {
            rig.edit(MEMORY, Some("Too much."));
            rig.saves(Err(refusal()));
            assert!(rig.has_file_problem());
            rig.write(MEMORY, "Short.\n");
        },
        Some("Short."),
    );
    let not_kept_here: Case = (
        |rig, _| {
            let user = rig.shared.as_ref().unwrap().1;
            let store = Store::open(&rig.base.join("data"));
            let pending = store.pending_file(user, MEMORY);
            std::fs::create_dir(&pending).unwrap();
            rig.write(MEMORY, "From disk.\n");
            rig.text(MEMORY);
            assert!(rig.engine.next_saves().is_empty());
            std::fs::remove_dir(pending).unwrap();
        },
        Some("From disk."),
    );
    let cleared: Case = (
        |rig, net| {
            rig.edit(MEMORY, Some("First edit."));
            rig.edit(MEMORY, None);
            net.set_text(MEMORY, "First edit.");
        },
        None,
    );
    for (act, last) in [
        not_answered,
        not_answered_but_there,
        replaced_on_its_way,
        refused,
        not_kept_here,
        cleared,
    ] {
        let (net, mut rig, _) = person();
        rig.edit(MEMORY, Some("Before."));
        rig.tend();
        act(&mut rig, &net);
        rig.restart();
        assert_eq!(net.text(MEMORY).as_deref(), last);
        assert_eq!(rig.text(MEMORY), last.unwrap_or(DEFAULT_MEMORY));
        assert!(!rig.has_file_problem());
    }
}

#[tokio::test]
async fn an_edit_replaces_a_different_one_of_another_computer_only_if_the_person_says_so() {
    let (net, mut rig, _) = person();
    rig.edit(SOUL, Some("Before."));
    rig.tend();
    rig.edit(SOUL, Some("Local."));
    net.set_text(SOUL, "Remote.");
    rig.restart();
    rig.nudge();
    assert_eq!(rig.text(SOUL), "Local.");
    assert!(rig.has_file_problem());
    assert_eq!(net.text(SOUL).unwrap(), "Remote.");
    rig.edit(SOUL, Some("Local."));
    rig.tend();
    assert_eq!(net.text(SOUL).unwrap(), "Local.");
    rig.restart();
    assert!(!rig.has_file_problem());
}

#[tokio::test]
async fn the_agent_and_the_other_computers_get_every_edit() {
    let (net, mut studio, phone) = person();
    studio.edit(SOUL, Some("Never sent."));
    studio.edit(MEMORY, Some("Keep this."));
    studio.edit(SOUL, None);
    studio.tend();
    let mut laptop = Rig::shared(&net, phone.user, "Laptop");
    assert!(!laptop.engine.read_file(SOUL).edited);
    assert_eq!(laptop.text(MEMORY), "Keep this.");

    studio.send("First");
    studio.idle().await;
    studio.write(SOUL, "Speak plainly.");
    studio.write(MEMORY, "# Memory\n\nLives in Athens.");
    let skill = studio.path("skills/weekly-brief");
    std::fs::create_dir_all(&skill).unwrap();
    let header = "---\nname: weekly-brief\ndescription: Use for Friday summaries.\n---\n";
    std::fs::write(skill.join("SKILL.md"), header).unwrap();
    studio.send("Second");
    studio.idle().await;
    let arguments = studio.file("arguments");
    let launch = arguments.lines().last().unwrap();
    for words in [
        "Speak plainly.",
        "Lives in Athens.",
        "skills/weekly-brief/SKILL.md",
        "Use for Friday summaries.",
    ] {
        assert!(launch.contains(words), "{words}");
    }
    // Looking at the workspace must not make an idle provider appear to know the new skill.
    let updated = header.replace("Friday summaries", "Monday updates");
    std::fs::write(skill.join("SKILL.md"), updated).unwrap();
    studio.engine.folder().unwrap();
    studio.send("Third");
    studio.idle().await;
    assert!(
        studio
            .file("arguments")
            .lines()
            .last()
            .unwrap()
            .contains("Monday updates")
    );
    laptop.nudge();
    assert_eq!(laptop.text(SOUL), "Speak plainly.");
    assert_eq!(laptop.on_disk(MEMORY), "# Memory\n\nLives in Athens.\n");

    // A server that lost everything gets the files of the first computer that comes.
    studio.edit(SOUL, Some("Be brief."));
    studio.tend();
    let mut server = net.lock();
    server.records.clear();
    server.files = Default::default();
    drop(server);
    studio.nudge();
    laptop.nudge();
    assert_eq!(net.text(SOUL).unwrap(), "Be brief.");
    assert_eq!(laptop.text(SOUL), "Be brief.");
}

#[tokio::test]
async fn settings_do_not_replace_a_file_that_changed_since_it_was_read() {
    let mut rig = Rig::new();
    rig.engine.folder().unwrap();
    for file in DosiFile::ALL {
        let read = rig.engine.read_file(file);
        rig.write(file, "Later edit");
        for change in [Some("Old draft"), None] {
            let saved = rig.engine.write_file(file, &read.revision, change);
            assert!(saved.is_err());
            assert_eq!(rig.on_disk(file), "Later edit");
        }
        rig.edit(file, Some("Accepted"));
        assert_eq!(rig.on_disk(file), "Accepted\n");
    }
}

#[tokio::test]
async fn a_file_that_cannot_be_used_stays_and_dosi_hears_why() {
    let (net, mut rig, _) = person();
    rig.send("Hello.");
    rig.idle().await;
    let revision = rig.engine.read_file(MEMORY).revision;
    let lines = "- line\n".repeat(MAX_MEMORY_LINES + 1);
    let saved = rig.engine.write_file(MEMORY, &revision, Some(&lines));
    assert!(saved.is_err());

    // Nothing reads the folder before the app starts again and a meeting uses it.
    let oversized = format!("# Memory\n\nprivate-{}\n", "a".repeat(MAX_MEMORY_BYTES));
    rig.write(MEMORY, &oversized);
    rig.write(SOUL, "Keep replies short.\n");
    rig.reopen();
    rig.engine.folder().unwrap();
    rig.join();
    rig.engine.meeting_folder().unwrap();
    assert_eq!(rig.on_disk(MEMORY), oversized);
    assert_eq!(net.text(MEMORY), None);
    assert_eq!(rig.on_disk(SOUL), "Keep replies short.\n");
    assert_eq!(net.text(SOUL).unwrap(), "Keep replies short.");

    rig.send("Second turn");
    rig.idle().await;
    assert!(rig.heard("MEMORY.md") > 0 && rig.heard("private-") == 0);
    net.set_text(MEMORY, "From laptop.");
    rig.nudge();
    assert_eq!(rig.on_disk(MEMORY), oversized);
    assert_eq!(rig.text(MEMORY), "From laptop.");
    assert!(rig.has_file_problem());
    rig.edit(MEMORY, Some("Short."));
    assert_eq!(rig.on_disk(MEMORY), "Short.\n");
    assert!(!rig.has_file_problem());
}

#[tokio::test]
async fn the_files_of_an_account_never_reach_another_one() {
    let mut rig = Rig::new();
    rig.edit(SOUL, Some("Be brief."));
    rig.edit(MEMORY, Some("Lives in Athens."));
    let (first, second) = (Net::default(), Net::default());
    // The first account takes along what nobody owned.
    rig.sign_in(&first, Uuid::now_v7());
    assert_eq!(first.text(SOUL).unwrap(), "Be brief.");
    assert_eq!(first.text(MEMORY).unwrap(), "Lives in Athens.");

    rig.edit(MEMORY, Some("Private, and not sent."));
    rig.write(SOUL, "Private, and not read.\n");
    let owner = rig.shared.take();
    for signed_out in [false, true] {
        if signed_out {
            rig.join();
        }
        rig.reopen();
        rig.engine.folder().unwrap();
        rig.sign_in(&second, Uuid::now_v7());
        for file in DosiFile::ALL {
            assert_eq!(second.text(file), None);
            assert!(!rig.engine.read_file(file).edited);
            assert!(!rig.on_disk(file).contains("Private"));
        }
        rig.shared = None;
    }
    rig.shared = owner;
    rig.restart();
    assert_eq!(first.text(MEMORY).unwrap(), "Private, and not sent.");
}
