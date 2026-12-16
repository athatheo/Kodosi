mod listen;
mod speak;

use std::{fmt, sync::Arc, time::Duration};

use futures_util::{SinkExt as _, StreamExt as _};
use serde::{Deserialize, Serialize};
use tokio_tungstenite::{
    Connector, MaybeTlsStream, WebSocketStream,
    tungstenite::{
        Message,
        client::IntoClientRequest as _,
        http::HeaderValue,
        protocol::{CloseFrame, WebSocketConfig, frame::coding::CloseCode},
    },
};
use zeroize::Zeroize as _;

use crate::{
    Error, Result,
    protocol::{ListenSide, ListenWord},
    text::Text,
};

pub(crate) use listen::{Input, Recognition, Transcript, hints, listen};
pub(crate) use speak::{Synthesis, speak};

const CONNECT: Duration = Duration::from_secs(8);
#[cfg(feature = "talk")]
pub(crate) const ENDPOINT_DELAY: Duration = Duration::from_millis(1500);
const STT: &str = "stt-rt-v6";
const TTS: &str = "tts-rt-v2";
const MAX_RESPONSE: usize = 1024 * 1024;
type Socket = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum Emotion {
    Warm,
    Excited,
    Reassuringly,
    Serious,
    Curious,
    Chuckles,
}

impl Emotion {
    pub(crate) const fn tag(self) -> &'static str {
        match self {
            Self::Warm => "[warm]",
            Self::Excited => "[excited]",
            Self::Reassuringly => "[reassuringly]",
            Self::Serious => "[serious]",
            Self::Curious => "[curious]",
            Self::Chuckles => "[chuckles]",
        }
    }
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum Region {
    #[default]
    Us,
    Eu,
    Jp,
    In,
}

impl Region {
    fn domain(self) -> &'static str {
        match self {
            Self::Us => "soniox.com",
            Self::Eu => "eu.soniox.com",
            Self::Jp => "jp.soniox.com",
            Self::In => "in.soniox.com",
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct ProjectKey(pub(crate) String);

impl fmt::Debug for ProjectKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[redacted]")
    }
}

impl Drop for ProjectKey {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Settings {
    pub(crate) enabled: bool,
    pub(crate) key: Option<ProjectKey>,
    pub(crate) region: Region,
    pub(crate) voice: String,
}

impl Settings {
    pub(crate) fn validate(&self) -> Result<()> {
        if self.key.as_ref().is_some_and(|key| {
            !(12..=250).contains(&key.0.len())
                || !key.0.bytes().all(|b| b.is_ascii_graphic())
                || key.0.starts_with("snx_org_")
                || key.0.starts_with("snx_temp_")
                || key.0.starts_with("temp:")
        }) || (self.enabled && self.key.is_none())
        {
            return Err(invalid_key());
        }
        if self.voice.chars().count() > 50 || self.voice.chars().any(char::is_control) {
            return Err(invalid_voice());
        }
        Ok(())
    }

    pub(crate) fn client(&self, tls: Arc<rustls::ClientConfig>) -> Result<Client> {
        if !self.enabled {
            return Err(Error::Stale);
        }
        self.validate()?;
        let key = self.key.as_ref().ok_or_else(invalid_key)?;
        let mut bearer =
            HeaderValue::from_str(&format!("Bearer {}", key.0)).map_err(|_| invalid_key())?;
        bearer.set_sensitive(true);
        Ok(Client {
            bearer,
            tls,
            domain: self.region.domain(),
            voice: if self.voice.is_empty() {
                "Emma".into()
            } else {
                self.voice.clone()
            },
        })
    }
}

#[derive(Clone)]
pub(crate) struct Client {
    bearer: HeaderValue,
    tls: Arc<rustls::ClientConfig>,
    domain: &'static str,
    voice: String,
}

impl Client {
    fn stt_url(&self) -> String {
        format!("wss://stt-rt.{}/transcribe-websocket", self.domain)
    }

    fn tts_url(&self) -> String {
        format!("wss://tts-rt.{}/tts-websocket", self.domain)
    }

