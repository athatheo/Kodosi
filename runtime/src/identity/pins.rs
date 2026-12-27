//! Which identity this device saw first for each person. Another one later is refused.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

use aws_lc_rs::digest::{Context, SHA256};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    crypto::decode,
    device_cert::{DeviceCertificate, verify_certificate},
    signed_device_list::{SignedDeviceList, verify_signed_device_list},
    storage::kept,
    wire_codec::{
        MAX_DEVICE_CERTIFICATE_BODY_LEN, MAX_SIGNED_DEVICE_LIST_BODY_LEN, ML_DSA_65_SIGNATURE_LEN,
    },
};
use crate::error::network::{Error, Result, invalid, untrusted};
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

    /// The root of an identity that this device began itself, as long as no other device is in it. The only certificate
    /// carries the signature of the device's own key, so it needs nobody's word for it.
    pub(crate) fn begun_by(&self, device_id: &str, signing_public: &[u8]) -> Option<Root> {
        let ([only], []) = (&self.devices[..], &self.certificate_chain[..]) else {
            return None;
        };
        let body = decode(&only.certificate, MAX_DEVICE_CERTIFICATE_BODY_LEN).ok()?;
        let signature = decode(&only.certificate_signature, ML_DSA_65_SIGNATURE_LEN).ok()?;
        let certificate = verify_certificate(&body, &signature, signing_public).ok()?;
        (certificate.is_self_signed()
            && certificate.user_id == self.user_id
            && certificate.device_id == device_id)
            .then(|| root_of(&body))
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Anchor<'a> {
    Pinned,
    Root(&'a Root),
}

/// Whether a signed list that has run out still says which devices belong to a person.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ended {
    Counts,
    Refused,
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

impl Default for StoredPins {
    fn default() -> Self {
        Self {
            version: 1,
            pins: BTreeMap::new(),
        }
    }
}

#[derive(Default)]
pub(crate) struct Pins {
    path: PathBuf,
    pins: BTreeMap<String, Pin>,
}

impl Pins {
    pub(crate) fn load(path: PathBuf) -> Result<Self> {
        let StoredPins { version, pins } = kept(&path, 16 * 1024 * 1024)?;
        if version != 1 {
            return Err(invalid("Saved device trust uses an unsupported format."));
        }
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
        let mut pins = self.pins.clone();
        pins.remove(user_id);
        self.save(pins)
    }

    fn keep(&mut self, user_id: &str, pin: Pin) -> Result<()> {
        if self.pins.get(user_id) == Some(&pin) {
            return Ok(());
        }
        let mut pins = self.pins.clone();
        pins.insert(user_id.to_owned(), pin);
        self.save(pins)
    }

    fn save(&mut self, pins: BTreeMap<String, Pin>) -> Result<()> {
        let stored = StoredPins { version: 1, pins };
        write_private(&self.path, &serde_json::to_vec(&stored)?)?;
        self.pins = stored.pins;
        Ok(())
    }

    pub(crate) fn verify(
        &mut self,
        bundle: &IdentityBundle,
        anchor: Anchor<'_>,
        now_ms: u64,
    ) -> Result<VerifiedIdentity> {
        let (pin, verified) = self.check(bundle, anchor, now_ms, Ended::Refused)?;
        self.keep(&bundle.user_id, pin)?;
        Ok(verified)
    }

    pub(crate) fn verify_for_renewal(
        &mut self,
        bundle: &IdentityBundle,
        anchor: Anchor<'_>,
        now_ms: u64,
    ) -> Result<VerifiedIdentity> {
        let (pin, verified) = self.check(bundle, anchor, now_ms, Ended::Counts)?;
        self.keep(&bundle.user_id, pin)?;
        Ok(verified)
    }

    pub(crate) fn historical(
        bundle: &IdentityBundle,
        root: &Root,
        at_ms: u64,
        previous: Option<(&IdentityBundle, u64)>,
    ) -> Result<VerifiedIdentity> {
        let mut history = Self::default();
        if let Some((older, at)) = previous {
            let (pin, _) = history.check(older, Anchor::Root(root), at, Ended::Counts)?;
            history.pins.insert(older.user_id.clone(), pin);
        }
        let (_, verified) = history.check(bundle, Anchor::Root(root), at_ms, Ended::Refused)?;
        Ok(verified)
    }

    /// Someone who leaves signs with the devices that the group last knew. Their list can have run
    /// out since then.
    pub(crate) fn last_known(
        bundle: &IdentityBundle,
        root: &Root,
        at_ms: u64,
    ) -> Result<VerifiedIdentity> {
        let nothing = Self::default();
        let (_, verified) = nothing.check(bundle, Anchor::Root(root), at_ms, Ended::Counts)?;
        Ok(verified)
    }

    pub(crate) fn without_time(bundle: &IdentityBundle, root: &Root) -> Result<VerifiedIdentity> {
        Self::last_known(bundle, root, crate::clock::now_ms())
    }

    /// A bundle must match the approved identity. Reject it if a pin is required and the account has
    /// no trusted pin.
    fn pinned(
        &self,
        bundle: &IdentityBundle,
        anchor: Anchor<'_>,
        root: &Root,
    ) -> Result<Option<&Pin>> {
        let existing = self.pins.get(&bundle.user_id).filter(|pin| match anchor {
            Anchor::Pinned => true,
            Anchor::Root(approved) => pin.root == *approved,
        });
        match anchor {
            Anchor::Pinned if existing.is_none() => {
                Err(Error::Trust(text!("You have not trusted this person yet.")))
            }
            Anchor::Root(approved) if approved != root => Err(Error::Trust(text!(
                "This account's identity is not the identity that was approved."
            ))),
            _ => Ok(existing),
        }
    }

    /// Checks a bundle in this order: what it says, whether it continues what this device trusted
    /// before, and whether everything is signed by the device that it names. The pin is what this
    /// device can trust from then on.
    fn check(
        &self,
        bundle: &IdentityBundle,
        anchor: Anchor<'_>,
        now_ms: u64,
        ended: Ended,
    ) -> Result<(Pin, VerifiedIdentity)> {
        if bundle.identity_incarnation_id.is_nil()
            || bundle.devices.is_empty()
            || bundle.devices.len() > 256
        {
            return Err(invalid("Identity bundle is incomplete."));
        }
        let list_body = decode(&bundle.device_list.body, MAX_SIGNED_DEVICE_LIST_BODY_LEN)?;
        let list_signature = decode(&bundle.device_list.signature, ML_DSA_65_SIGNATURE_LEN)?;
        let list = SignedDeviceList::parse_body(&list_body)?;
        if list.user_id != bundle.user_id {
            return Err(invalid("Device list belongs to another account."));
        }
        let root = bundle.root()?;
        let existing = self.pinned(bundle, anchor, &root)?;
        if let Some(pin) = existing {
            pin.is_continued_by(bundle, &list, &root)?;
        }
        if list.issued_at_ms > now_ms.saturating_add(5 * 60_000)
            || (ended == Ended::Refused && list.has_ended(now_ms))
        {
            return Err(untrusted("The signed device list is no longer current."));
        }
        let devices = Devices::read(bundle, &list, now_ms)?;
        let prior = match existing {
            Some(pin) => pin.known()?,
            None => BTreeMap::new(),
        };
        let list_signer = devices
            .bodies
            .get(&list.signer_device_id)
            .ok_or_else(|| invalid("The device-list signer is not active."))?;
        if let Some(pin) = existing {
            pin.keeps_trust(&list, &devices, &prior)?;
        }
        verify_signed_device_list(&list_body, &list_signature, &list_signer.0.sig_public_key)?;
        devices.signed_right(&list, &prior)?;
        let entries = &devices.entries;
        let mut revoked = existing.map_or_default(|p| p.revoked.clone());
        revoked.extend(
            devices
                .bodies
                .keys()
                .filter(|id| !entries.contains(*id))
                .cloned(),
        );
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
            certificates: devices.incoming,
            revoked,
            root,
        };
        let listed = devices.entries;
        let verified = VerifiedIdentity {
            generation: list.generation,
            devices: devices
                .bodies
                .into_iter()
                .filter(|(id, _)| listed.contains(id))
                .map(|(id, (cert, _))| (id, cert))
                .collect(),
            list,
            root,
        };
        Ok((pin, verified))
    }
}

