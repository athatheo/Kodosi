pub(crate) mod device_cert;
pub(crate) mod friends;
pub(crate) mod keys;
pub(crate) mod link_code;
pub(crate) mod loopback;
pub(crate) mod oidc;
pub(crate) mod pins;
pub(crate) mod qr_code;
pub(crate) mod recovery;
pub(crate) mod signed_device_list;
pub(crate) mod storage;
mod wire_codec;

pub(crate) use wire_codec::{LpWriter, ML_DSA_65_PUBLIC_KEY_LEN};

pub(crate) fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| {
            u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
        })
}
