use std::path::{Path, PathBuf};

use clap::{Args, Parser, Subcommand};
use documents::{Documents, Viewer};
use documents_cli::{Agents, Command, formats};

use crate::canvas::{CanvasAnswer, PipeEnds, pipe};
use crate::text::Text;

const STATE_FOLDER: &str = "documents";

#[derive(Parser)]
#[command(name = "kodosi doc", bin_name = "kodosi doc")]
struct DocumentCommand {
    #[command(subcommand)]
    action: DocumentAction,
}

#[derive(Subcommand)]
pub(crate) enum DocumentAction {
    #[command(flatten)]
    Edit(Command),
    /// Render each page, slide, sheet, or text screen as an image and print the image paths.
    Render(RenderArguments),
}

#[derive(Args)]
pub(crate) struct RenderArguments {
    /// Document, spreadsheet, presentation, PDF, or text file to render.
    pub file: PathBuf,
    /// Output directory for rendered images (defaults to a private terminal folder).
    #[arg(long)]
    pub out: Option<PathBuf>,
}

pub(crate) fn parse(arguments: Vec<String>) -> Result<DocumentAction, clap::Error> {
    DocumentCommand::try_parse_from(std::iter::once("doc".to_owned()).chain(arguments))
        .map(|command| command.action)
}

#[derive(Clone)]
pub(crate) struct DocumentHost {
    documents: Documents,
    agents: std::sync::Arc<Agents>,
}

impl DocumentHost {
    pub(crate) fn new(data_root: &Path) -> Self {
        let documents = Documents::new(data_root.join(STATE_FOLDER), formats());
        Self {
            agents: std::sync::Arc::new(Agents::new(documents.clone())),
            documents,
        }
    }

    pub(crate) async fn open(&self, path: &Path, viewer: Viewer) -> Result<PipeEnds, Text> {
        let pipe = self
            .documents
            .open(path, viewer)
            .await
            .map_err(|error| match error {
                documents::OpenError::Recovery(_) => {
                    text!("Kodosi could not restore this document's edit history.")
                }
                _ => Text::plain(error.to_string()),
            })?;
        Ok(pipe::carry(pipe))
    }

    pub(crate) async fn run(&self, viewer: &Viewer, command: Command) -> CanvasAnswer {
        match self.agents.run(viewer, command).await {
            Ok(text) => CanvasAnswer::Text { text, code: 0 },
            Err(error) => CanvasAnswer::Text {
                text: format!("{error}\n"),
                code: 1,
            },
        }
    }

    pub(crate) async fn close(&self) {
        self.documents.close().await;
    }

    pub(crate) async fn close_for_removal(&self, path: &Path) {
        self.documents.close_for_removal(path).await;
    }
}

impl pipe::Viewed for documents::Pipe {
    async fn send(&self, message: Vec<u8>) -> bool {
        Self::send(self, message).await.is_ok()
    }

    async fn receive(&mut self) -> Option<Vec<u8>> {
        Self::receive(self).await.map(|frame| frame.to_vec())
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use document::{CONTRACT, Frame, ToClient, ToDocument, contract};
    use serde_json::json;

    use super::*;

    fn viewer(name: &str) -> Viewer {
        Viewer {
            id: name.into(),
            name: name.into(),
            can_edit: true,
        }
    }

    fn join(name: &str) -> Vec<u8> {
        contract::encode_message(&ToDocument::Join {
            contract: CONTRACT,
            client: name.into(),
            epoch: 0,
            rev: 0,
            fresh: true,
        })
    }

    fn edit(seq: u64) -> Vec<u8> {
        contract::encode_message(&ToDocument::Change {
            seq,
            base: seq - 1,
            body: json!({"kind": "ops", "ops": [{
                "op": "replaceText", "find": (seq - 1).to_string(), "with": seq.to_string()
            }]}),
        })
    }

    async fn observed(reader: &mut documents::Pipe, revision: u64) {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let frame = reader.receive().await.unwrap();
                if let Frame::Message(ToClient::Changed(change)) = contract::decode(&frame).unwrap()
                    && change.rev == revision
                {
                    break;
                }
            }
        })
        .await
        .expect("a slow editor blocked the next change");
    }

    #[tokio::test]
    async fn edits_reach_other_people_and_disk_even_when_the_writer_stops_reading() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("shared.txt");
        std::fs::write(&file, "0").unwrap();
        let host = DocumentHost::new(folder.path());
        let mut reader = host.documents.open(&file, viewer("reader")).await.unwrap();
        reader.send(join("reader")).await.unwrap();
        let mut editor = host.open(&file, viewer("writer")).await.unwrap();
        editor.sender.send(join("writer")).await.unwrap();
        let reply = editor.receiver.recv().await.unwrap();
        assert!(matches!(
            contract::decode(&reply),
            Ok(Frame::Message(ToClient::Joined { .. }))
        ));
        let full = crate::canvas::PIPE_QUEUE as u64 + 1;
        for seq in 1..=full {
            editor.sender.send(edit(seq)).await.unwrap();
        }
        observed(&mut reader, full).await;
        // The reader gets changes directly. The writer's replies still have
        // to cross the canvas task before we exercise a full reply queue.
        tokio::time::timeout(Duration::from_secs(5), async {
            while editor.receiver.len() < crate::canvas::PIPE_QUEUE {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the writer's reply queue did not fill");
        editor.sender.send(edit(full + 1)).await.unwrap();
        observed(&mut reader, full + 1).await;
        editor.sender.send(edit(full + 2)).await.unwrap();
        drop(editor);
        observed(&mut reader, full + 2).await;
        host.close().await;
        assert_eq!(
            std::fs::read_to_string(file).unwrap(),
            (full + 2).to_string()
        );
    }
}
