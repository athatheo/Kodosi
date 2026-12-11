use super::*;
use crate::identity::{
    device_cert::{SignedDeviceCertificate, build_cert_for, build_self_cert},
    keys::DeviceKeys,
    signed_device_list::{
        DeviceListEntry, SignedDeviceListEnvelope, build_bootstrap_list, build_replacement_list,
    },
};

fn certificate(signed: SignedDeviceCertificate) -> CertificateEnvelope {
    CertificateEnvelope {
        certificate: BASE64.encode(signed.body_bytes),
        certificate_signature: BASE64.encode(signed.signature),
    }
}
fn list(signed: &SignedDeviceListEnvelope) -> DeviceListEnvelope {
    DeviceListEnvelope {
        body: BASE64.encode(&signed.body_bytes),
        signature: BASE64.encode(&signed.signature),
    }
}
struct Fixture {
    root: tempfile::TempDir,
    user: String,
    a: DeviceKeys,
    b: DeviceKeys,
    cert_a: CertificateEnvelope,
    cert_b: CertificateEnvelope,
    initial: SignedDeviceListEnvelope,
    both: SignedDeviceListEnvelope,
    bundle: IdentityBundle,
}
impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let user = Uuid::now_v7().to_string();
        let a = DeviceKeys::generate().unwrap();
        let b = DeviceKeys::generate().unwrap();
        let cert_a = certificate(
            build_self_cert(&user, &a.device_id, "a", a.signing_key(), 1000, None).unwrap(),
        );
        let cert_b = certificate(
            build_cert_for(
                &user,
                &b.device_id,
                "b",
                b.signing_public(),
                &a.device_id,
                a.signing_key(),
                1100,
                None,
            )
            .unwrap(),
        );
        let initial =
            build_bootstrap_list(&user, &a.device_id, a.signing_key(), 1000, Some(20_000)).unwrap();
        let mut entries = initial.list().entries;
        entries.push(DeviceListEntry {
            device_id: b.device_id.clone(),
            signer_device_id: a.device_id.clone(),
        });
        let both = build_replacement_list(
            &user,
            1,
            &initial.list().entries,
            entries,
            &a.device_id,
            a.signing_key(),
            1100,
            Some(20_000),
        )
        .unwrap();
        let bundle = IdentityBundle {
            user_id: user.clone(),
            identity_incarnation_id: Uuid::now_v7(),
            device_list: list(&initial),
            devices: vec![cert_a.clone()],
            certificate_chain: vec![],
        };
        Self {
            root,
            user,
            a,
            b,
            cert_a,
            cert_b,
            initial,
            both,
            bundle,
        }
    }
    fn pins(&self) -> Pins {
        Pins::load(self.root.path().join("pins.json")).unwrap()
    }
    fn with_both(&self) -> IdentityBundle {
        IdentityBundle {
            device_list: list(&self.both),
            devices: vec![self.cert_a.clone(), self.cert_b.clone()],
            ..self.bundle.clone()
        }
    }
    fn again(&self) -> IdentityBundle {
        let c = DeviceKeys::generate().unwrap();
        let cert =
            build_self_cert(&self.user, &c.device_id, "c", c.signing_key(), 1500, None).unwrap();
        let first = build_bootstrap_list(
            &self.user,
            &c.device_id,
            c.signing_key(),
            1500,
            Some(20_000),
        )
        .unwrap();
        IdentityBundle {
            user_id: self.user.clone(),
            identity_incarnation_id: Uuid::now_v7(),
            device_list: list(&first),
            devices: vec![certificate(cert)],
            certificate_chain: vec![],
        }
    }
    fn only_b(&self) -> IdentityBundle {
        let signed = build_replacement_list(
            &self.user,
            2,
            &self.both.list().entries,
            vec![self.both.list().entries[1].clone()],
            &self.b.device_id,
            self.b.signing_key(),
            1200,
            Some(20_000),
        )
        .unwrap();
        IdentityBundle {
            device_list: list(&signed),
            devices: vec![self.cert_b.clone()],
            certificate_chain: vec![self.cert_a.clone()],
            ..self.bundle.clone()
        }
    }
}