    pub(crate) async fn check(&self) -> Result<()> {
        #[derive(Deserialize)]
        struct Models {
            models: Vec<Model>,
        }
        #[derive(Deserialize)]
        struct Model {
            id: String,
            #[serde(default)]
            voices: Vec<Voice>,
        }
        #[derive(Deserialize)]
        struct Voice {
            id: String,
        }

        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(CONNECT)
            .build()
            .map_err(|_| unavailable())?;
        let fetch = |resource: &'static str| {
            let request = http
                .get(format!("https://api.{}/v1/{resource}", self.domain))
                .header("Authorization", self.bearer.clone());
            async move {
                let mut response = request.send().await.map_err(|_| unavailable())?;
                if !response.status().is_success() {
                    return Err(failure(response.status().as_u16(), ""));
                }
                let mut bytes = Vec::new();
                while let Some(chunk) = response.chunk().await.map_err(|_| unavailable())? {
                    if bytes.len() + chunk.len() > MAX_RESPONSE {
                        return Err(unavailable());
                    }
                    bytes.extend_from_slice(&chunk);
                }
                serde_json::from_slice::<Models>(&bytes).map_err(|_| unavailable())
            }
        };
        let (words, voices, (), ()) = tokio::try_join!(
            fetch("models"),
            fetch("tts-models"),
            self.check_connection(true),
            self.check_connection(false)
        )?;
        if !words.models.iter().any(|m| m.id == STT)
            || !voices
                .models
                .iter()
                .any(|m| m.id == TTS && m.voices.iter().any(|v| v.id == self.voice))
        {
            return Err(invalid_voice());
        }
        Ok(())
    }

