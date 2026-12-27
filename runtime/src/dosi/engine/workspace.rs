//! `SOUL.md` and `MEMORY.md`. Edits of the person come from Settings, from the folder where
//! Dosi's agent works and from their other computers, and reach the other two places.
use super::{DosiFile, Engine, PerFile, folder, saves::PendingSave};
use crate::{
    Error, Result,
    dosi::{
        DosiFileText, DosiLog, MAX_INSTRUCTIONS_BYTES, MAX_MEMORY_BYTES, MAX_MEMORY_LINES,
        SharedText, WorkspaceEdit, WorkspaceResult, WorkspaceWrite, check_memory,
        files::memory_lines, store::Book,
    },
    network,
    text::Text,
};
use std::path::Path;

#[derive(Default)]
pub(super) struct File {
    /// The person's words. Without them the ones that Dosi comes with count.
    pub text: Option<String>,
    /// The copy in the folder cannot be used. Dosi was told.
    pub unusable: bool,
    /// The way to the person's other computers. Without an account there is none.
    save: Option<PendingSave>,
}

impl DosiFile {
    fn edit(self, text: Option<&str>) -> WorkspaceEdit {
        let text = text
            .map(str::trim)
            .filter(|text| match self {
                Self::Instructions => !text.is_empty() && *text != folder::DEFAULT_SOUL.trim(),
                Self::Memory => folder::has_memory_content(text),
            })
            .map(str::to_owned);
        WorkspaceEdit { file: self, text }
    }
}

impl Engine {
    pub(super) fn text(&self, file: DosiFile) -> &str {
        self.files[file]
            .text
            .as_deref()
            .unwrap_or_else(|| file.original())
    }

    fn keep(&mut self, edit: &WorkspaceEdit) -> std::io::Result<()> {
        self.chat.store.set_text(self.chat.book(), edit)?;
        self.files[edit.file].text.clone_from(&edit.text);
        Ok(())
    }

    /// Opens the files of the account that Dosi now works for. The first one to sign in takes
    /// along what was written here before.
    pub(super) fn open_files(&mut self, joining: bool) {
        let store = &self.chat.store;
        for file in DosiFile::ALL {
            let user = self.chat.book_user();
            self.files[file] = File {
                text: store.text(self.chat.book(), file),
                unusable: false,
                save: user.map(|user| PendingSave::open(store, user, file)),
            };
        }
        for file in DosiFile::ALL {
            if joining
                && self.files[file].text.is_none()
                && let text @ Some(_) = self.chat.store.text(Book::Local, file)
                && let Err(error) = self.keep(&WorkspaceEdit { file, text })
            {
                tracing::warn!(%error, file = file.name(), "Dosi's file did not go with the account");
            }
        }
    }

    /// The server answered a read of the log, which has the files too.
    pub(crate) fn synced(&mut self, generation: u64, mut result: network::Result<DosiLog>) {
        if generation != self.chat.generation() {
            return;
        }
        let from_its_start = !self.chat.ready();
        let shown = self.chat.conversation_id().map(str::to_owned);
        let (files, sequence) = result.as_mut().map_or_default(|log| {
            let files = std::mem::take(&mut log.files);
            (files, log.sequence)
        });
        let Some(heard) = self.chat.synced(generation, result) else {
            if generation != self.chat.generation() {
                // The server lost its records, so no answer comes any more.
                self.quiet();
                for file in DosiFile::ALL {
                    if let Some(save) = &mut self.files[file].save {
                        save.reset();
                    }
                }
            }
            return;
        };
        // A first read can bring several earlier conversations. Only leaving the one on screen
        // ends the work here, and then nothing of what was heard is about this work.
        if shown.is_some() && shown.as_deref() != self.chat.conversation_id() {
            self.replaced();
        } else {
            self.heard(heard);
        }
        for file in DosiFile::ALL {
            self.file_synced(file, files[file].clone(), sequence, from_its_start);
        }
    }

    /// Takes over what another computer changed, or offers the server a file that it lacks.
    fn file_synced(
        &mut self,
        file: DosiFile,
        text: Option<SharedText>,
        sequence: u64,
        from_its_start: bool,
    ) {
        let Some(save) = &mut self.files[file].save else {
            return;
        };
        match text {
            Some(text) => {
                if let Some(SharedText { text }) = save.receive(text, sequence)
                    && let Err(error) = self.adopt(&WorkspaceEdit { file, text }, &[])
                {
                    tracing::warn!(%error, file = file.name(), "Dosi's file from another computer was not kept");
                }
            }
            None if from_its_start && !save.waits() => self.offer(file),
            None => {}
        }
    }

    fn offer(&mut self, file: DosiFile) {
        let Some(text) = self.files[file].text.clone() else {
            return;
        };
        let local = self.chat.store.text(Book::Local, file);
        let taken = local.as_ref() == Some(&text);
        let edit = WorkspaceEdit {
            file,
            text: Some(text),
        };
        if let Err(error) = self.share_edit(edit, false) {
            tracing::warn!(%error, file = file.name(), "Dosi's file was not queued");
        } else if taken {
            // It is this account's now. The next one to sign in here must not get it.
            let none = WorkspaceEdit { file, text: None };
            drop(self.chat.store.set_text(Book::Local, &none));
        }
    }

