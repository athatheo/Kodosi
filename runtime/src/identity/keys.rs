use aws_lc_rs::{
    agreement,
    encoding::{AsBigEndian as _, Curve25519SeedBin},
    kem,
    signature::{KeyPair as _, ML_DSA_65_SIGNING, PqdsaKeyPair},
};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::{Zeroize as _, Zeroizing};

use super::storage::Secrets;
use crate::network::{Result, invalid};

pub(crate) const PROJECT_KEM_PUBLIC_BYTES: usize = 1184;
pub(crate) const PROJECT_PUBLIC_BYTES: usize = PROJECT_KEM_PUBLIC_BYTES + AGREEMENT_BYTES;
const PROJECT_KEM_SECRET_BYTES: usize = 2400;
pub(crate) const AGREEMENT_BYTES: usize = 32;

pub(crate) struct ProjectKeyPair {
    kem_secret: Zeroizing<Vec<u8>>,
    agreement_secret: Zeroizing<Vec<u8>>,
    public: Vec<u8>,
}

impl ProjectKeyPair {
    pub(crate) fn generate() -> Result<Self> {
        let kem = kem::DecapsulationKey::generate(&kem::ML_KEM_768)
            .map_err(|_| invalid("Cannot create the project encryption key."))?;
        let kem_secret = kem
            .key_bytes()
            .map_err(|_| invalid("Cannot save the project encryption key."))?;
        let kem_public = kem
            .encapsulation_key()
            .and_then(|key| key.key_bytes())
            .map_err(|_| invalid("Cannot encode the project encryption key."))?;
        let agreement_secret: Curve25519SeedBin<'_> =
            agreement::PrivateKey::generate(&agreement::X25519)
                .and_then(|key| key.as_be_bytes())
                .map_err(|_| invalid("Cannot create the project encryption key."))?;
        Self::from_parts(
            kem_secret.as_ref(),
            kem_public.as_ref(),
            agreement_secret.as_ref(),
        )
    }

    fn from_parts(kem_secret: &[u8], kem_public: &[u8], agreement_secret: &[u8]) -> Result<Self> {
        let private = kem::DecapsulationKey::new(&kem::ML_KEM_768, kem_secret)
            .map_err(|_| invalid("Invalid stored project key."))?;
        let (ciphertext, expected) = kem::EncapsulationKey::new(&kem::ML_KEM_768, kem_public)
            .and_then(|key| key.encapsulate().map_err(Into::into))
            .map_err(|_| invalid("Invalid stored project public key."))?;
        let actual = private
            .decapsulate(ciphertext)
            .map_err(|_| invalid("Invalid stored project key pair."))?;
        if actual.as_ref() != expected.as_ref() {
            return Err(invalid("Stored project keys do not match."));
        }
        let agreement_public =
            agreement::PrivateKey::from_private_key(&agreement::X25519, agreement_secret)
                .ok()
                .and_then(|key| key.compute_public_key().ok())
                .ok_or_else(|| invalid("Invalid stored project key."))?;
        Ok(Self {
            kem_secret: Zeroizing::new(kem_secret.to_vec()),
            agreement_secret: Zeroizing::new(agreement_secret.to_vec()),
            public: [kem_public, agreement_public.as_ref()].concat(),
        })
    }

    pub(crate) fn from_bytes(bytes: &[u8]) -> Result<Self> {
        if bytes.len() != PROJECT_KEM_SECRET_BYTES + PROJECT_KEM_PUBLIC_BYTES + AGREEMENT_BYTES {
            return Err(invalid("Invalid stored project key."));
        }
        let (kem_secret, rest) = bytes.split_at(PROJECT_KEM_SECRET_BYTES);
        let (kem_public, agreement_secret) = rest.split_at(PROJECT_KEM_PUBLIC_BYTES);
        Self::from_parts(kem_secret, kem_public, agreement_secret)
    }