impl Pin {
    /// The bundle is of the same identity, and its list is the one this device holds or a later one.
    fn is_continued_by(
        &self,
        bundle: &IdentityBundle,
        list: &SignedDeviceList,
        root: &Root,
    ) -> Result<()> {
        if self.identity_incarnation_id != bundle.identity_incarnation_id || self.root != *root {
            return Err(Error::Trust(text!(
                "This person started fresh. Trust their new identity in Friends first."
            )));
        }
        if list.generation < self.generation {
            return Err(untrusted(
                "The server sent an older device list than this device has.",
            ));
        }
        if list.generation > self.generation {
            let previous = SignedDeviceList::parse_body(&decode(
                &self.list_body,
                MAX_SIGNED_DEVICE_LIST_BODY_LEN,
            )?)?;
            if list.issued_at_ms <= previous.issued_at_ms {
                return Err(untrusted("Device list issuance did not advance."));
            }
        }
        if list.generation == self.generation
            && (bundle.device_list.body != self.list_body
                || bundle.device_list.signature != self.list_signature)
        {
            return Err(untrusted(
                "A device list changed without a newer generation.",
            ));
        }
        Ok(())
    }

    /// The certificates of the devices that this device trusted last.
    fn known(&self) -> Result<BTreeMap<String, DeviceCertificate>> {
        let mut known = BTreeMap::new();
        for (id, envelope) in &self.certificates {
            let body = decode(&envelope.certificate, MAX_DEVICE_CERTIFICATE_BODY_LEN)?;
            known.insert(id.clone(), DeviceCertificate::parse_body(&body)?);
        }
        Ok(known)
    }

