use std::collections::{BTreeMap, BTreeSet};

use aws_lc_rs::{
    aead, agreement, hkdf, kem, rand,
    signature::{ML_DSA_65, VerificationAlgorithm as _},
};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::{
    hex::sha256_hex,
    identity::{
        keys::{
            AGREEMENT_BYTES, DeviceKeys, PROJECT_KEM_PUBLIC_BYTES, PROJECT_PUBLIC_BYTES,
            ProjectKeyPair,
        },
        pins::{IdentityBundle, Pins, Root, VerifiedIdentity, decode},
    },
    network::{Result, crypto, invalid},
};

pub(crate) type Secret = Zeroizing<[u8; 32]>;
pub(crate) const STATE_DOMAIN: &[u8] = b"kodosi-room-state-v1";
pub(crate) const CONTENT_DOMAIN: &[u8] = b"kodosi-room-content-v1";
pub(crate) const RECIPIENT_DOMAIN: &[u8] = b"kodosi-room-recipient-v1";
const CONTENT_AEAD_DOMAIN: &[u8] = b"kodosi-room-content-aead-v1";
const HISTORY_DOMAIN: &[u8] = b"kodosi-room-history-v1";
const KEM_CIPHERTEXT_BYTES: usize = 1088;
const WRAP_DOMAIN: &[u8] = b"kodosi-room-key-wrap-v2";
const WRAP_SALT: &[u8] = b"kodosi-room-kem-v2";

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Sealed {
    pub nonce: String,
    pub ciphertext: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Recipient {
    pub user_id: String,
    pub device_id: String,
    pub kem_ciphertext: String,
    pub sealed: Sealed,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct State {
    /// Member signatures and state hashes cover this serialized name.
    #[serde(rename = "roomId")]
    pub project_id: Uuid,
    pub owner_user_id: String,
    pub author_id: String,
    pub device_id: String,
    pub version: u64,
    pub epoch: u64,
    pub created_at_ms: u64,
    pub previous_hash: String,
    pub members: BTreeMap<String, IdentityBundle>,
    pub recipients: Vec<Recipient>,
    pub previous_key: Option<Sealed>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_recovery: bool,
}

impl State {
    // The only legitimate break in the key chain is recovery by a sole owner
    // after all devices that could unwrap the old key have been revoked.
    pub(crate) fn can_start_fresh(&self, identities: &BTreeMap<String, VerifiedIdentity>) -> bool {
        self.members.len() == 1
            && identities.len() == 1
            && identities.get(&self.owner_user_id).is_some_and(|owner| {
                self.recipients
                    .iter()
                    .all(|recipient| !owner.devices.contains_key(&recipient.device_id))
            })
    }
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SignedState {
    pub version: u64,
    pub body: String,
    pub signature: String,
}

#[derive(Clone)]
pub(crate) struct VerifiedState {
    pub state: State,
    pub hash: String,
    pub identities: BTreeMap<String, VerifiedIdentity>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Content {
    /// Content signatures cover this serialized name.
    #[serde(rename = "roomId")]
    pub project_id: Uuid,
    pub id: Uuid,
    pub kind: String,
    pub version: u64,
    pub key_version: u64,
    pub epoch: u64,
    pub author_id: String,
    pub device_id: String,
    pub nonce: String,
    pub ciphertext: String,
}

impl Content {
    fn context(&self) -> Result<Vec<u8>> {
        crypto::signed_fields(
            CONTENT_AEAD_DOMAIN,
            &[
                self.project_id.to_string().as_bytes(),
                self.id.to_string().as_bytes(),
                self.kind.as_bytes(),
                &self.version.to_be_bytes(),
                &self.key_version.to_be_bytes(),
                &self.epoch.to_be_bytes(),
                self.author_id.as_bytes(),
                self.device_id.as_bytes(),
            ],
        )
    }
    pub(crate) fn encrypt(&mut self, key: &Secret, plain: &[u8]) -> Result<()> {
        let encrypted = seal(key.as_ref(), &self.context()?, plain)?;
        self.nonce = encrypted.nonce;
        self.ciphertext = encrypted.ciphertext;
        Ok(())
    }
    pub(crate) fn decrypt(&self, key: &Secret, limit: usize) -> Result<Zeroizing<Vec<u8>>> {
        open(
            key.as_ref(),
            &self.context()?,
            &self.nonce,
            &self.ciphertext,
            limit,
        )
    }
}

pub(crate) fn secret() -> Result<Secret> {
    let mut key = Zeroizing::new([0; 32]);
    rand::fill(key.as_mut()).map_err(|_| invalid("Cannot create project keys."))?;
    Ok(key)
}

pub(crate) fn sign<T: Serialize>(
    domain: &[u8],
    keys: &DeviceKeys,
    value: &T,
) -> Result<(String, String)> {
    let mut signed = domain.to_vec();
    serde_json::to_writer(&mut signed, value)?;
    Ok((
        BASE64.encode(&signed[domain.len()..]),
        BASE64.encode(crypto::sign(keys.signing_key(), &signed)?),
    ))
}

pub(crate) fn verify_signature(
    domain: &[u8],
    body: &[u8],
    signature: &str,
    public: &[u8],
) -> Result<()> {
    let mut signed = domain.to_vec();
    signed.extend_from_slice(body);
    let signature = decode(signature, 3309)?;
    ML_DSA_65
        .verify_sig(public, &signed, &signature)
        .map_err(|_| invalid("The project signature is invalid."))
}

pub(crate) fn verify_state(
    signed: &SignedState,
    project: Uuid,
    owner: &str,
    owner_root: &Root,
    previous: Option<&VerifiedState>,
) -> Result<VerifiedState> {
    let bytes = decode(&signed.body, 3 * 1024 * 1024)?;
    let state: State = serde_json::from_slice(&bytes)?;
    if state.project_id != project
        || state.owner_user_id != owner
        || state.version != signed.version
        || state.version != previous.map_or(1, |p| p.state.version + 1)
        || state.members.is_empty()
        || state.members.len() > crate::protocol::PROJECT_PEOPLE_MOST
        || !state.members.contains_key(owner)
        || state.created_at_ms > crate::identity::now_ms().saturating_add(300_000)
        || state.recipients.is_empty()
        || state.recipients.len() > crate::protocol::PROJECT_RECIPIENTS_MOST
    {
        return Err(invalid("The project key history is invalid."));
    }
    let identities = member_identities(&state, owner, owner_root, previous)?;
    if let Some(previous) = previous {
        if state.previous_hash != previous.hash
            || state.epoch < previous.state.epoch
            || state.epoch > previous.state.epoch + 1
            || !previous.state.members.contains_key(&state.author_id)
        {
            return Err(invalid("The project update does not follow its history."));
        }
        let prior = previous.state.members.keys().collect::<BTreeSet<_>>();
        let current = state.members.keys().collect::<BTreeSet<_>>();
        let removed = prior.difference(&current).copied().collect::<Vec<_>>();
        if state.author_id != owner
            && (current.difference(&prior).next().is_some()
                || removed.iter().any(|user| *user != &state.author_id))
        {
            return Err(invalid(
                "The project membership update has no valid author.",
            ));
        }
        if !removed.is_empty() && state.epoch != previous.state.epoch + 1 {
            return Err(invalid("Project keys did not change with membership."));
        }
        if state.epoch > previous.state.epoch
            && state.previous_key.is_none()
            && !previous.state.can_start_fresh(&identities)
        {
            return Err(invalid("Project history keys are incomplete."));
        }
        if state.epoch == previous.state.epoch && state.previous_key != previous.state.previous_key
        {
            return Err(invalid("Project history keys changed within an epoch."));
        }
        if previous.state.no_recovery && !state.no_recovery {
            return Err(invalid("Speech settings require a private device key."));
        }
    } else if state.author_id != owner
        || state.epoch != 1
        || !state.previous_hash.is_empty()
        || state.previous_key.is_some()
    {
        return Err(invalid("The project has no valid starting keys."));
    }
    if state.no_recovery
        && (state.members.len() != 1
            || crate::identity::recovery::is_recovery_device(&state.device_id)
            || state
                .recipients
                .iter()
                .any(|r| crate::identity::recovery::is_recovery_device(&r.device_id)))
    {
        return Err(invalid("Speech settings require a private device key."));
    }
    let signer_bundle = state
        .members
        .get(&state.author_id)
        .or_else(|| previous.and_then(|p| p.state.members.get(&state.author_id)))
        .ok_or_else(|| invalid("The project update has no member identity."))?;
    let signer_root = previous
        .and_then(|p| p.state.members.get(&state.author_id))
        .map_or_else(|| signer_bundle.root(), IdentityBundle::root)?;
    let identity = Pins::historical(signer_bundle, &signer_root, state.created_at_ms, None)?;
    let public = &identity
        .devices
        .get(&state.device_id)
        .ok_or_else(|| invalid("The project update has no approved signing device."))?
        .sig_public_key;
    verify_signature(STATE_DOMAIN, &bytes, &signed.signature, public)?;
    for recipient in &state.recipients {
        if !identities
            .get(&recipient.user_id)
            .is_some_and(|identity| identity.devices.contains_key(&recipient.device_id))
        {
            return Err(invalid(
                "Project keys include a device outside the project.",
            ));
        }
    }
    Ok(VerifiedState {
        hash: sha256_hex(&bytes),
        state,
        identities,
    })
}

fn member_identities(
    state: &State,
    owner: &str,
    owner_root: &Root,
    previous: Option<&VerifiedState>,
) -> Result<BTreeMap<String, VerifiedIdentity>> {
    let mut identities = BTreeMap::new();
    for (user, bundle) in &state.members {
        if user != &bundle.user_id {
            return Err(invalid("A project identity belongs to another user."));
        }
        let prior = previous.and_then(|p| p.state.members.get(user).map(|known| (known, p)));
        if let Some((known, p)) = prior
            && known == bundle
            && let Some(identity) = p.identities.get(user)
        {
            identities.insert(user.clone(), identity.clone());
            continue;
        }
        let anchor = if user == owner {
            *owner_root
        } else {
            bundle.root()?
        };
        let replaced =
            prior.is_some_and(|(known, _)| known.root().is_ok_and(|prior| prior != anchor));
        if replaced
            && (state.author_id != owner
                || previous.is_none_or(|p| state.epoch != p.state.epoch + 1))
        {
            return Err(crate::network::Error::Text(text!(
                "A project member's identity changed."
            )));
        }
        let older = prior
            .filter(|_| !replaced)
            .map(|(known, p)| (known, p.state.created_at_ms));
        identities.insert(
            user.clone(),
            Pins::historical(bundle, &anchor, state.created_at_ms, older)?,
        );
    }
    Ok(identities)
}

fn wrap_context(state: &State, user: &str, device: &str) -> Result<Vec<u8>> {
    crypto::signed_fields(
        WRAP_DOMAIN,
        &[
            state.project_id.to_string().as_bytes(),
            &state.version.to_be_bytes(),
            &state.epoch.to_be_bytes(),
            user.as_bytes(),
            device.as_bytes(),
        ],
    )
}

fn wrapping_key(shared: &[&[u8]], info: &[&[u8]]) -> Result<Secret> {
    let secret = Zeroizing::new(shared.concat());
    let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, WRAP_SALT).extract(&secret);
    let expanded = prk
        .expand(info, &aead::AES_256_GCM)
        .map_err(|_| invalid("Cannot derive the project wrapping key."))?;
    let mut key = Zeroizing::new([0; 32]);
    expanded
        .fill(key.as_mut())
        .map_err(|_| invalid("Cannot derive the project wrapping key."))?;
    Ok(key)
}

pub(crate) fn wrap(
    state: &State,
    user: &str,
    device: &str,
    public: &[u8],
    key: &Secret,
) -> Result<Recipient> {
    if public.len() != PROJECT_PUBLIC_BYTES {
        return Err(invalid("Invalid project recipient key."));
    }
    let (kem_public, agreement_public) = public.split_at(PROJECT_KEM_PUBLIC_BYTES);
    let (ciphertext, shared) = kem::EncapsulationKey::new(&kem::ML_KEM_768, kem_public)
        .map_err(|_| invalid("Invalid project recipient key."))?
        .encapsulate()
        .map_err(|_| invalid("Cannot encrypt project keys."))?;
    let ephemeral = agreement::PrivateKey::generate(&agreement::X25519)
        .map_err(|_| invalid("Cannot encrypt project keys."))?;
    let ephemeral_public = ephemeral
        .compute_public_key()
        .map_err(|_| invalid("Cannot encrypt project keys."))?;
    let context = wrap_context(state, user, device)?;
    let derived = agreement::agree(
        &ephemeral,
        agreement::UnparsedPublicKey::new(&agreement::X25519, agreement_public),
        invalid("Invalid project recipient key."),
        |agreed| {
            wrapping_key(
                &[shared.as_ref(), agreed],
                &[
                    &context,
                    ciphertext.as_ref(),
                    ephemeral_public.as_ref(),
                    agreement_public,
                ],
            )
        },
    )?;
    Ok(Recipient {
        user_id: user.to_owned(),
        device_id: device.to_owned(),
        kem_ciphertext: BASE64.encode([ciphertext.as_ref(), ephemeral_public.as_ref()].concat()),
        sealed: seal(derived.as_ref(), &context, key.as_ref())?,
    })
}

pub(crate) fn unwrap(state: &State, user: &str, keys: &DeviceKeys) -> Result<Secret> {
    unwrap_for(state, user, &keys.device_id, keys.project()).or_else(|error| {
        match keys.recovery() {
            Some((device, project)) => unwrap_for(state, user, device, project).map_err(|_| error),
            None => Err(error),
        }
    })
}

fn unwrap_for(state: &State, user: &str, device: &str, project: &ProjectKeyPair) -> Result<Secret> {
    let recipient = state
        .recipients
        .iter()
        .find(|recipient| recipient.user_id == user && recipient.device_id == device)
        .ok_or_else(|| {
            crate::network::Error::Text(text!("Project keys are still arriving on this device."))
        })?;
    let ciphertext = decode(
        &recipient.kem_ciphertext,
        KEM_CIPHERTEXT_BYTES + AGREEMENT_BYTES,
    )?;
    let (kem_ciphertext, ephemeral_public) = ciphertext
        .split_at_checked(KEM_CIPHERTEXT_BYTES)
        .ok_or_else(|| invalid("Cannot open project keys."))?;
    let shared = project
        .kem()?
        .decapsulate(kem::Ciphertext::from(kem_ciphertext))
        .map_err(|_| invalid("Cannot open project keys."))?;
    let context = wrap_context(state, user, device)?;
    let (_, agreement_public) = project.public().split_at(PROJECT_KEM_PUBLIC_BYTES);
    let derived = agreement::agree(
        &project.agreement()?,
        agreement::UnparsedPublicKey::new(&agreement::X25519, ephemeral_public),
        invalid("Cannot open project keys."),
        |agreed| {
            wrapping_key(
                &[shared.as_ref(), agreed],
                &[&context, kem_ciphertext, ephemeral_public, agreement_public],
            )
        },
    )?;
    open_key(derived.as_ref(), &context, &recipient.sealed)
}

fn history_context(project: Uuid, epoch: u64) -> Result<Vec<u8>> {
    crypto::signed_fields(
        HISTORY_DOMAIN,
        &[project.to_string().as_bytes(), &epoch.to_be_bytes()],
    )
}

pub(crate) fn seal_previous(
    project: Uuid,
    epoch: u64,
    current: &Secret,
    previous: &Secret,
) -> Result<Sealed> {
    seal(
        current.as_ref(),
        &history_context(project, epoch)?,
        previous.as_ref(),
    )
}

pub(crate) fn open_previous(state: &State, current: &Secret) -> Result<Secret> {
    open_key(
        current.as_ref(),
        &history_context(state.project_id, state.epoch)?,
        state
            .previous_key
            .as_ref()
            .ok_or_else(|| invalid("Project history keys are incomplete."))?,
    )
}

fn open_key(key: &[u8], context: &[u8], sealed: &Sealed) -> Result<Secret> {
    let bytes = open(
        key,
        context,
        &sealed.nonce,
        &sealed.ciphertext,
        32 + aead::AES_256_GCM.tag_len(),
    )?;
    Ok(Zeroizing::new(
        bytes
            .as_slice()
            .try_into()
            .map_err(|_| invalid("Invalid project key size."))?,
    ))
}

fn seal(key: &[u8], context: &[u8], bytes: &[u8]) -> Result<Sealed> {
    let (nonce, ciphertext) = crypto::seal(key, context, bytes)
        .ok_or_else(|| invalid("Cannot encrypt project content."))?;
    Ok(Sealed {
        nonce: BASE64.encode(nonce),
        ciphertext: BASE64.encode(ciphertext),
    })
}

fn open(
    key: &[u8],
    context: &[u8],
    nonce: &str,
    ciphertext: &str,
    limit: usize,
) -> Result<Zeroizing<Vec<u8>>> {
    crypto::open(
        key,
        context,
        &decode(nonce, crypto::NONCE_BYTES)?,
        decode(ciphertext, limit)?,
    )
    .ok_or_else(|| invalid("Project content could not be authenticated."))
}