    pub(crate) fn to_bytes(&self) -> Zeroizing<Vec<u8>> {
        Zeroizing::new(
            [
                self.kem_secret.as_slice(),
                &self.public[..PROJECT_KEM_PUBLIC_BYTES],
                self.agreement_secret.as_slice(),
            ]
            .concat(),
        )
    }

    pub(crate) fn public(&self) -> &[u8] {
        &self.public
    }

    pub(crate) fn kem(&self) -> Result<kem::DecapsulationKey> {
        kem::DecapsulationKey::new(&kem::ML_KEM_768, &self.kem_secret)
            .map_err(|_| invalid("Stored project encryption key is invalid."))
    }

    pub(crate) fn agreement(&self) -> Result<agreement::PrivateKey> {
        agreement::PrivateKey::from_private_key(&agreement::X25519, &self.agreement_secret)
            .map_err(|_| invalid("Stored project encryption key is invalid."))
    }
}

pub(crate) struct DeviceKeys {
    pub device_id: String,
    signing: PqdsaKeyPair,
    signing_pkcs8: Zeroizing<Vec<u8>>,
    project: ProjectKeyPair,
    recovery: Option<(String, ProjectKeyPair)>,
}

/// Changing these serialized names makes existing stored device keys unreadable.
#[derive(Serialize, Deserialize)]
struct StoredKeys {
    version: u8,
    device_id: String,
    signing_pkcs8: String,
    #[serde(rename = "room_kem_secret")]
    project_kem_secret: String,
    #[serde(rename = "room_kem_public")]
    project_kem_public: String,
    #[serde(rename = "room_agreement_secret")]
    project_agreement_secret: String,
    recovery_device_id: Option<String>,
    #[serde(rename = "recovery_room")]
    recovery_project: Option<String>,
}

impl Drop for StoredKeys {
    fn drop(&mut self) {
        self.signing_pkcs8.zeroize();
        self.project_kem_secret.zeroize();
        self.project_agreement_secret.zeroize();
        self.recovery_project.zeroize();
    }
}

impl DeviceKeys {
    fn account(user_id: &str) -> Result<Uuid> {
        Uuid::parse_str(user_id).map_err(|_| invalid("Invalid account identity."))
    }

    pub(crate) fn load_or_create(store: &Secrets, user_id: &str) -> Result<Self> {
        let label = format!("{}.device", Self::account(user_id)?);
        if let Some(payload) = store.load(&label)? {
            return Self::decode(&payload);
        }
        let key = Self::generate()?;
        store.store(&label, &key.encode()?)?;
        Ok(key)
    }

    pub(crate) fn forget(store: &Secrets, user_id: &str) -> Result<()> {
        store.delete(&format!("{}.device", Self::account(user_id)?))
    }

    pub(crate) fn replace_revoked(
        store: &Secrets,
        user_id: &str,
        expected_device: &str,
    ) -> Result<Self> {
        let label = format!("{}.device", Self::account(user_id)?);
        let payload = store
            .load(&label)?
            .ok_or_else(|| invalid("The removed local device identity is missing."))?;
        let previous = Self::decode(&payload)?;
        if previous.device_id != expected_device {
            return Err(invalid(
                "The local device identity changed during reapproval.",
            ));
        }
        let next = Self::generate()?;
        store.store(&label, &next.encode()?)?;
        Ok(next)
    }

    pub(crate) fn set_recovery(
        store: &Secrets,
        user_id: &str,
        expected_device: &str,
        recovery: Option<(String, ProjectKeyPair)>,
    ) -> Result<Self> {
        let label = format!("{}.device", Self::account(user_id)?);
        let payload = store
            .load(&label)?
            .ok_or_else(|| invalid("The local device identity is missing."))?;
        let mut keys = Self::decode(&payload)?;
        if keys.device_id != expected_device {
            return Err(invalid(
                "The local device identity changed during recovery.",
            ));
        }
        keys.recovery = recovery;
        store.store(&label, &keys.encode()?)?;
        Ok(keys)
    }

