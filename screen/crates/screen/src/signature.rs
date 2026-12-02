use std::ptr::{self, NonNull};

use objc2_core_foundation::{CFData, CFDictionary, CFRetained, CFString, CFType};
use objc2_security::{
    SecCSFlags, SecCode, SecRequirement, errSecSuccess, kSecCSSigningInformation,
    kSecCodeInfoTeamIdentifier, kSecGuestAttributeAudit,
};

use crate::handover::AuditToken;

pub enum Signer {
    Team(String),
    NoTeam,
}

impl Signer {
    pub fn own() -> Option<Self> {
        let mut code = ptr::null_mut();
        // SAFETY: `code` is valid to write.
        let found =
            unsafe { SecCode::copy_self(SecCSFlags::DefaultFlags, NonNull::from(&mut code)) };
        if found != errSecSuccess {
            return None;
        }
        // SAFETY: the call succeeded, so `code` holds a retained code object.
        let code = unsafe { CFRetained::from_raw(NonNull::new(code)?) };
        let mut on_disk = ptr::null();
        // SAFETY: `on_disk` is valid to write.
        let read =
            unsafe { code.copy_static_code(SecCSFlags::DefaultFlags, NonNull::from(&mut on_disk)) };
        if read != errSecSuccess {
            return None;
        }
        // SAFETY: the call succeeded, so `on_disk` holds a retained code object.
        let on_disk = unsafe { CFRetained::from_raw(NonNull::new(on_disk.cast_mut())?) };
        let mut information = ptr::null();
        // SAFETY: `information` is valid to write.
        let described = unsafe {
            SecCode::copy_signing_information(
                &on_disk,
                SecCSFlags(kSecCSSigningInformation),
                NonNull::from(&mut information),
            )
        };
        if described != errSecSuccess {
            return None;
        }
        // SAFETY: the call succeeded, so `information` holds a retained dictionary.
        let information: CFRetained<CFDictionary> =
            unsafe { CFRetained::from_raw(NonNull::new(information.cast_mut())?) };
        // SAFETY: signing information maps strings to CF objects, and the key is static.
        let team = unsafe {
            information
                .cast_unchecked::<CFString, CFType>()
                .get(kSecCodeInfoTeamIdentifier)
        }
        .and_then(|team| team.downcast::<CFString>().ok())
        .map(|team| team.to_string());
        // SAFETY: `code` is a valid code object.
        let valid = unsafe { code.check_validity(SecCSFlags::DefaultFlags, None) };
        (valid == errSecSuccess).then(|| team.map_or(Self::NoTeam, Self::Team))
    }

    pub(crate) fn trusts(&self, peer: &AuditToken) -> bool {
        match self {
            Self::Team(team) => signed_by(team, peer),
            // A build without a team shares no macOS permissions with a released helper.
            Self::NoTeam => true,
        }
    }
}

fn signed_by(team: &str, peer: &AuditToken) -> bool {
    let text = CFString::from_str(&format!(
        "anchor apple generic and certificate leaf[subject.OU] = \"{team}\""
    ));
    let mut requirement = ptr::null_mut();
    // SAFETY: `requirement` is valid to write.
    let made = unsafe {
        SecRequirement::create_with_string(
            &text,
            SecCSFlags::DefaultFlags,
            NonNull::from(&mut requirement),
        )
    };
    let Some(requirement) = NonNull::new(requirement).filter(|_| made == errSecSuccess) else {
        return false;
    };
    // SAFETY: the call succeeded, so `requirement` is retained.
    let requirement = unsafe { CFRetained::from_raw(requirement) };
    let bytes: Vec<u8> = peer.0.iter().flat_map(|word| word.to_ne_bytes()).collect();
    let token = CFData::from_bytes(&bytes);
    // SAFETY: `kSecGuestAttributeAudit` is a static Security framework constant.
    let key = unsafe { kSecGuestAttributeAudit };
    let attributes = CFDictionary::<CFString, CFData>::from_slices(&[key], &[&*token]);
    let mut code = ptr::null_mut();
    // SAFETY: the attributes map the audit key to a token, and `code` is valid to write.
    let found = unsafe {
        SecCode::copy_guest_with_attributes(
            None,
            Some(attributes.as_opaque()),
            SecCSFlags::DefaultFlags,
            NonNull::from(&mut code),
        )
    };
    let Some(code) = NonNull::new(code).filter(|_| found == errSecSuccess) else {
        return false;
    };
    // SAFETY: the call succeeded, so `code` is retained.
    let code = unsafe { CFRetained::from_raw(code) };
    // SAFETY: `code` and `requirement` are valid objects.
    unsafe { code.check_validity(SecCSFlags::DefaultFlags, Some(&requirement)) == errSecSuccess }
}
