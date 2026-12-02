use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
};

use tokio::{
    fs::{self, OpenOptions},
    io::AsyncWriteExt as _,
};
use uuid::Uuid;

use crate::terminal::{SentFile, numbered, numbers};

/// Writes `file` into `folder` under its own name, or under the first numbered name that is free.
/// The bytes go to a hidden `.part` file first, so that agents never see a file half written.
pub(super) async fn place(folder: &Path, file: &SentFile) -> std::io::Result<PathBuf> {
    let part = folder.join(format!(".{}.part", Uuid::now_v7()));
    let written = write(&part, file).await;
    let placed = match written {
        Ok(()) => claim(&part, folder, &file.name).await,
        Err(error) => Err(error),
    };
    if placed.is_err() {
        drop(fs::remove_file(&part).await);
    }
    placed
}

async fn write(part: &Path, file: &SentFile) -> std::io::Result<()> {
    let mut out = fs::File::create(part).await?;
    out.write_all(&file.bytes).await?;
    out.flush().await
}

/// Claims an unused filename with `create_new` before renaming so files that arrive at once with
/// the same name do not overwrite each other.
async fn claim(part: &Path, folder: &Path, name: &str) -> std::io::Result<PathBuf> {
    for number in numbers() {
        let path = folder.join(numbered(name, number));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .await
        {
            Ok(claimed) => {
                drop(claimed);
                fs::rename(part, &path).await?;
                return Ok(path);
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(ErrorKind::AlreadyExists.into())
}
