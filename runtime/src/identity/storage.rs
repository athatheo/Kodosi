//! Where the secrets of this device lie: the keychain of the system, or files that only the person
//! can read.

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};

use kodosi_os::{
    fs::{read_private, write_private, write_private_new},
    secrets::{SecretStore, system_store_available},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use zeroize::Zeroizing;

use crate::error::network::{Result, invalid};

/// A small file of this device, as JSON. One that is not there yet gives nothing.
pub(crate) fn kept<T: DeserializeOwned + Default>(file: &Path, limit: usize) -> Result<T> {
    match fs::read(file) {
        Ok(bytes) if bytes.len() <= limit => Ok(serde_json::from_slice(&bytes)?),
        Ok(_) => Err(invalid(format!("{} exceeds its limit.", file.display()))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(T::default()),
        Err(error) => Err(error.into()),
    }
}

const LOCATION_FILE: &str = "location";
const IN_KEYCHAIN: &str = "keychain";
const IN_FILES: &str = "files";

/// Where this device keeps its keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum CredentialStore {
    Keychain,
    ProtectedFile,
    PrivateFile,
}

#[derive(Clone)]
enum Place {
    System(Arc<SecretStore>),
    Files,
}

#[derive(Clone)]
pub(crate) struct Secrets {
    gate: Arc<std::sync::Mutex<()>>,
    slots: Arc<tokio::sync::Semaphore>,
    root: PathBuf,
    service: Arc<str>,
    place: Arc<std::sync::Mutex<Option<Place>>>,
}

impl Secrets {
    pub(crate) fn new(root: PathBuf, service: &str, isolated: bool) -> Self {
        let place = if isolated {
            Some(Place::Files)
        } else if cfg!(any(target_os = "linux", target_os = "android")) {
            None
        } else {
            Some(Place::System(Arc::new(SecretStore::new(service, &root))))
        };
        Self {
            gate: Arc::new(std::sync::Mutex::new(())),
            slots: Arc::new(tokio::sync::Semaphore::new(4)),
            root,
            service: service.into(),
            place: Arc::new(std::sync::Mutex::new(place)),
        }
    }

    pub(crate) fn location(&self) -> Option<(CredentialStore, Option<PathBuf>)> {
        let folder = || Some(self.root.clone());
        Some(match self.place.lock().ok()?.as_ref()? {
            Place::Files => (CredentialStore::PrivateFile, folder()),
            Place::System(_) if cfg!(windows) => (CredentialStore::ProtectedFile, folder()),
            Place::System(_) => (CredentialStore::Keychain, None),
        })
    }

    pub(crate) async fn run<T: Send + 'static>(
        &self,
        cancel: tokio_util::sync::CancellationToken,
        work: impl FnOnce(&Self) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let permit = Arc::clone(&self.slots)
            .try_acquire_owned()
            .map_err(|_| crate::error::network::Error::Busy)?;
        let store = self.clone();
        let (reply, response) = tokio::sync::oneshot::channel();
        let worker_cancel = cancel.clone();
        std::thread::Builder::new()
            .name("kodosi-credentials".into())
            .spawn(move || {
                let _permit = permit;
                let result = (|| {
                    let _held = store
                        .gate
                        .lock()
                        .map_err(|_| invalid("Credential store lock failed"))?;
                    if worker_cancel.is_cancelled() {
                        return Err(crate::error::network::Error::Stale);
                    }
                    work(&store)
                })();
                drop(reply.send(result));
            })
            .map_err(crate::error::network::Error::from)?;
        cancel
            .run_until_cancelled(response)
            .await
            .ok_or(crate::error::network::Error::Stale)?
            .map_err(|_| crate::error::network::Error::Closed)?
    }

    fn label(key: &str) -> Result<String> {
        if key.is_empty()
            || key.len() > 200
            || !key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        {
            return Err(invalid("Invalid credential identity."));
        }
        Ok(format!("kodosi.{key}"))
    }

    fn place(&self) -> Result<Option<Place>> {
        let mut place = self.lock_place()?;
        if place.is_none() {
            *place = if cfg!(target_os = "android") {
                Some(self.keystore()?)
            } else {
                self.remembered()?
            };
        }
        Ok(place.clone())
    }

    fn keystore(&self) -> Result<Place> {
        let system = self.system();
        move_files_into(&self.root, |label, value| system.store(label, value))?;
        Ok(Place::System(system))
    }

    fn lock_place(&self) -> Result<std::sync::MutexGuard<'_, Option<Place>>> {
        self.place
            .lock()
            .map_err(|_| invalid("Credential store lock failed"))
    }

    fn remembered(&self) -> Result<Option<Place>> {
        let location = self.root.join(LOCATION_FILE);
        let unreadable = || {
            invalid(format!(
                "Kodosi cannot read where this computer keeps the sign-in: {}",
                location.display()
            ))
        };
        let metadata = match fs::symlink_metadata(&location) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        if !metadata.is_file() || metadata.len() > 64 {
            return Err(unreadable());
        }
        let bytes = read_private(&location)?.ok_or_else(unreadable)?;
        match std::str::from_utf8(&bytes).map(str::trim) {
            Ok(IN_KEYCHAIN) => Ok(Some(Place::System(self.system()))),
            Ok(IN_FILES) => Ok(Some(Place::Files)),
            _ => Err(unreadable()),
        }
    }

    fn system(&self) -> Arc<SecretStore> {
        Arc::new(SecretStore::new(&self.service, &self.root))
    }

    pub(crate) fn load(&self, key: &str) -> Result<Option<Zeroizing<String>>> {
        self.load_from(&Self::label(key)?, system_store_available)
    }

    fn load_from(
        &self,
        label: &str,
        keychain: impl FnOnce() -> bool,
    ) -> Result<Option<Zeroizing<String>>> {
        match self.place()? {
            None if keychain() => {
                let system = self.system();
                let value = Self::load_system(&system, label)?;
                if value.is_some() {
                    self.remember(Place::System(system))?;
                }
                Ok(value)
            }
            None => Ok(None),
            Some(Place::System(system)) => Self::load_system(&system, label),
            Some(Place::Files) => {
                let Some(bytes) = read_private(&self.root.join(label))? else {
                    return Ok(None);
                };
                String::from_utf8(bytes.to_vec())
                    .map(|value| Some(Zeroizing::new(value)))
                    .map_err(|_| invalid("A stored credential is unreadable."))
            }
        }
    }

    fn load_system(system: &SecretStore, label: &str) -> Result<Option<Zeroizing<String>>> {
        system
            .load(label)
            .map_err(|error| invalid(format!("{error}; the existing identity was not replaced")))
    }

    fn remember(&self, place: Place) -> Result<Place> {
        let name = match place {
            Place::System(_) => IN_KEYCHAIN,
            Place::Files => IN_FILES,
        };
        // Claim the location before writing the first secret. Preserve another writer's choice.
        write_private_new(&self.root.join(LOCATION_FILE), name.as_bytes())?;
        *self.lock_place()? = Some(place.clone());
        Ok(place)
    }

    pub(crate) fn store(&self, key: &str, value: &str) -> Result<()> {
        self.keep(&Self::label(key)?, value, system_store_available)
    }

    fn keep(&self, label: &str, value: &str, keychain: impl FnOnce() -> bool) -> Result<()> {
        let known = self.place()?;
        let first = known.is_none();
        let place = match known {
            Some(place) => place,
            None if keychain() => self.remember(Place::System(self.system()))?,
            None => self.remember(Place::Files)?,
        };
        let kept = match place {
            Place::System(system) => system
                .store(label, value)
                .map_err(|error| invalid(error.to_string())),
            Place::Files => {
                write_private(&self.root.join(label), value.as_bytes()).map_err(Into::into)
            }
        };
        if first && kept.is_err() {
            // A place without a secret must not bind the next sign-in.
            *self.lock_place()? = None;
            drop(remove(&self.root.join(LOCATION_FILE)));
        }
        kept
    }

    pub(crate) fn delete(&self, key: &str) -> Result<()> {
        let label = Self::label(key)?;
        match self.place()? {
            None => Ok(()),
            Some(Place::System(system)) => system
                .delete(&label)
                .map_err(|error| invalid(error.to_string())),
            Some(Place::Files) => remove(&self.root.join(label)),
        }
    }
}