#[test]
fn inactive_ancestor_verifies_but_never_receives_a_key() {
    let fixture = Fixture::new();
    let verified = fixture
        .pins()
        .verify(
            &fixture.only_b(),
            Anchor::Root(&fixture.only_b().root().unwrap()),
            2000,
        )
        .unwrap();
    assert_eq!(verified.devices.len(), 1);
    assert!(verified.devices.contains_key(&fixture.b.device_id));
    assert!(!verified.devices.contains_key(&fixture.a.device_id));
}

#[test]
fn revocation_and_generation_survive_reload() {
    let fixture = Fixture::new();
    let mut pins = fixture.pins();
    pins.verify(
        &fixture.with_both(),
        Anchor::Root(&fixture.with_both().root().unwrap()),
        2000,
    )
    .unwrap();
    let removed = fixture.only_b();
    pins.verify(&removed, Anchor::Pinned, 2000).unwrap();
    let mut pins = fixture.pins();
    let (user, a, b) = (&fixture.user, &fixture.a.device_id, &fixture.b.device_id);
    assert!(pins.is_revoked(user, a) && !pins.is_revoked(user, b));
    assert_eq!(pins.revoked(user), BTreeSet::from([a.clone()]));
    assert_eq!(pins.devices(user).collect::<Vec<_>>(), [b]);
    assert_eq!(pins.root(user), Some(removed.root().unwrap()));
    assert_eq!(
        pins.incarnation(user),
        Some(removed.identity_incarnation_id)
    );
    assert!(
        pins.verify(&fixture.with_both(), Anchor::Pinned, 2000)
            .is_err()
    );
    let previous =
        SignedDeviceList::parse_body(&decode(&removed.device_list.body, 527_432).unwrap()).unwrap();
    let readded = build_replacement_list(
        &fixture.user,
        previous.generation,
        &previous.entries,
        fixture.both.list().entries,
        &fixture.b.device_id,
        fixture.b.signing_key(),
        1300,
        Some(20_000),
    )
    .unwrap();
    let bad = IdentityBundle {
        device_list: list(&readded),
        devices: vec![fixture.cert_a.clone(), fixture.cert_b.clone()],
        certificate_chain: vec![],
        ..removed.clone()
    };
    for previous in [&fixture.bundle, &fixture.with_both(), &bad] {
        for reload in [false, true] {
            if reload {
                pins = fixture.pins();
            }
            assert!(pins.verify(previous, Anchor::Pinned, 2000).is_err());
            assert!(pins.is_revoked(user, a));
            assert_eq!(pins.devices(user).collect::<Vec<_>>(), [b]);
            pins.verify(&removed, Anchor::Pinned, 2000).unwrap();
        }
    }
}

#[test]
fn skipped_enrollment_can_chain_to_retained_pin() {
    let fixture = Fixture::new();
    let mut pins = fixture.pins();
    pins.verify(
        &fixture.bundle,
        Anchor::Root(&fixture.bundle.root().unwrap()),
        2000,
    )
    .unwrap();
    let verified = pins
        .verify(&fixture.only_b(), Anchor::Pinned, 2000)
        .unwrap();
    assert_eq!(verified.devices.len(), 1);
}

#[test]
fn identity_replacement_and_same_generation_equivocation_fail_closed() {
    let fixture = Fixture::new();
    let mut pins = fixture.pins();
    pins.verify(
        &fixture.bundle,
        Anchor::Root(&fixture.bundle.root().unwrap()),
        2000,
    )
    .unwrap();
    let mut changed = fixture.bundle.clone();
    changed.identity_incarnation_id = Uuid::now_v7();
    assert!(
        pins.verify(&changed, Anchor::Root(&changed.root().unwrap()), 2000)
            .is_err()
    );
    let changed_list = build_bootstrap_list(
        &fixture.user,
        &fixture.a.device_id,
        fixture.a.signing_key(),
        1200,
        Some(30_000),
    )
    .unwrap();
    let changed = IdentityBundle {
        device_list: list(&changed_list),
        ..fixture.bundle.clone()
    };
    assert!(
        pins.verify(&changed, Anchor::Root(&changed.root().unwrap()), 2000)
            .is_err()
    );
    assert_eq!(
        pins.verify(&fixture.bundle, Anchor::Pinned, 2000)
            .unwrap()
            .generation,
        1
    );
}

