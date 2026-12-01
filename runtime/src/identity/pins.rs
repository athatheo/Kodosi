use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

use aws_lc_rs::digest::{Context, SHA256};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    device_cert::{DeviceCertificate, verify_certificate},
    signed_device_list::{SignedDeviceList, verify_signed_device_list},
    wire_codec::MAX_DEVICE_CERTIFICATE_BODY_LEN,
};
use crate::network::{Error, Result, invalid, untrusted};
use kodosi_os::fs::write_private;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct CertificateEnvelope {
    pub certificate: String,
    pub certificate_signature: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct DeviceListEnvelope {
    pub body: String,
    pub signature: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct IdentityBundle {
    pub user_id: String,
    pub identity_incarnation_id: Uuid,
    pub device_list: DeviceListEnvelope,
    pub devices: Vec<CertificateEnvelope>,
    pub certificate_chain: Vec<CertificateEnvelope>,
}

pub(crate) type Root = [u8; 32];

pub(crate) fn root_of(certificate_body: &[u8]) -> Root {
    let mut hash = Context::new(&SHA256);
    hash.update(b"kodosi-identity-root-v1");
    hash.update(certificate_body);
    let mut root = Root::default();
    root.copy_from_slice(hash.finish().as_ref());
    root
}

/// Names the account of a sign-in server whose identity has `root`, for Kodosi Screen. A host of
/// a stranger can name any server and account id, but not this identity, whose root binds the
/// devices that may watch.
#[cfg(feature = "host")]
pub(crate) fn owner_key(issuer: &str, user_id: &str, root: &Root) -> String {
    let mut hash = Context::new(&SHA256);
    hash.update(b"kodosi-screen-owner");
    for part in [issuer.as_bytes(), user_id.as_bytes()] {
        hash.update(&u64::try_from(part.len()).unwrap_or(u64::MAX).to_be_bytes());
        hash.update(part);
    }
    hash.update(root);
    crate::hex::hex(hash.finish().as_ref())
}

impl IdentityBundle {
    pub(crate) fn root(&self) -> Result<Root> {
        let mut root = None;
        for envelope in self.devices.iter().chain(&self.certificate_chain) {
            let body = decode(&envelope.certificate, MAX_DEVICE_CERTIFICATE_BODY_LEN)?;
            if DeviceCertificate::parse_body(&body)?.is_self_signed()
                && root.replace(root_of(&body)).is_some()
            {
                return Err(invalid("Identity bundle has more than one first device."));
            }
        }
        root.ok_or_else(|| invalid("Identity bundle has no first device."))
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Anchor<'a> {
    Pinned,
    Root(&'a Root),
}

#[derive(Debug, Clone)]
pub(crate) struct VerifiedIdentity {
    pub generation: u64,
    pub devices: BTreeMap<String, DeviceCertificate>,
    pub list: SignedDeviceList,
    pub root: Root,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct Pin {
    identity_incarnation_id: Uuid,
    generation: u64,
    list_body: String,
    list_signature: String,
    certificates: BTreeMap<String, CertificateEnvelope>,
    revoked: BTreeSet<String>,
    root: Root,
}

#[derive(Serialize, Deserialize)]
struct StoredPins {
    version: u8,
    pins: BTreeMap<String, Pin>,
}

pub(crate) struct Pins {
    path: PathBuf,
    pins: BTreeMap<String, Pin>,
}

impl Pins {
    pub(crate) fn load(path: PathBuf) -> Result<Self> {
        let pins = match std::fs::read(&path) {
            Ok(bytes) => {
                if bytes.len() > 16 * 1024 * 1024 {
                    return Err(invalid("Saved device trust exceeds its limit."));
                }
                let stored: StoredPins = serde_json::from_slice(&bytes)?;
                if stored.version != 1 {
                    return Err(invalid("Saved device trust uses an unsupported format."));
                }
                stored.pins
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
            Err(e) => return Err(e.into()),
        };
        Ok(Self { path, pins })
    }

    pub(crate) fn revoked(&self, user_id: &str) -> BTreeSet<String> {
        self.pins
            .get(user_id)
            .map_or_default(|pin| pin.revoked.clone())
    }

    pub(crate) fn is_revoked(&self, user_id: &str, device_id: &str) -> bool {
        self.pins
            .get(user_id)
            .is_some_and(|pin| pin.revoked.contains(device_id))
    }

    pub(crate) fn contains(&self, user_id: &str) -> bool {
        self.pins.contains_key(user_id)
    }

    pub(crate) fn root(&self, user_id: &str) -> Option<Root> {
        self.pins.get(user_id).map(|pin| pin.root)
    }

    pub(crate) fn devices(&self, user_id: &str) -> impl Iterator<Item = &String> {
        self.pins
            .get(user_id)
            .into_iter()
            .flat_map(|pin| pin.certificates.keys())
    }

    pub(crate) fn incarnation(&self, user_id: &str) -> Option<Uuid> {
        Some(self.pins.get(user_id)?.identity_incarnation_id)
    }

    pub(crate) fn own_identity_replaced(&self, bundle: &IdentityBundle) -> bool {
        self.pins
            .get(&bundle.user_id)
            .is_some_and(|pin| pin.identity_incarnation_id != bundle.identity_incarnation_id)
    }

    pub(crate) fn forget(&mut self, user_id: &str) -> Result<()> {
        if !self.pins.contains_key(user_id) {
            return Ok(());
        }
        let mut next = self.pins.clone();
        next.remove(user_id);
        write_private(
            &self.path,
            &serde_json::to_vec(&StoredPins {
                version: 1,
                pins: next.clone(),
            })?,
        )?;
        self.pins = next;
        Ok(())
    }

    pub(crate) fn verify(
        &mut self,
        bundle: &IdentityBundle,
        anchor: Anchor<'_>,
        now_ms: u64,
    ) -> Result<VerifiedIdentity> {
        self.verify_current(bundle, anchor, now_ms, false, true)
    }

    pub(crate) fn verify_for_renewal(
        &mut self,
        bundle: &IdentityBundle,
        now_ms: u64,
    ) -> Result<VerifiedIdentity> {
        self.verify_current(bundle, Anchor::Pinned, now_ms, true, true)
    }

    pub(crate) fn historical(
        bundle: &IdentityBundle,
        root: &Root,
        at_ms: u64,
        previous: Option<(&IdentityBundle, u64)>,
    ) -> Result<VerifiedIdentity> {
        let mut history = Self {
            path: PathBuf::new(),
            pins: BTreeMap::new(),
        };
        if let Some((older, at)) = previous {
            history.verify_current(older, Anchor::Root(root), at, true, false)?;
        }
        history.verify_current(bundle, Anchor::Root(root), at_ms, false, false)
    }

    pub(crate) fn without_time(bundle: &IdentityBundle, root: &Root) -> Result<VerifiedIdentity> {
        let mut history = Self {
            path: PathBuf::new(),
            pins: BTreeMap::new(),
        };
        let now = super::now_ms();
        history.verify_current(bundle, Anchor::Root(root), now, true, false)
    }

    fn verify_current(
        &mut self,
        bundle: &IdentityBundle,
        anchor: Anchor<'_>,
        now_ms: u64,
        allow_expired: bool,
        persist: bool,
    ) -> Result<VerifiedIdentity> {
        if bundle.identity_incarnation_id.is_nil()
            || bundle.devices.is_empty()
            || bundle.devices.len() > 256
        {
            return Err(invalid("Identity bundle is incomplete."));
        }
        let list_body = decode(&bundle.device_list.body, 527_432)?;
        let list_signature = decode(&bundle.device_list.signature, 3309)?;
        let list = SignedDeviceList::parse_body(&list_body)?;
        if list.user_id != bundle.user_id {
            return Err(invalid("Device list belongs to another account."));
        }
        let root = bundle.root()?;
        let existing = self.pins.get(&bundle.user_id).filter(|pin| match anchor {
            Anchor::Pinned => true,
            Anchor::Root(approved) => pin.root == *approved,
        });
        match anchor {
            Anchor::Pinned if existing.is_none() => {
                return Err(Error::Trust(text!("You have not trusted this person yet.")));
            }
            Anchor::Root(approved) if *approved != root => {
                return Err(Error::Trust(text!(
                    "This account's identity is not the identity that was approved."
                )));
            }
            _ => {}
        }
        if let Some(pin) = existing {
            if pin.identity_incarnation_id != bundle.identity_incarnation_id || pin.root != root {
                return Err(Error::Trust(text!(
                    "This person started fresh. Trust their new identity in Friends first."
                )));
            }
            if list.generation < pin.generation {
                return Err(untrusted(
                    "The server sent an older device list than this device has.",
                ));
            }
            if list.generation > pin.generation {
                let previous = SignedDeviceList::parse_body(&decode(&pin.list_body, 527_432)?)?;
                if list.issued_at_ms <= previous.issued_at_ms {
                    return Err(untrusted("Device list issuance did not advance."));
                }
            }
            if list.generation == pin.generation
                && (bundle.device_list.body != pin.list_body
                    || bundle.device_list.signature != pin.list_signature)
            {
                return Err(untrusted(
                    "A device list changed without a newer generation.",
                ));
            }
        }
        if list.issued_at_ms > now_ms.saturating_add(5 * 60_000)
            || (!allow_expired && list.expires_at_ms.is_some_and(|expiry| expiry <= now_ms))
        {
            return Err(untrusted("The signed device list is no longer current."));
        }

        let mut incoming = BTreeMap::new();
        let mut bodies = BTreeMap::new();
        for envelope in &bundle.devices {
            let body = decode(&envelope.certificate, MAX_DEVICE_CERTIFICATE_BODY_LEN)?;
            let cert = DeviceCertificate::parse_body(&body)?;
            if cert.user_id != bundle.user_id
                || incoming
                    .insert(cert.device_id.clone(), envelope.clone())
                    .is_some()
            {
                return Err(invalid(
                    "Identity bundle contains a foreign or duplicate device.",
                ));
            }
            if cert.issued_at_ms > now_ms.saturating_add(5 * 60_000) || !cert.is_valid_at(now_ms) {
                return Err(untrusted(
                    "A device certificate is expired or not yet valid.",
                ));
            }
            bodies.insert(cert.device_id.clone(), (cert, body));
        }
        let entries = list
            .entries
            .iter()
            .map(|entry| entry.device_id.clone())
            .collect::<BTreeSet<_>>();
        if entries != incoming.keys().cloned().collect() {
            return Err(invalid("Device list and certificates disagree."));
        }
        let mut certificates = incoming.clone();
        if bundle.certificate_chain.len() > 256 {
            return Err(invalid("Device certificate ancestry exceeds its bound."));
        }
        for envelope in &bundle.certificate_chain {
            let body = decode(&envelope.certificate, MAX_DEVICE_CERTIFICATE_BODY_LEN)?;
            let certificate = DeviceCertificate::parse_body(&body)?;
            if certificate.user_id != bundle.user_id || bodies.contains_key(&certificate.device_id)
            {
                return Err(invalid(
                    "Certificate ancestry contains a foreign or duplicate device.",
                ));
            }
            certificates.insert(certificate.device_id.clone(), envelope.clone());
            bodies.insert(certificate.device_id.clone(), (certificate, body));
        }
        let mut prior = BTreeMap::new();
        if let Some(pin) = existing {
            for (id, envelope) in &pin.certificates {
                prior.insert(
                    id.clone(),
                    DeviceCertificate::parse_body(&decode(
                        &envelope.certificate,
                        MAX_DEVICE_CERTIFICATE_BODY_LEN,
                    )?)?,
                );
            }
        }
        let list_signer = bodies
            .get(&list.signer_device_id)
            .ok_or_else(|| invalid("The device-list signer is not active."))?;
        if let Some(pin) = existing {
            if pin.revoked.contains(&list.signer_device_id)
                || entries.iter().any(|id| pin.revoked.contains(id))
            {
                return Err(untrusted("A removed device cannot become trusted again."));
            }
            if list.generation > pin.generation {
                let endorsed = |start: &str| -> Result<()> {
                    let mut signer = start;
                    let mut seen = BTreeSet::new();
                    loop {
                        if !seen.insert(signer) || pin.revoked.contains(signer) {
                            return Err(untrusted(
                                "Device update has no currently trusted signer.",
                            ));
                        }
                        let candidate = &bodies
                            .get(signer)
                            .ok_or_else(|| invalid("Device signer is absent."))?
                            .0;
                        if let Some(trusted) = prior.get(signer) {
                            if trusted != candidate {
                                return Err(untrusted(
                                    "A previously trusted signer changed its certificate.",
                                ));
                            }
                            return Ok(());
                        }
                        if candidate.is_self_signed() {
                            return Err(untrusted(
                                "Device update is not endorsed by an already trusted device.",
                            ));
                        }
                        signer = &candidate.signer_device_id;
                    }
                };
                endorsed(&list.signer_device_id)?;
                for added in entries.iter().filter(|id| !prior.contains_key(*id)) {
                    endorsed(added)?;
                }
            }
            for (id, envelope) in &incoming {
                if let Some(previous) = pin.certificates.get(id)
                    && (previous.certificate != envelope.certificate
                        || previous.certificate_signature != envelope.certificate_signature)
                {
                    return Err(untrusted("An existing device changed its key material."));
                }
            }
        }
        verify_signed_device_list(&list_body, &list_signature, &list_signer.0.sig_public_key)?;
        for (device_id, (cert, body)) in &bodies {
            if entries.contains(device_id)
                && !list.entries.iter().any(|entry| {
                    entry.device_id == *device_id && entry.signer_device_id == cert.signer_device_id
                })
            {
                return Err(invalid("Certificate signer and device list disagree."));
            }
            let signer = bodies
                .get(&cert.signer_device_id)
                .map(|x| &x.0)
                .or_else(|| prior.get(&cert.signer_device_id))
                .ok_or_else(|| untrusted("A device certificate has no verifiable signer."))?;
            if signer.issued_at_ms > cert.issued_at_ms || !signer.is_valid_at(cert.issued_at_ms) {
                return Err(untrusted(
                    "Certificate was issued outside its signer's validity.",
                ));
            }
            verify_certificate(
                body,
                &decode(&certificates[device_id].certificate_signature, 3309)?,
                &signer.sig_public_key,
            )?;
            validate_bootstrap_chain(device_id, &bodies)?;
        }
        let mut revoked = existing.map_or_default(|p| p.revoked.clone());
        revoked.extend(bodies.keys().filter(|id| !entries.contains(*id)).cloned());
        if let Some(pin) = existing {
            revoked.extend(
                pin.certificates
                    .keys()
                    .filter(|id| !entries.contains(*id))
                    .cloned(),
            );
        }
        let pin = Pin {
            identity_incarnation_id: bundle.identity_incarnation_id,
            generation: list.generation,
            list_body: bundle.device_list.body.clone(),
            list_signature: bundle.device_list.signature.clone(),
            certificates: incoming,
            revoked,
            root,
        };
        if self.pins.get(&bundle.user_id) != Some(&pin) {
            let mut next = self.pins.clone();
            next.insert(bundle.user_id.clone(), pin);
            if persist {
                write_private(
                    &self.path,
                    &serde_json::to_vec(&StoredPins {
                        version: 1,
                        pins: next.clone(),
                    })?,
                )?;
            }
            self.pins = next;
        }
        Ok(VerifiedIdentity {
            generation: list.generation,
            devices: bodies
                .into_iter()
                .filter(|(id, _)| entries.contains(id))
                .map(|(id, (cert, _))| (id, cert))
                .collect(),
            list,
            root,
        })
    }
}

fn validate_bootstrap_chain(
    start: &str,
    bodies: &BTreeMap<String, (DeviceCertificate, Vec<u8>)>,
) -> Result<()> {
    let mut seen = BTreeSet::new();
    let mut current = start;
    loop {
        if !seen.insert(current) {
            return Err(invalid("Device certificate signing cycle."));
        }
        let cert = &bodies
            .get(current)
            .ok_or_else(|| invalid("Device signer is absent."))?
            .0;
        if cert.is_self_signed() {
            return Ok(());
        }
        current = &cert.signer_device_id;
    }
}

#[cfg(test)]
mod tests;

pub(crate) fn decode(value: &str, limit: usize) -> Result<Vec<u8>> {
    if value.len() > limit.div_ceil(3).saturating_mul(4) {
        return Err(invalid("Encoded data exceeds its limit."));
    }
    let bytes = BASE64
        .decode(value)
        .map_err(|_| invalid("Data is not base64."))?;
    if bytes.len() > limit {
        return Err(invalid("Decoded data exceeds its limit."));
    }
    Ok(bytes)
}
