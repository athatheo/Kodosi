use std::ptr;

use objc2_core_foundation::{CFBoolean, CFData, CFDictionary, CFRetained, CFString, CFType};
use objc2_security::{
    SecCopyErrorMessageString, SecItemAdd, SecItemCopyMatching, SecItemDelete, errSecDuplicateItem,
    errSecItemNotFound, errSecSuccess, kSecAttrAccessGroup, kSecAttrAccessible,
    kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly, kSecAttrAccount, kSecAttrService,
    kSecAttrSynchronizable, kSecClass, kSecClassGenericPassword, kSecMatchLimit, kSecMatchLimitOne,
    kSecUseDataProtectionKeychain, kSecValueData,
};

const SERVICE: &str = "allowed account";

pub(super) struct Answers {
    group: CFRetained<CFString>,
    service: CFRetained<CFString>,
}

impl Answers {
    pub(super) fn new(group: &str) -> Self {
        Self {
            group: CFString::from_str(group),
            service: CFString::from_str(SERVICE),
        }
    }

    pub(super) fn known(&self, key: &str) -> bool {
        let account = CFString::from_str(key);
        // SAFETY: the Security framework's key and value constants live for the whole program.
        let limit: [(&CFString, &CFType); 2] = unsafe {
            [
                (kSecAttrAccount, &account),
                (kSecMatchLimit, kSecMatchLimitOne),
            ]
        };
        let query = self.query(&limit);
        // SAFETY: each keychain key maps to a value of its type, and the result pointer is null.
        unsafe { SecItemCopyMatching(query.as_opaque(), ptr::null_mut()) == errSecSuccess }
    }

    pub(super) fn keep(&self, key: &str) -> Result<(), String> {
        let account = CFString::from_str(key);
        let nothing = CFData::from_bytes(&[]);
        // SAFETY: the Security framework's key and value constants live for the whole program.
        let item: [(&CFString, &CFType); 4] = unsafe {
            [
                (kSecAttrAccount, &account),
                (
                    kSecAttrAccessible,
                    kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
                ),
                (kSecAttrSynchronizable, CFBoolean::new(false)),
                (kSecValueData, &nothing),
            ]
        };
        let item = self.query(&item);
        // SAFETY: each keychain key maps to a value of its type, and the result pointer is null.
        let status = unsafe { SecItemAdd(item.as_opaque(), ptr::null_mut()) };
        (status == errSecSuccess || status == errSecDuplicateItem)
            .ok_or_else(|| refused("kept no answer", status))
    }

    pub(super) fn forget(&self) -> Result<(), String> {
        let query = self.query(&[]);
        // SAFETY: each keychain key maps to a value of its type.
        let status = unsafe { SecItemDelete(query.as_opaque()) };
        (status == errSecSuccess || status == errSecItemNotFound)
            .ok_or_else(|| refused("forgot no answer", status))
    }

    fn query(&self, more: &[(&CFString, &CFType)]) -> CFRetained<CFDictionary<CFString, CFType>> {
        // SAFETY: the Security framework's key and value constants live for the whole program.
        let mut pairs: Vec<(&CFString, &CFType)> = unsafe {
            vec![
                (kSecClass, kSecClassGenericPassword),
                (kSecUseDataProtectionKeychain, CFBoolean::new(true)),
                (kSecAttrAccessGroup, &self.group),
                (kSecAttrService, &self.service),
            ]
        };
        pairs.extend_from_slice(more);
        let (keys, values): (Vec<_>, Vec<_>) = pairs.into_iter().unzip();
        CFDictionary::from_slices(&keys, &values)
    }
}

fn refused(what: &str, status: i32) -> String {
    // SAFETY: the reserved argument is null.
    let message = unsafe { SecCopyErrorMessageString(status, ptr::null_mut()) }
        .map_or_else(String::new, |message| message.to_string());
    format!("Kodosi Screen {what}: the keychain answered {status}, {message}")
}