    /// Queues an edit for the person's other computers.
    fn share_edit(&mut self, edit: WorkspaceEdit, from_settings: bool) -> std::io::Result<()> {
        if let Some(save) = &mut self.files[edit.file].save {
            self.chat.out.snapshot |= save.problem().is_some();
            save.stage(edit, from_settings)?;
        }
        Ok(())
    }

    /// The edits to send to the server now.
    pub(crate) fn next_saves(&mut self) -> Vec<WorkspaceWrite> {
        if !self.chat.ready() || self.chat.server_rests() {
            return Vec::new();
        }
        let files = [&mut self.files.instructions, &mut self.files.memory];
        let saves = files.into_iter().filter_map(|file| file.save.as_mut());
        saves.filter_map(PendingSave::next).collect()
    }

    /// The server answered a write of `next_saves`, which `generation` belongs to.
    pub(crate) fn saved(
        &mut self,
        generation: u64,
        edit: &WorkspaceEdit,
        result: network::Result<WorkspaceResult>,
    ) {
        let current = generation == self.chat.generation();
        let Some(save) = self.files[edit.file].save.as_mut().filter(|_| current) else {
            return;
        };
        let retry = result.as_ref().is_err_and(network::Error::retry_dosi_save);
        if retry {
            self.chat.pause();
        } else if let Err(error) = &result {
            tracing::warn!(%error, file = edit.file.name(), "Dosi's file was not shared");
        }
        save.saved(edit, result);
        self.chat.out.snapshot |= save.problem().is_some();
    }

    fn displayed(&self, file: DosiFile) -> DosiFileText {
        let text = self.text(file);
        DosiFileText {
            revision: WorkspaceWrite::fingerprint(Some(text)),
            text: text.to_owned(),
            edited: self.files[file].text.is_some(),
        }
    }

    pub(super) fn file_problem(&self, file: DosiFile) -> Option<Text> {
        if self.files[file].unusable {
            return Some(text!(
                "{name} on this computer is too long or damaged, so Dosi does not use it. Save here to replace it.",
                name = file.name()
            ));
        }
        self.files[file].save.as_ref()?.problem()
    }

    pub(crate) fn read_file(&mut self, file: DosiFile) -> DosiFileText {
        self.sync_local_files();
        self.displayed(file)
    }

    pub(crate) fn write_file(
        &mut self,
        file: DosiFile,
        revision: &str,
        text: Option<&str>,
    ) -> Result<DosiFileText> {
        if let (DosiFile::Memory, Some(text)) = (file, text) {
            check_memory(text)?;
        }
        if self.read_file(file).revision != revision {
            return Err(Error::Refused(text!(
                "This file changed. Reload it before saving."
            )));
        }
        let edit = file.edit(text);
        self.adopt(&edit, &[file])?;
        self.share_edit(edit, true)?;
        Ok(self.displayed(file))
    }

    /// Takes over a text, and writes it into the folder. An unread edit there stays,
    /// unless the file is one to `replace`.
    pub(super) fn adopt(&mut self, edit: &WorkspaceEdit, replace: &[DosiFile]) -> Result<()> {
        if self.files[edit.file].text != edit.text {
            self.keep(edit)?;
            self.renew_agent();
            self.chat.out.snapshot = true;
        } else if replace.is_empty() {
            return Ok(());
        }
        self.prepare_folder(replace)?;
        for file in replace {
            self.chat.out.snapshot |= std::mem::take(&mut self.files[*file].unusable);
        }
        Ok(())
    }

    /// Remember the skill list that goes into this agent's instructions. Opening the folder
    /// or saving a setting must not replace the list that a running agent knows.
    pub(super) fn prepare_agent_folder(&mut self) -> std::io::Result<()> {
        self.prepare_folder(&[])?;
        self.skills_text = Some(folder::listed_skills(&self.folder));
        Ok(())
    }

    pub(super) fn prepare_folder(&mut self, replace: &[DosiFile]) -> std::io::Result<()> {
        let texts = PerFile::of(|file| {
            (replace.contains(&file) || self.can_mirror(file))
                .then(|| mirrored_text(self.text(file)))
        });
        folder::prepare(&self.folder, &texts)?;
        let user = self.chat.book_user();
        let mut changed = false;
        for file in DosiFile::ALL {
            let Some(text) = &texts[file] else {
                continue;
            };
            let hash = Some(crate::hex::sha256_hex(text.as_bytes()));
            changed |= self.saved.mirrored_user != user || *self.saved.mirrored(file) != hash;
            self.saved.mirrored_user = user;
            *self.saved.mirrored(file) = hash;
        }
        if changed {
            self.save();
        }
        Ok(())
    }