    /// Removed devices cannot return. A previously trusted device must approve each new list. Device
    /// keys must stay the same.
    fn keeps_trust(
        &self,
        list: &SignedDeviceList,
        devices: &Devices,
        prior: &BTreeMap<String, DeviceCertificate>,
    ) -> Result<()> {
        if self.revoked.contains(&list.signer_device_id)
            || devices.entries.iter().any(|id| self.revoked.contains(id))
        {
            return Err(untrusted("A removed device cannot become trusted again."));
        }
        if list.generation > self.generation {
            self.endorsed(&list.signer_device_id, devices, prior)?;
            for added in devices.entries.iter().filter(|id| !prior.contains_key(*id)) {
                self.endorsed(added, devices, prior)?;
            }
        }
        for (id, envelope) in &devices.incoming {
            if let Some(previous) = self.certificates.get(id)
                && (previous.certificate != envelope.certificate
                    || previous.certificate_signature != envelope.certificate_signature)
            {
                return Err(untrusted("An existing device changed its key material."));
            }
        }
        Ok(())
    }

    /// Follows who approved a device, back to a device that was trusted before.
    fn endorsed<'a>(
        &self,
        start: &'a str,
        devices: &'a Devices,
        prior: &BTreeMap<String, DeviceCertificate>,
    ) -> Result<()> {
        let mut signer = start;
        let mut seen = BTreeSet::new();
        loop {
            if !seen.insert(signer) || self.revoked.contains(signer) {
                return Err(untrusted("Device update has no currently trusted signer."));
            }
            let candidate = &devices
                .bodies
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
    }
}

/// The devices of a bundle, as their certificates name them.
struct Devices {
    /// The certificates of the devices that the list names.
    incoming: BTreeMap<String, CertificateEnvelope>,
    /// Those and the devices that approved them, each with the bytes that were signed.
    bodies: BTreeMap<String, (DeviceCertificate, Vec<u8>)>,
    /// The envelopes of all of them, for their signatures.
    certificates: BTreeMap<String, CertificateEnvelope>,
    /// The devices that the list names.
    entries: BTreeSet<String>,
}

impl Devices {
    /// Reads the certificates of a bundle. They are all of this account, each device stands once,
    /// and the list names exactly the active ones.
    fn read(bundle: &IdentityBundle, list: &SignedDeviceList, now_ms: u64) -> Result<Self> {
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
        Ok(Self {
            incoming,
            bodies,
            certificates,
            entries,
        })
    }

    /// Every certificate is signed by the device that it names, within that device's time, and
    /// leads back to a device that signed itself.
    fn signed_right(
        &self,
        list: &SignedDeviceList,
        prior: &BTreeMap<String, DeviceCertificate>,
    ) -> Result<()> {
        for (device_id, (cert, body)) in &self.bodies {
            if self.entries.contains(device_id)
                && !list.entries.iter().any(|entry| {
                    entry.device_id == *device_id && entry.signer_device_id == cert.signer_device_id
                })
            {
                return Err(invalid("Certificate signer and device list disagree."));
            }
            let signer = self
                .bodies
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
                &decode(
                    &self.certificates[device_id].certificate_signature,
                    ML_DSA_65_SIGNATURE_LEN,
                )?,
                &signer.sig_public_key,
            )?;
            validate_bootstrap_chain(device_id, &self.bodies)?;
        }
        Ok(())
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
pub(crate) mod tests;