#[test]
fn expired_pin_is_renewal_only_and_first_use_is_explicit() {
    let fixture = Fixture::new();
    let mut pins = fixture.pins();
    assert!(pins.verify(&fixture.bundle, Anchor::Pinned, 2000).is_err());
    assert!(pins.verify_for_renewal(&fixture.bundle, 30_000).is_err());
    pins.verify(
        &fixture.bundle,
        Anchor::Root(&fixture.bundle.root().unwrap()),
        2000,
    )
    .unwrap();
    assert!(
        pins.verify(&fixture.bundle, Anchor::Pinned, 30_000)
            .is_err()
    );
    assert_eq!(
        pins.verify_for_renewal(&fixture.bundle, 30_000)
            .unwrap()
            .generation,
        1
    );
    assert_eq!(fixture.initial.list().generation, 1);
}

#[test]
fn malformed_and_foreign_ancestry_is_rejected() {
    let fixture = Fixture::new();
    let mut bundle = fixture.only_b();
    bundle.certificate_chain[0].certificate_signature = BASE64.encode([0; 3309]);
    assert!(
        fixture
            .pins()
            .verify(&bundle, Anchor::Root(&bundle.root().unwrap()), 2000)
            .is_err()
    );
    let mut bundle = fixture.only_b();
    bundle.user_id = Uuid::now_v7().to_string();
    assert!(
        fixture
            .pins()
            .verify(&bundle, Anchor::Root(&bundle.root().unwrap()), 2000)
            .is_err()
    );
}

#[test]
fn own_identity_replacement_needs_an_explicit_forget_before_first_use() {
    let fixture = Fixture::new();
    let now = 1_500;
    let mut pins = fixture.pins();
    pins.verify(
        &fixture.bundle,
        Anchor::Root(&fixture.bundle.root().unwrap()),
        now,
    )
    .unwrap();
    let mut replaced = fixture.bundle.clone();
    replaced.identity_incarnation_id = Uuid::now_v7();
    assert!(!pins.own_identity_replaced(&fixture.bundle));
    assert!(pins.own_identity_replaced(&replaced));
    assert!(matches!(
        pins.verify_for_renewal(&replaced, now),
        Err(Error::Trust(_))
    ));
    pins.forget(&fixture.user).unwrap();
    assert!(!pins.contains(&fixture.user));
    pins.verify(&replaced, Anchor::Root(&replaced.root().unwrap()), now)
        .unwrap();
    let reloaded = fixture.pins();
    assert!(reloaded.contains(&fixture.user));
    assert!(!reloaded.own_identity_replaced(&replaced));
    assert!(reloaded.own_identity_replaced(&fixture.bundle));
}

#[test]
fn an_identity_with_another_first_device_is_refused_and_leaves_no_pin() {
    let fixture = Fixture::new();
    let mut pins = fixture.pins();
    assert!(matches!(
        pins.verify(&fixture.bundle, Anchor::Root(&[7; 32]), 2000),
        Err(Error::Trust(_))
    ));
    assert!(!pins.contains(&fixture.user));
}

#[test]
fn an_approved_new_identity_replaces_the_pin_of_the_old_identity() {
    let fixture = Fixture::new();
    let mut pins = fixture.pins();
    pins.verify(
        &fixture.with_both(),
        Anchor::Root(&fixture.bundle.root().unwrap()),
        2000,
    )
    .unwrap();
    let again = fixture.again();
    let root = again.root().unwrap();
    assert_ne!(root, fixture.bundle.root().unwrap());
    assert!(pins.verify(&again, Anchor::Pinned, 2000).is_err());
    assert!(
        pins.verify(&again, Anchor::Root(&fixture.bundle.root().unwrap()), 2000)
            .is_err()
    );
    let verified = pins.verify(&again, Anchor::Root(&root), 2000).unwrap();
    assert_eq!(verified.root, root);
    assert_eq!(
        fixture
            .pins()
            .verify(&again, Anchor::Pinned, 2000)
            .unwrap()
            .root,
        root
    );
    assert!(
        fixture
            .pins()
            .verify(&fixture.with_both(), Anchor::Pinned, 2000)
            .is_err()
    );
}

#[test]
fn a_bundle_with_two_first_devices_is_refused() {
    let fixture = Fixture::new();
    let mut bundle = fixture.again();
    bundle.certificate_chain.push(fixture.cert_a.clone());
    assert!(bundle.root().is_err());
    assert!(
        fixture
            .pins()
            .verify(&bundle, Anchor::Root(&fixture.bundle.root().unwrap()), 2000)
            .is_err()
    );
}