    fn disk_edit(&mut self, file: DosiFile) -> Option<LocalFileEdit> {
        let path = self.folder.join(file.name());
        if self.saved.mirrored_user != self.chat.book_user() {
            return matches!(path.try_exists(), Ok(false)).then_some(LocalFileEdit::Unchanged);
        }
        let hash = self.saved.mirrored(file).clone();
        Some(read_edited_file(
            &path,
            hash.as_deref(),
            hash.is_none() && self.files[file].text.is_none(),
            match file {
                DosiFile::Instructions => (MAX_INSTRUCTIONS_BYTES, usize::MAX),
                DosiFile::Memory => (MAX_MEMORY_BYTES, MAX_MEMORY_LINES),
            },
        ))
    }

    fn can_mirror(&mut self, file: DosiFile) -> bool {
        matches!(self.disk_edit(file), Some(LocalFileEdit::Unchanged))
    }

    pub(super) fn sync_local_files(&mut self) {
        self.sync_files(false);
        // Check for new or edited skills before reusing an idle agent. A fresh launch reads
        // them after installing the bundled skills, and a turn in progress keeps its prompt.
        if self.turn.is_none()
            && self.process.is_some()
            && let Some(known) = &self.skills_text
            && folder::listed_skills(&self.folder) != *known
        {
            self.renew_agent();
        }
    }

    /// Takes over edits in the folder. What Dosi's agent may have written itself needs no new one.
    pub(super) fn sync_files(&mut self, by_agent: bool) {
        for file in DosiFile::ALL {
            let Some(edit) = self.disk_edit(file) else {
                continue;
            };
            let (text, hash) = match edit {
                LocalFileEdit::TooLarge | LocalFileEdit::Invalid => {
                    self.note_unusable(file, matches!(edit, LocalFileEdit::TooLarge));
                    continue;
                }
                LocalFileEdit::Unchanged | LocalFileEdit::Changed(..) => {
                    self.chat.out.snapshot |= std::mem::take(&mut self.files[file].unusable);
                    let LocalFileEdit::Changed(text, hash) = edit else {
                        continue;
                    };
                    (text, hash)
                }
            };
            let edit = file.edit(Some(&text));
            if self.files[file].text != edit.text {
                if let Err(error) = self
                    .share_edit(edit.clone(), false)
                    .and_then(|()| self.keep(&edit))
                {
                    tracing::warn!(%error, file = file.name(), "Dosi could not save a local edit");
                    continue;
                }
                if file == DosiFile::Instructions || !by_agent {
                    self.renew_agent();
                }
                self.chat.out.snapshot = true;
            }
            *self.saved.mirrored(file) = Some(hash);
            self.save();
        }
    }

    fn note_unusable(&mut self, file: DosiFile, too_large: bool) {
        if std::mem::replace(&mut self.files[file].unusable, true) {
            return;
        }
        self.chat.out.snapshot = true;
        let name = file.name();
        tracing::warn!(
            file = name,
            too_large,
            "Dosi's file in the folder cannot be used"
        );
        let (problem, cure) = match file {
            _ if !too_large => ("is not valid UTF-8 text".to_owned(), String::new()),
            DosiFile::Instructions => {
                let kib = MAX_INSTRUCTIONS_BYTES / 1024;
                (
                    format!("exceeds the {kib} KiB sync limit"),
                    format!(" Trim `{name}` below {kib} KiB to sync it."),
                )
            }
            DosiFile::Memory => (
                format!(
                    "exceeds the {MAX_MEMORY_LINES}-line / {} KiB limit",
                    MAX_MEMORY_BYTES / 1024
                ),
                format!(
                    " Trim `{name}`—move longer notes into `notes/` with one-line pointers—to sync it."
                ),
            ),
        };
        self.notes.push(format!(
            "(Kodosi note: `{name}` {problem}, so your local edit was kept on disk but not synced or loaded into your instructions.{cure})"
        ));
    }
}

fn mirrored_text(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        String::new()
    } else {
        format!("{trimmed}\n")
    }
}

enum LocalFileEdit {
    Unchanged,
    Changed(String, String),
    TooLarge,
    Invalid,
}

fn read_edited_file(
    path: &Path,
    mirrored_hash: Option<&str>,
    adopt_without_mirror: bool,
    (max_bytes, max_lines): (usize, usize),
) -> LocalFileEdit {
    use std::io::Read as _;

    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return LocalFileEdit::Unchanged;
        }
        Err(_) => return LocalFileEdit::Invalid,
    };
    let mut bytes = Vec::new();
    let most = u64::try_from(max_bytes + 1).unwrap_or(u64::MAX);
    if file.take(most).read_to_end(&mut bytes).is_err() {
        return LocalFileEdit::Invalid;
    }
    if bytes.len() > max_bytes {
        return LocalFileEdit::TooLarge;
    }
    let Ok(text) = String::from_utf8(bytes) else {
        return LocalFileEdit::Invalid;
    };
    if memory_lines(&text) > max_lines {
        return LocalFileEdit::TooLarge;
    }
    if text.contains('\0') {
        return LocalFileEdit::Invalid;
    }
    let hash = crate::hex::sha256_hex(text.as_bytes());
    if mirrored_hash == Some(hash.as_str()) {
        return LocalFileEdit::Unchanged;
    }
    if mirrored_hash.is_none() && !adopt_without_mirror {
        return LocalFileEdit::Unchanged;
    }
    LocalFileEdit::Changed(text, hash)
}