fn remove(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

/// Deletes each file only after `keep` stores its secret, so a failure retries on the next start.
fn move_files_into(root: &Path, mut keep: impl FnMut(&str, &str) -> io::Result<()>) -> Result<()> {
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    for entry in entries {
        let path = entry?.path();
        let Some(label) = path
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| name.starts_with("kodosi."))
        else {
            continue;
        };
        let Some(bytes) = read_private(&path)? else {
            continue;
        };
        let value = std::str::from_utf8(&bytes)
            .map_err(|_| invalid("A stored credential is unreadable."))?;
        keep(label, value).map_err(|error| invalid(error.to_string()))?;
        remove(&path)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    #[test]
    fn isolated_secrets_are_private_and_explicit() {
        use std::os::unix::fs::PermissionsExt as _;
        let root = tempfile::tempdir().unwrap();
        let store = Secrets::new(root.path().join("secrets"), "test", true);
        assert!(store.load("device").unwrap().is_none());
        store.store("device", "secret").unwrap();
        assert_eq!(store.load("device").unwrap().unwrap().as_str(), "secret");
        assert_eq!(
            fs::metadata(root.path().join("secrets/kodosi.device"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        store.delete("device").unwrap();
        assert!(store.load("device").unwrap().is_none());
        assert!(store.store("../escape", "secret").is_err());
    }

    #[test]
    fn a_data_folder_remembers_its_place_after_the_first_secret() {
        let data = tempfile::tempdir().unwrap();
        let root = data.path().join("secrets");
        let store = Secrets::new(root.clone(), "test", true);
        *store.place.lock().unwrap() = None;
        assert!(
            store
                .load_from("kodosi.tokens", || false)
                .unwrap()
                .is_none()
        );
        store.delete("tokens").unwrap();
        assert!(store.location().is_none());
        assert!(!root.join(LOCATION_FILE).exists());

        store.keep("kodosi.tokens", "secret", || false).unwrap();
        assert_eq!(
            fs::read_to_string(root.join(LOCATION_FILE)).unwrap(),
            IN_FILES
        );
        assert_eq!(store.load("tokens").unwrap().unwrap().as_str(), "secret");
        store
            .keep("kodosi.other", "secret", || unreachable!())
            .unwrap();

        assert!(matches!(store.remembered().unwrap(), Some(Place::Files)));
        fs::write(root.join(LOCATION_FILE), IN_KEYCHAIN).unwrap();
        assert!(matches!(
            store.remembered().unwrap(),
            Some(Place::System(_))
        ));
        fs::write(root.join(LOCATION_FILE), "elsewhere").unwrap();
        assert!(store.remembered().is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_credential_or_its_location_that_others_can_read_is_refused() {
        use std::os::unix::fs::{PermissionsExt as _, symlink};
        let root = tempfile::tempdir().unwrap();
        let store = Secrets::new(root.path().to_owned(), "test", true);
        let mode = |path: &Path, mode| {
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        };
        store.store("tokens", "secret").unwrap();
        mode(&root.path().join("kodosi.tokens"), 0o644);
        assert!(store.load("tokens").is_err());

        let location = root.path().join(LOCATION_FILE);
        write_private(&location, IN_FILES.as_bytes()).unwrap();
        mode(&location, 0o644);
        assert!(store.remembered().is_err());
        let target = root.path().join("elsewhere");
        fs::rename(&location, &target).unwrap();
        mode(&target, 0o600);
        symlink(target, location).unwrap();
        assert!(store.remembered().is_err());
    }

    #[test]
    fn private_files_move_into_the_keystore_and_stay_until_it_holds_them() {
        let root = tempfile::tempdir().unwrap();
        write_private(&root.path().join("kodosi.tokens"), b"tokens").unwrap();
        write_private(&root.path().join("kodosi.alice.device"), b"device").unwrap();
        fs::write(root.path().join(".tmp1a2b"), "partial").unwrap();

        assert!(move_files_into(root.path(), |_, _| Err(io::Error::other("locked"))).is_err());
        assert!(root.path().join("kodosi.tokens").exists());
        assert!(root.path().join("kodosi.alice.device").exists());

        let mut kept = std::collections::BTreeMap::new();
        move_files_into(root.path(), |label, value| {
            kept.insert(label.to_owned(), value.to_owned());
            Ok(())
        })
        .unwrap();
        assert_eq!(
            kept,
            std::collections::BTreeMap::from([
                ("kodosi.alice.device".to_owned(), "device".to_owned()),
                ("kodosi.tokens".to_owned(), "tokens".to_owned()),
            ])
        );
        assert!(!root.path().join("kodosi.tokens").exists());
        assert!(!root.path().join("kodosi.alice.device").exists());
        assert!(root.path().join(".tmp1a2b").exists());
        move_files_into(&root.path().join("missing"), |_, _| unreachable!()).unwrap();
    }

    #[test]
    fn a_first_secret_that_cannot_be_kept_chooses_no_place() {
        let data = tempfile::tempdir().unwrap();
        fs::write(data.path().join("secrets"), "not a folder").unwrap();
        let store = Secrets::new(data.path().join("secrets"), "test", true);
        *store.place.lock().unwrap() = None;
        assert!(store.keep("kodosi.tokens", "secret", || false).is_err());
        assert!(store.location().is_none());

        let root = data.path().join("claimed");
        fs::create_dir_all(root.join("kodosi.tokens/taken")).unwrap();
        let store = Secrets::new(root.clone(), "test", true);
        *store.place.lock().unwrap() = None;
        assert!(store.keep("kodosi.tokens", "secret", || false).is_err());
        assert!(store.location().is_none());
        assert!(!root.join(LOCATION_FILE).exists());
    }
}
