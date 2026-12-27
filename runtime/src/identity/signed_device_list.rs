//! The signed list of the devices of a person. Only a newer one replaces it.

use aws_lc_rs::signature::PqdsaKeyPair;

use super::crypto;
use super::wire_codec::{
    LpReader, LpWriter, MAX_SIGNED_DEVICE_LIST_BODY_LEN, Signed, check_length, decode_expiry,
    encode_expiry, validate_canonical_device_id, validate_canonical_user_id, validate_timestamps,
};
use crate::error::network::{Result, invalid};
const DEVICE_LIST_V1: &[u8] = b"kodosi-device-list-v1";

const DEVICE_LIST_CONTEXT: &str = "device list";
const MAX_ENTRIES: u32 = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DeviceListEntry {
    pub(crate) device_id: String,
    pub(crate) signer_device_id: String,
}

impl DeviceListEntry {
    fn validate_required_fields(&self) -> Result<()> {
        validate_canonical_device_id(DEVICE_LIST_CONTEXT, "device_id", &self.device_id)?;
        validate_canonical_device_id(
            DEVICE_LIST_CONTEXT,
            "entry signer_device_id",
            &self.signer_device_id,
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SignedDeviceList {
    pub(crate) user_id: String,
    pub(crate) generation: u64,
    pub(crate) entries: Vec<DeviceListEntry>,
    pub(crate) signer_device_id: String,
    pub(crate) issued_at_ms: u64,
    pub(crate) expires_at_ms: Option<u64>,
}

impl SignedDeviceList {
    pub(crate) fn has_ended(&self, now_ms: u64) -> bool {
        self.expires_at_ms.is_some_and(|end| end <= now_ms)
    }

    pub(crate) fn successor_issued_at(&self, now_ms: u64) -> Result<u64> {
        let issued = self
            .issued_at_ms
            .checked_add(1)
            .ok_or_else(|| invalid("device list issuance overflow"))?
            .max(now_ms);
        validate_timestamps(DEVICE_LIST_CONTEXT, issued, None)?;
        Ok(issued)
    }

    pub(crate) fn serialize_body(&self) -> Result<Vec<u8>> {
        self.validate_required_fields()?;
        if self.entries.len() > MAX_ENTRIES as usize {
            return Err(invalid(format!(
                "device list: {} entries exceeds MAX_ENTRIES ({MAX_ENTRIES})",
                self.entries.len()
            )));
        }
        let entry_count = u32::try_from(self.entries.len())
            .map_err(|_| invalid("device list: entry count exceeds u32"))?;

        let mut writer = LpWriter::new(DEVICE_LIST_CONTEXT);
        writer.write_lp_str(&self.user_id)?;
        writer.write_u64_be(self.generation);
        writer.write_u32_be(entry_count);
        for entry in &self.entries {
            writer.write_lp_str(&entry.device_id)?;
            writer.write_lp_str(&entry.signer_device_id)?;
        }
        writer.write_lp_str(&self.signer_device_id)?;
        writer.write_u64_be(self.issued_at_ms);
        writer.write_u64_be(encode_expiry(self.expires_at_ms));
        let body = writer.finish();
        check_length(DEVICE_LIST_CONTEXT, &body, MAX_SIGNED_DEVICE_LIST_BODY_LEN)?;
        Ok(body)
    }

    pub(crate) fn parse_body(bytes: &[u8]) -> Result<Self> {
        check_length(DEVICE_LIST_CONTEXT, bytes, MAX_SIGNED_DEVICE_LIST_BODY_LEN)?;
        let mut cursor = LpReader::new(DEVICE_LIST_CONTEXT, bytes);
        let user_id = cursor.read_lp_str()?;
        let generation = cursor.read_u64_be()?;
        let entry_count = cursor.read_u32_be()?;
        if entry_count > MAX_ENTRIES {
            return Err(invalid(format!(
                "device list: entry_count {entry_count} exceeds MAX_ENTRIES ({MAX_ENTRIES})"
            )));
        }
        let mut entries = Vec::with_capacity(entry_count as usize);
        for _ in 0..entry_count {
            entries.push(DeviceListEntry {
                device_id: cursor.read_lp_str()?,
                signer_device_id: cursor.read_lp_str()?,
            });
        }
        let signer_device_id = cursor.read_lp_str()?;
        let issued_at_ms = cursor.read_u64_be()?;
        let expires_raw = cursor.read_u64_be()?;
        cursor.expect_consumed()?;

        let list = Self {
            user_id,
            generation,
            entries,
            signer_device_id,
            issued_at_ms,
            expires_at_ms: decode_expiry(expires_raw),
        };
        list.validate_required_fields()?;

        let signer_in_list = list
            .entries
            .iter()
            .any(|entry| entry.device_id == list.signer_device_id);
        if !signer_in_list {
            return Err(invalid(format!(
                "device list signer {} is not present in the list entries",
                list.signer_device_id
            )));
        }

        Ok(list)
    }

    fn validate_required_fields(&self) -> Result<()> {
        if self.generation == 0 || i64::try_from(self.generation).is_err() {
            return Err(invalid(
                "device list: generation must be between 1 and i64::MAX",
            ));
        }
        validate_timestamps(DEVICE_LIST_CONTEXT, self.issued_at_ms, self.expires_at_ms)?;
        validate_canonical_user_id(DEVICE_LIST_CONTEXT, &self.user_id)?;
        validate_canonical_device_id(
            DEVICE_LIST_CONTEXT,
            "list signer_device_id",
            &self.signer_device_id,
        )?;
        validate_entries(&self.entries)
    }
}

pub(crate) fn build_bootstrap_list(
    user_id: &str,
    own_device_id: &str,
    own_signing_keypair: &PqdsaKeyPair,
    issued_at_ms: u64,
    expires_at_ms: Option<u64>,
) -> Result<Signed> {
    let list = SignedDeviceList {
        user_id: user_id.to_owned(),
        generation: 1,
        entries: vec![DeviceListEntry {
            device_id: own_device_id.to_owned(),
            signer_device_id: own_device_id.to_owned(),
        }],
        signer_device_id: own_device_id.to_owned(),
        issued_at_ms,
        expires_at_ms,
    };
    sign_list(&list, own_signing_keypair)
}

pub(crate) fn build_replacement_list(
    user_id: &str,
    previous_generation: u64,
    previous_entries: &[DeviceListEntry],
    next_entries: Vec<DeviceListEntry>,
    signer_device_id: &str,
    signer_keypair: &PqdsaKeyPair,
    issued_at_ms: u64,
    expires_at_ms: Option<u64>,
) -> Result<Signed> {
    validate_entries(previous_entries)?;
    validate_entries(&next_entries)?;
    validate_canonical_device_id(
        DEVICE_LIST_CONTEXT,
        "list signer_device_id",
        signer_device_id,
    )?;
    if next_entries.is_empty() {
        return Err(invalid("at least one device must remain in the list"));
    }
    if !previous_entries
        .iter()
        .any(|e| e.device_id == signer_device_id)
    {
        return Err(invalid(format!(
            "the previous device list must include signer {signer_device_id}"
        )));
    }
    if !next_entries.iter().any(|e| e.device_id == signer_device_id) {
        return Err(invalid(format!(
            "the new device list must include signer {signer_device_id}"
        )));
    }
    let generation = previous_generation
        .checked_add(1)
        .ok_or_else(|| invalid("device list generation overflow"))?;
    let list = SignedDeviceList {
        user_id: user_id.to_owned(),
        generation,
        entries: next_entries,
        signer_device_id: signer_device_id.to_owned(),
        issued_at_ms,
        expires_at_ms,
    };
    sign_list(&list, signer_keypair)
}

pub(crate) fn verify_signed_device_list(
    body_bytes: &[u8],
    signature: &[u8],
    signer_sig_pubkey: &[u8],
) -> Result<SignedDeviceList> {
    let signed = [DEVICE_LIST_V1, body_bytes].concat();
    if !crypto::verify(signer_sig_pubkey, &signed, signature) {
        return Err(invalid("device list signature verification failed"));
    }

    SignedDeviceList::parse_body(body_bytes)
}

fn sign_list(list: &SignedDeviceList, signer: &PqdsaKeyPair) -> Result<Signed> {
    let body = list.serialize_body()?;
    SignedDeviceList::parse_body(&body)?;
    Signed::by(signer, DEVICE_LIST_V1, body)
}

fn validate_entries(entries: &[DeviceListEntry]) -> Result<()> {
    let mut device_ids = std::collections::BTreeSet::new();
    for entry in entries {
        entry.validate_required_fields()?;
        if !device_ids.insert(entry.device_id.as_str()) {
            return Err(invalid(format!(
                "device list contains duplicate device_id {}",
                entry.device_id
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::keys::DeviceKeys;

    fn list(signed: &Signed) -> SignedDeviceList {
        SignedDeviceList::parse_body(&signed.body_bytes).unwrap()
    }

    #[test]
    fn signed_addition_and_removal_advance_from_a_future_predecessor() {
        let user = uuid::Uuid::now_v7().to_string();
        let keys = DeviceKeys::generate().unwrap();
        let signer = keys.signing_key();
        let first = build_bootstrap_list(&user, &keys.device_id, signer, 121_000, None).unwrap();
        let mut entries = list(&first).entries;
        entries.push(DeviceListEntry {
            device_id: "new-device".into(),
            signer_device_id: keys.device_id.clone(),
        });
        let added = build_replacement_list(
            &user,
            list(&first).generation,
            &list(&first).entries,
            entries,
            &keys.device_id,
            signer,
            list(&first).successor_issued_at(1_000).unwrap(),
            None,
        )
        .unwrap();
        let verified =
            verify_signed_device_list(&added.body_bytes, &added.signature, keys.signing_public())
                .unwrap();
        assert_eq!(verified.issued_at_ms, 121_001);
        assert_eq!(verified.generation, 2);
        let removed = build_replacement_list(
            &user,
            verified.generation,
            &verified.entries,
            list(&first).entries,
            &keys.device_id,
            signer,
            verified.successor_issued_at(1_001).unwrap(),
            None,
        )
        .unwrap();
        let verified = verify_signed_device_list(
            &removed.body_bytes,
            &removed.signature,
            keys.signing_public(),
        )
        .unwrap();
        assert_eq!(verified.issued_at_ms, 121_002);
        assert_eq!(verified.generation, 3);
        assert_eq!(verified.entries, list(&first).entries);
    }
}