#[test]
fn a_removed_device_cannot_approve_a_new_device() {
    let fixture = Fixture::new();
    let mut pins = fixture.pins();
    pins.verify(
        &fixture.with_both(),
        Anchor::Root(&fixture.with_both().root().unwrap()),
        2000,
    )
    .unwrap();
    let removed = fixture.only_b();
    pins.verify(&removed, Anchor::Pinned, 2000).unwrap();
    let previous =
        SignedDeviceList::parse_body(&decode(&removed.device_list.body, 527_432).unwrap()).unwrap();
    let approved_by = |approver: &DeviceKeys| {
        let added = DeviceKeys::generate().unwrap();
        let mut entries = previous.entries.clone();
        entries.push(DeviceListEntry {
            device_id: added.device_id.clone(),
            signer_device_id: approver.device_id.clone(),
        });
        let signed = build_replacement_list(
            &fixture.user,
            previous.generation,
            &previous.entries,
            entries,
            &fixture.b.device_id,
            fixture.b.signing_key(),
            1300,
            Some(20_000),
        )
        .unwrap();
        let added = build_cert_for(
            &fixture.user,
            &added.device_id,
            "added",
            added.signing_public(),
            &approver.device_id,
            approver.signing_key(),
            1300,
            None,
        )
        .unwrap();
        IdentityBundle {
            device_list: list(&signed),
            devices: vec![fixture.cert_b.clone(), certificate(added)],
            certificate_chain: vec![fixture.cert_a.clone()],
            ..removed.clone()
        }
    };
    assert!(
        pins.verify(&approved_by(&fixture.a), Anchor::Pinned, 2000)
            .is_err()
    );
    pins.verify(&approved_by(&fixture.b), Anchor::Pinned, 2000)
        .unwrap();
}

#[test]
fn a_device_that_a_removed_device_approved_cannot_sign_itself_into_the_account() {
    let fixture = Fixture::new();
    let mut pins = fixture.pins();
    pins.verify(
        &fixture.with_both(),
        Anchor::Root(&fixture.with_both().root().unwrap()),
        2000,
    )
    .unwrap();
    let both = fixture.both.list().entries;
    let first = both[0].clone();
    let only_a = build_replacement_list(
        &fixture.user,
        2,
        &both,
        vec![first.clone()],
        &fixture.a.device_id,
        fixture.a.signing_key(),
        1200,
        Some(20_000),
    )
    .unwrap();
    let removed = IdentityBundle {
        device_list: list(&only_a),
        ..fixture.bundle.clone()
    };
    pins.verify(&removed, Anchor::Pinned, 2000).unwrap();

    let added = DeviceKeys::generate().unwrap();
    let entries = vec![
        first,
        DeviceListEntry {
            device_id: added.device_id.clone(),
            signer_device_id: fixture.b.device_id.clone(),
        },
    ];
    let signed_by_the_added_device = build_replacement_list(
        &fixture.user,
        3,
        &entries,
        entries.clone(),
        &added.device_id,
        added.signing_key(),
        1300,
        Some(20_000),
    )
    .unwrap();
    let approved_by_the_removed_device = build_cert_for(
        &fixture.user,
        &added.device_id,
        "added",
        added.signing_public(),
        &fixture.b.device_id,
        fixture.b.signing_key(),
        1300,
        None,
    )
    .unwrap();
    let bundle = IdentityBundle {
        device_list: list(&signed_by_the_added_device),
        devices: vec![
            fixture.cert_a.clone(),
            certificate(approved_by_the_removed_device),
        ],
        certificate_chain: vec![fixture.cert_b],
        ..removed
    };
    assert!(pins.verify(&bundle, Anchor::Pinned, 2000).is_err());
}