    pub(crate) fn generate() -> Result<Self> {
        let pair = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING)
            .map_err(|_| invalid("Cannot create device signing key."))?;
        let pkcs8 = pair
            .to_pkcs8v1()
            .map_err(|_| invalid("Cannot encode device signing key."))?;
        Ok(Self {
            device_id: Uuid::now_v7().to_string(),
            signing: pair,
            signing_pkcs8: Zeroizing::new(pkcs8.as_ref().to_vec()),
            project: ProjectKeyPair::generate()?,
            recovery: None,
        })
    }

    pub(crate) fn project_public(&self) -> &[u8] {
        self.project.public()
    }

    pub(crate) fn project(&self) -> &ProjectKeyPair {
        &self.project
    }

    pub(crate) fn recovery(&self) -> Option<(&str, &ProjectKeyPair)> {
        self.recovery
            .as_ref()
            .map(|(device, project)| (device.as_str(), project))
    }

    pub(crate) fn signing_public(&self) -> &[u8] {
        self.signing.public_key().as_ref()
    }
    pub(crate) fn signing_pkcs8(&self) -> &[u8] {
        &self.signing_pkcs8
    }
    pub(crate) fn signing_key(&self) -> &PqdsaKeyPair {
        &self.signing
    }

    fn encode(&self) -> Result<Zeroizing<String>> {
        let (kem_public, _) = self.project.public.split_at(PROJECT_KEM_PUBLIC_BYTES);
        Ok(Zeroizing::new(serde_json::to_string(&StoredKeys {
            version: 1,
            device_id: self.device_id.clone(),
            signing_pkcs8: BASE64.encode(self.signing_pkcs8.as_slice()),
            project_kem_secret: BASE64.encode(self.project.kem_secret.as_slice()),
            project_kem_public: BASE64.encode(kem_public),
            project_agreement_secret: BASE64.encode(self.project.agreement_secret.as_slice()),
            recovery_device_id: self.recovery.as_ref().map(|(device, _)| device.clone()),
            recovery_project: self
                .recovery
                .as_ref()
                .map(|(_, project)| BASE64.encode(project.to_bytes().as_slice())),
        })?))
    }

    fn decode(payload: &str) -> Result<Self> {
        let stored = serde_json::from_str::<StoredKeys>(payload)
            .ok()
            .filter(|stored| stored.version == 1 && Uuid::parse_str(&stored.device_id).is_ok())
            .ok_or_else(|| invalid("Stored device identity is invalid; refusing to replace it."))?;
        let signing_pkcs8 = Zeroizing::new(
            BASE64
                .decode(&stored.signing_pkcs8)
                .map_err(|_| invalid("Invalid stored signing key."))?,
        );
        let signing = PqdsaKeyPair::from_pkcs8(&ML_DSA_65_SIGNING, &signing_pkcs8)
            .map_err(|_| invalid("Invalid stored signing key."))?;
        let bytes = |value: &str, reason: &'static str| {
            BASE64
                .decode(value)
                .map(Zeroizing::new)
                .map_err(|_| invalid(reason))
        };
        let project = ProjectKeyPair::from_parts(
            &bytes(&stored.project_kem_secret, "Invalid stored project key.")?,
            &bytes(
                &stored.project_kem_public,
                "Invalid stored project public key.",
            )?,
            &bytes(
                &stored.project_agreement_secret,
                "Invalid stored project key.",
            )?,
        )?;
        let recovery = match (&stored.recovery_device_id, &stored.recovery_project) {
            (Some(device), Some(project)) => Some((
                device.clone(),
                ProjectKeyPair::from_bytes(&bytes(project, "Invalid stored recovery key.")?)?,
            )),
            (None, None) => None,
            _ => return Err(invalid("Stored recovery key is incomplete.")),
        };
        Ok(Self {
            device_id: stored.device_id.clone(),
            signing,
            signing_pkcs8,
            project,
            recovery,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_replacement_keeps_nothing_of_the_removed_identity() {
        let root = tempfile::tempdir().unwrap();
        let store = Secrets::new(root.path().to_owned(), "test", true);
        let user = Uuid::now_v7().to_string();
        let old = DeviceKeys::load_or_create(&store, &user).unwrap();
        assert!(DeviceKeys::replace_revoked(&store, &user, "unrelated-device").is_err());
        let replacement = DeviceKeys::replace_revoked(&store, &user, &old.device_id).unwrap();
        assert_ne!(replacement.device_id, old.device_id);
        assert_ne!(replacement.signing_public(), old.signing_public());
        assert_eq!(
            DeviceKeys::load_or_create(&store, &user).unwrap().device_id,
            replacement.device_id
        );
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_device_saves_its_keys_under_the_names_that_devices_hold() {
        let stored: serde_json::Value =
            serde_json::from_str(&DeviceKeys::generate().unwrap().encode().unwrap()).unwrap();
        let mut names: Vec<&str> = stored
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        names.sort_unstable();
        assert_eq!(
            names,
            [
                "device_id",
                "recovery_device_id",
                "recovery_room",
                "room_agreement_secret",
                "room_kem_public",
                "room_kem_secret",
                "signing_pkcs8",
                "version",
            ]
        );
    }

    #[test]
    fn a_stored_identity_with_a_missing_key_is_refused() {
        let keys = DeviceKeys::generate().unwrap();
        let stored: serde_json::Value = serde_json::from_str(&keys.encode().unwrap()).unwrap();
        let fields = [
            "signing_pkcs8",
            "room_kem_secret",
            "room_kem_public",
            "room_agreement_secret",
        ];
        for missing in 0..1 << fields.len() {
            let mut changed = stored.clone();
            for (index, field) in fields.iter().enumerate() {
                if missing & (1 << index) != 0 {
                    changed.as_object_mut().unwrap().remove(*field);
                }
            }
            let loaded = DeviceKeys::decode(&changed.to_string());
            if missing == 0 {
                let loaded = loaded.unwrap();
                assert_eq!(loaded.signing_public(), keys.signing_public());
                assert_eq!(loaded.project_public(), keys.project_public());
            } else {
                assert!(loaded.is_err(), "missing fields {missing:b}");
            }
        }
        let mut half = stored;
        half["recovery_device_id"] = serde_json::json!(Uuid::now_v7().to_string());
        assert!(DeviceKeys::decode(&half.to_string()).is_err());
    }

    #[test]
    fn the_device_keeps_the_project_key_of_a_recovery_key_until_it_deletes_it() {
        let folder = tempfile::tempdir().unwrap();
        let store = Secrets::new(folder.path().to_owned(), "test", true);
        let user = Uuid::now_v7().to_string();
        let keys = DeviceKeys::load_or_create(&store, &user).unwrap();
        let kept = ProjectKeyPair::generate().unwrap();
        let public = kept.public().to_vec();
        assert!(
            DeviceKeys::set_recovery(&store, &user, "other", Some(("recovery".into(), kept)))
                .is_err()
        );
        let kept =
            ProjectKeyPair::from_bytes(&ProjectKeyPair::generate().unwrap().to_bytes()).unwrap();
        let public_kept = kept.public().to_vec();
        assert_ne!(public, public_kept);
        DeviceKeys::set_recovery(
            &store,
            &user,
            &keys.device_id,
            Some(("recovery".into(), kept)),
        )
        .unwrap();
        let loaded = DeviceKeys::load_or_create(&store, &user).unwrap();
        let (device, project) = loaded.recovery().unwrap();
        assert_eq!(
            (device, project.public()),
            ("recovery", public_kept.as_slice())
        );
        assert_eq!(loaded.project_public(), keys.project_public());
        DeviceKeys::set_recovery(&store, &user, &keys.device_id, None).unwrap();
        let loaded = DeviceKeys::load_or_create(&store, &user).unwrap();
        assert!(loaded.recovery().is_none());
        assert_eq!(loaded.signing_public(), keys.signing_public());
    }
}
