use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Codec {
    H264,
    Hevc,
}

impl Codec {
    pub fn decoded_by(self, decoders: &[Decoder]) -> bool {
        self == Self::H264 || decoders.iter().any(|decoder| decoder.codec == self)
    }

    pub const fn wire(self) -> u8 {
        match self {
            Self::H264 => 0,
            Self::Hevc => 1,
        }
    }

    pub const fn from_wire(byte: u8) -> Option<Self> {
        match byte {
            0 => Some(Self::H264),
            1 => Some(Self::Hevc),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Decoder {
    pub codec: Codec,
    #[serde(default)]
    pub hardware: bool,
    #[serde(default)]
    pub detail: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Format {
    pub codec: Codec,
    pub anchors: bool,
    pub detail: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    pub format: Format,
    pub bitrate: u32,
    pub pace: crate::Pace,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EncoderCommand {
    Keyframe,
    Recover(Vec<u64>),
    Held(Vec<u64>),
    Bitrate(u32),
    Pace(crate::Pace),
    Format(Format),
}

impl Default for Format {
    fn default() -> Self {
        Self {
            codec: Codec::H264,
            anchors: false,
            detail: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Viewing<'a> {
    pub decoders: &'a [Decoder],
    pub anchors: bool,
}

pub fn choose<'a>(encodable: &[Codec], viewers: impl IntoIterator<Item = Viewing<'a>>) -> Format {
    let mut hevc = encodable.contains(&Codec::Hevc);
    let mut anchors = true;
    let mut detail = false;
    for viewing in viewers {
        detail |= viewing.decoders.iter().any(|decoder| decoder.detail);
        hevc &= viewing
            .decoders
            .iter()
            .any(|decoder| decoder.codec == Codec::Hevc && decoder.hardware);
        anchors &= viewing.anchors;
    }
    Format {
        codec: if hevc { Codec::Hevc } else { Codec::H264 },
        anchors: hevc && anchors,
        detail,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const H264: Decoder = Decoder {
        codec: Codec::H264,
        hardware: true,
        detail: false,
    };
    const HEVC: Decoder = Decoder {
        codec: Codec::Hevc,
        hardware: true,
        detail: false,
    };
    const SOFTWARE_HEVC: Decoder = Decoder {
        codec: Codec::Hevc,
        hardware: false,
        detail: false,
    };

    fn viewing(decoders: &[Decoder], anchors: bool) -> Viewing<'_> {
        Viewing { decoders, anchors }
    }

    #[test]
    fn anchors_require_hardware_hevc_and_recovery_support_from_every_viewer() {
        let both = [Codec::H264, Codec::Hevc];
        let first = viewing(&[HEVC], true);
        let together = |other| choose(&both, [first, other]);
        assert!(together(viewing(&[H264, HEVC], true)).anchors);
        assert_eq!(
            together(viewing(&[HEVC], false)),
            Format {
                codec: Codec::Hevc,
                anchors: false,
                detail: false,
            }
        );
        assert_eq!(together(viewing(&[SOFTWARE_HEVC], true)), Format::default());
        assert_eq!(choose(&[Codec::H264], [first]), Format::default());
    }

    #[test]
    fn hevc_streams_only_when_the_source_encodes_it_and_every_viewer_decodes_it_in_hardware() {
        let both = [Codec::H264, Codec::Hevc];
        let apple = [H264, HEVC];
        let qt = [H264];
        let slow = [H264, SOFTWARE_HEVC];
        assert_eq!(choose(&both, [viewing(&apple, true)]).codec, Codec::Hevc);
        assert_eq!(
            choose(&both, [viewing(&apple, true), viewing(&qt, false)]).codec,
            Codec::H264
        );
        assert_eq!(choose(&both, [viewing(&slow, false)]).codec, Codec::H264);
        assert_eq!(
            choose(&[Codec::H264], [viewing(&apple, true)]).codec,
            Codec::H264
        );
    }
}