#[test]
fn a_list_or_certificate_dated_ahead_of_the_clock_or_before_its_signer_is_refused() {
    const DATED: u64 = 10_000_000;
    let fixture = Fixture::new();
    let (user, a) = (&fixture.user, &fixture.a);
    let trusted_at = |bundle: &IdentityBundle, now| {
        Pins::historical(bundle, &bundle.root().unwrap(), now, None).is_ok()
    };
    let (two_minutes_behind, an_hour_behind) = (DATED - 2 * 60_000, DATED - 60 * 60_000);

    let list_at = |issued| {
        list(&build_bootstrap_list(user, &a.device_id, a.signing_key(), issued, None).unwrap())
    };
    let dated_list = IdentityBundle {
        device_list: list_at(DATED),
        ..fixture.bundle.clone()
    };
    assert!(trusted_at(&dated_list, two_minutes_behind));
    assert!(!trusted_at(&dated_list, an_hour_behind));

    let dated_certificate = IdentityBundle {
        device_list: list_at(1000),
        devices: vec![certificate(
            build_self_cert(user, &a.device_id, "a", a.signing_key(), DATED, None).unwrap(),
        )],
        ..fixture.bundle.clone()
    };
    assert!(trusted_at(&dated_certificate, two_minutes_behind));
    assert!(!trusted_at(&dated_certificate, an_hour_behind));

    let before_its_signer = build_cert_for(
        user,
        &fixture.b.device_id,
        "b",
        fixture.b.signing_public(),
        &a.device_id,
        a.signing_key(),
        900,
        None,
    )
    .unwrap();
    let backdated = IdentityBundle {
        devices: vec![fixture.cert_a.clone(), certificate(before_its_signer)],
        ..fixture.with_both()
    };
    assert!(trusted_at(&fixture.with_both(), 2000));
    assert!(!trusted_at(&backdated, 2000));
}

#[test]
fn a_certificate_is_refused_from_its_end_and_so_is_one_that_its_signer_signed_after_the_signer_s_end()
 {
    let fixture = Fixture::new();
    let (user, a) = (&fixture.user, &fixture.a);
    let trusted_at = |bundle: &IdentityBundle, now| {
        Pins::historical(bundle, &bundle.root().unwrap(), now, None).is_ok()
    };
    let first_until = |end| {
        certificate(
            build_self_cert(user, &a.device_id, "a", a.signing_key(), 1000, Some(end)).unwrap(),
        )
    };

    let ends = IdentityBundle {
        devices: vec![first_until(5_000)],
        ..fixture.bundle.clone()
    };
    assert!(trusted_at(&ends, 4_999));
    assert!(!trusted_at(&ends, 5_000));

    let signed_while_valid = IdentityBundle {
        devices: vec![first_until(1_101), fixture.cert_b.clone()],
        ..fixture.with_both()
    };
    let signed_after_the_end = IdentityBundle {
        devices: vec![first_until(1_100), fixture.cert_b.clone()],
        ..fixture.with_both()
    };
    assert!(trusted_at(&signed_while_valid, 1_050));
    assert!(!trusted_at(&signed_after_the_end, 1_050));
}

#[test]
fn a_newer_device_list_is_refused_unless_it_was_issued_after_the_list_that_this_device_holds() {
    let fixture = Fixture::new();
    let (user, a) = (&fixture.user, &fixture.a);
    let mut pins = fixture.pins();
    pins.verify(
        &fixture.bundle,
        Anchor::Root(&fixture.bundle.root().unwrap()),
        2000,
    )
    .unwrap();
    let issued_with_the_first = build_replacement_list(
        user,
        1,
        &fixture.initial.list().entries,
        fixture.both.list().entries,
        &a.device_id,
        a.signing_key(),
        1000,
        Some(20_000),
    )
    .unwrap();
    let not_later = IdentityBundle {
        device_list: list(&issued_with_the_first),
        ..fixture.with_both()
    };
    assert!(pins.verify(&not_later, Anchor::Pinned, 2000).is_err());
    assert_eq!(
        pins.verify(&fixture.with_both(), Anchor::Pinned, 2000)
            .unwrap()
            .generation,
        2
    );
}

#[test]
fn trust_that_this_device_cannot_read_is_an_error_and_not_empty_trust() {
    let folder = tempfile::tempdir().unwrap();
    assert!(Pins::load(folder.path().to_owned()).is_err());
}

#[cfg(feature = "host")]
#[test]
fn kodosi_screen_tells_apart_accounts_whose_server_and_id_join_to_the_same_text() {
    let root = [7; 32];
    assert_ne!(
        owner_key("https://auth.example.org/a", "bc", &root),
        owner_key("https://auth.example.org/ab", "c", &root)
    );
    assert_ne!(
        owner_key("https://auth.example.org", "maya", &root),
        owner_key("https://auth.example.org", "maya", &[8; 32])
    );
}