    // Model listing and each speech endpoint have independent permissions. A successful
    // upgrade alone isn't authentication: Soniox returns errors in the first data frame.
    async fn check_connection(&self, transcription: bool) -> Result<()> {
        let url = if transcription {
            self.stt_url()
        } else {
            self.tts_url()
        };
        let mut socket = self.connect(&url).await?;
        let check = async {
            let ping = if transcription {
                Message::text(r#"{"type":"ping","id":1}"#)
            } else {
                Message::Ping(Default::default())
            };
            socket.send(ping).await.map_err(|_| unavailable())?;
            loop {
                match socket.next().await {
                    Some(Ok(Message::Pong(_))) if !transcription => return Ok(()),
                    Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
                    Some(Ok(Message::Text(text))) => {
                        let reply: serde_json::Value =
                            serde_json::from_str(&text).map_err(|_| unavailable())?;
                        if transcription && reply["type"] == "pong" && reply["id"] == 1 {
                            return Ok(());
                        }
                        let code = reply["error_code"]
                            .as_u64()
                            .and_then(|v| u16::try_from(v).ok())
                            .unwrap_or_default();
                        return Err(failure(
                            code,
                            reply["error_type"].as_str().unwrap_or_default(),
                        ));
                    }
                    _ => return Err(unavailable()),
                }
            }
        };
        let result = tokio::time::timeout(CONNECT, check)
            .await
            .map_err(|_| unavailable());
        close(&mut socket).await;
        result?
    }

    async fn connect(&self, url: &str) -> Result<Socket> {
        let mut request = url.into_client_request().map_err(|_| unavailable())?;
        request
            .headers_mut()
            .insert("Authorization", self.bearer.clone());
        let config = WebSocketConfig::default()
            .max_message_size(Some(MAX_RESPONSE))
            .max_frame_size(Some(MAX_RESPONSE));
        let (socket, _) = tokio::time::timeout(
            CONNECT,
            tokio_tungstenite::connect_async_tls_with_config(
                request,
                Some(config),
                true,
                Some(Connector::Rustls(self.tls.clone())),
            ),
        )
        .await
        .map_err(|_| unavailable())?
        .map_err(|_| unavailable())?;
        Ok(socket)
    }
}

async fn close(socket: &mut Socket) {
    let frame = CloseFrame {
        code: CloseCode::Normal,
        reason: Default::default(),
    };
    drop(tokio::time::timeout(Duration::from_millis(350), socket.close(Some(frame))).await);
}

pub(crate) fn unavailable() -> Error {
    Error::Text(text!(
        "Soniox could not finish. Check your connection or use on-device speech."
    ))
}

pub(crate) fn invalid_key() -> Error {
    Error::Text(text!("Check your Soniox project key and region."))
}

fn invalid_voice() -> Error {
    Error::Text(text!("Check the voice name and speech models in Soniox."))
}

fn failure(code: u16, kind: &str) -> Error {
    match (code, kind) {
        (_, "model_not_available") => invalid_voice(),
        (401, _) | (_, "unauthenticated") => invalid_key(),
        (402, _) => Error::Text(text!("Check your Soniox balance and spending limit.")),
        (403, _) | (_, "permission_denied") => {
            Error::Text(text!("Check your Soniox region and API key permissions."))
        }
        (429, _) | (_, "max_concurrent_streams_reached") => {
            Error::Text(text!("Soniox is at its usage limit. Try again later."))
        }
        _ => unavailable(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum Source {
    Dictation {
        languages: Vec<String>,
    },
    Meeting {
        call: String,
        side: ListenSide,
        languages: Vec<String>,
    },
    Read {
        text: String,
        language: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum Feed {
    Audio { data: String },
    Flush,
    Finish,
    Cancel,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum Frame {
    Words {
        text: String,
        settled: bool,
        start: u32,
        end: u32,
        language: String,
    },
    Heard {
        words: Vec<ListenWord>,
        until: u32,
    },
    Audio {
        data: String,
    },
    Closed {
        problem: Option<Text>,
    },
}

pub(crate) const fn cjk(letter: char) -> Option<&'static str> {
    match letter {
        '\u{3041}'..='\u{3096}' | '\u{30a1}'..='\u{30fa}' | '\u{ff66}'..='\u{ff9d}' => Some("ja"),
        '\u{1100}'..='\u{11ff}' | '\u{ac00}'..='\u{d7a3}' => Some("ko"),
        '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{2fa1f}' => Some("zh"),
        _ => None,
    }
}

fn language<'a>(text: &str, hint: &'a str) -> &'a str {
    const GREEK: usize = 0;
    const CJK: usize = 1;
    const OTHER: usize = 2;
    let hint = if hint.is_empty() { "en" } else { hint };
    let mut east_asian = if matches!(hint, "ja" | "ko") {
        hint
    } else {
        "zh"
    };

    // Soniox uses the primary language for accent. Count words, not the letters
    // in a product name. Han characters need no spaces between them.
    let mut votes = [0usize; 3];
    let mut first = None;
    let mut previous = None;
    for letter in text.chars() {
        let script = match letter {
            '\u{0300}'..='\u{036f}' => continue,
            c if !c.is_alphabetic() => {
                previous = None;
                continue;
            }
            '\u{0370}'..='\u{03ff}' | '\u{1f00}'..='\u{1fff}' => GREEK,
            _ => match cjk(letter) {
                Some("zh") => CJK,
                Some(language) => {
                    east_asian = language;
                    CJK
                }
                None => OTHER,
            },
        };
        first.get_or_insert(script);
        if script == CJK || previous != Some(script) {
            votes[script] += 1;
        }
        previous = Some(script);
    }
    let Some(mut primary) = first else {
        return hint;
    };
    // A matching hint helps on short phrases. Break ties with the opening script.
    match hint {
        "el" if votes[GREEK] > 0 => votes[GREEK] += 1,
        "zh" | "ja" | "ko" if votes[CJK] > 0 => votes[CJK] += 1,
        _ => {}
    }
    for (script, count) in votes.iter().enumerate() {
        if *count > votes[primary] {
            primary = script;
        }
    }
    match primary {
        GREEK => "el",
        CJK => east_asian,
        _ if matches!(hint, "el" | "zh" | "ja" | "ko") => "en",
        _ => hint,
    }
}
