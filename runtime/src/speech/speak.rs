use std::{borrow::Cow, time::Duration};

use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use bytes::Bytes;
use futures_util::{SinkExt as _, StreamExt as _};
use serde::Deserialize;
use serde_json::json;
use tokio::{
    sync::mpsc,
    time::{Instant, sleep_until, timeout},
};
use tokio_tungstenite::tungstenite::Message;
use uuid::Uuid;

use super::{Client, Emotion, Result, Socket, TTS, failure, language, unavailable};

const BYTES_PER_SECOND: usize = 24_000 * 2;
const PACKET: usize = BYTES_PER_SECOND * 80 / 1000;
const MAX_AUDIO: usize = 120 * BYTES_PER_SECOND;
const MAX_PACKETS: usize = MAX_AUDIO / PACKET * 4;
const MAX_ALIGNMENT: usize = 16 * 1024;
const PLAYBACK_LEAD: Duration = Duration::from_millis(650);

#[derive(Default, Deserialize)]
#[serde(default)]
struct Reply {
    error_code: Option<u16>,
    error_type: String,
    stream_id: String,
    audio: Option<String>,
    audio_end: bool,
    terminated: bool,
    timestamps: Option<Alignment>,
}

#[derive(Deserialize)]
struct Alignment {
    characters: Vec<String>,
    character_start_times_seconds: Vec<f64>,
}

struct Packet {
    audio: Bytes,
    spoken: String,
}

pub(crate) struct Synthesis {
    client: Client,
    socket: Socket,
    disconnected: bool,
    active: Option<String>,
    cancelled: Option<String>,
    play_until: Instant,
}

impl Synthesis {
    pub(crate) async fn connect(client: &Client) -> Result<Self> {
        Ok(Self {
            client: client.clone(),
            socket: client.connect(&client.tts_url()).await?,
            disconnected: false,
            active: None,
            cancelled: None,
            play_until: Instant::now(),
        })
    }

    pub(crate) const fn disconnected(&self) -> bool {
        self.disconnected
    }

    fn lost_connection(&mut self) -> crate::Error {
        self.disconnected = true;
        unavailable()
    }

    async fn reconnect(&mut self) -> Result<()> {
        self.socket = self.client.connect(&self.client.tts_url()).await?;
        self.active = None;
        self.cancelled = None;
        self.disconnected = false;
        Ok(())
    }

    pub(crate) async fn idle(&mut self) -> bool {
        if self.disconnected() {
            return false;
        }
        match timeout(Duration::from_secs(24), self.reply()).await {
            Err(_) => self.send(json!({"keep_alive":true})).await.is_ok(),
            _ => false,
        }
    }

    async fn send(&mut self, value: serde_json::Value) -> Result<()> {
        timeout(
            Duration::from_secs(5),
            self.socket.send(Message::text(value.to_string())),
        )
        .await
        .map_err(|_| self.lost_connection())?
        .map_err(|_| self.lost_connection())
    }

    async fn reply(&mut self) -> Result<Reply> {
        loop {
            let text = match self.socket.next().await {
                Some(Ok(Message::Text(text))) => text,
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
                _ => return Err(self.lost_connection()),
            };
            let reply: Reply = serde_json::from_str(&text).map_err(|_| unavailable())?;
            // A cancel and the server's terminal frame can cross on the wire.
            if self.cancelled.as_ref() == Some(&reply.stream_id)
                && reply.error_type == "invalid_stream_state"
            {
                self.cancelled = None;
                continue;
            }
            return Ok(reply);
        }
    }

    pub(crate) async fn cancel(&mut self) -> Result<()> {
        self.play_until = Instant::now();
        if self.disconnected {
            return Err(unavailable());
        }
        let Some(id) = self.active.take() else {
            return Ok(());
        };
        timeout(Duration::from_secs(1), async {
            self.send(json!({"stream_id":id,"cancel":true})).await?;
            loop {
                let reply = self.reply().await?;
                if reply.stream_id != id {
                    return Err(unavailable());
                }
                if reply.terminated {
                    self.cancelled = Some(id);
                    return Ok(());
                }
            }
        })
        .await
        .map_err(|_| unavailable())?
    }

    pub(crate) async fn close(&mut self) {
        drop(self.cancel().await);
        super::close(&mut self.socket).await;
    }

    async fn passage(
        &mut self,
        text: &str,
        language: &str,
        timed: bool,
        play: &mut impl FnMut(&[u8], String) -> Result<()>,
    ) -> Result<()> {
        let id = Uuid::now_v7().to_string();
        let start = json!({"stream_id":id,"model":TTS,"voice":self.client.voice,"language":language,
            "audio_format":"pcm_s16le","sample_rate":24000,"return_timestamps":timed});
        self.active = Some(id.clone());
        self.socket
            .feed(Message::text(start.to_string()))
            .await
            .map_err(|_| self.lost_connection())?;
        self.send(json!({"stream_id":id,"text":text,"text_end":true}))
            .await?;

        // Drain the socket through termination even when playback is much slower than generation.
        // Bound one passage by PCM bytes, alignment bytes and packet count, not playback speed.
        let (send, mut packets) = mpsc::channel::<Packet>(MAX_PACKETS);
        let drained = tokio::sync::Notify::new();
        let mut until = self.play_until;
        let playback = async {
            while let Some(packet) = packets.recv().await {
                let now = Instant::now();
                until = until.max(now);
                if until > now + PLAYBACK_LEAD {
                    sleep_until(until - PLAYBACK_LEAD).await;
                }
                play(&packet.audio, packet.spoken)?;
                until +=
                    Duration::from_secs_f64(packet.audio.len() as f64 / BYTES_PER_SECOND as f64);
            }
            drained.notify_one();
            Ok::<_, crate::Error>(())
        };
        let incoming = async {
            self.receive(&id, send).await?;
            loop {
                tokio::select! {
                    () = drained.notified() => break,
                    open = self.idle() => if !open {
                        self.disconnected = true;
                        break;
                    },
                }
            }
            Ok(())
        };
        tokio::try_join!(incoming, playback)?;
        self.play_until = until;
        Ok(())
    }

    async fn receive(&mut self, id: &str, send: mpsc::Sender<Packet>) -> Result<()> {
        let mut ended = false;
        let mut total = 0usize;
        let mut aligned = 0usize;
        let mut problem = None;
        loop {
            let wait = if problem.is_some() { 1 } else { 10 };
            let reply = match timeout(Duration::from_secs(wait), self.reply()).await {
                Ok(Ok(reply)) => reply,
                failed => {
                    if let Some(error) = problem {
                        // A missing terminal frame after a refusal must not turn it into a retry.
                        self.disconnected = false;
                        self.active = None;
                        return Err(error);
                    }
                    return Err(match failed {
                        Ok(Err(error)) => error,
                        _ => self.lost_connection(),
                    });
                }
            };
            if let Some(code) = reply.error_code {
                let error = failure(code, &reply.error_type);
                if reply.stream_id.is_empty() {
                    return Err(error);
                }
                problem = Some(error);
            }
            if reply.stream_id != id {
                return Err(unavailable());
            }
            if let Some(encoded) = reply.audio.filter(|a| !a.is_empty()) {
                let audio = Bytes::from(BASE64.decode(encoded).map_err(|_| unavailable())?);
                if let Some(times) = &reply.timestamps {
                    aligned += times.characters.iter().map(String::len).sum::<usize>();
                }
                if ended
                    || problem.is_some()
                    || audio.len() % 2 != 0
                    || total + audio.len() > MAX_AUDIO
                    || aligned > MAX_ALIGNMENT
                {
                    return Err(unavailable());
                }
                total = enqueue(audio, total, reply.timestamps, &send)?;
            }
            ended |= reply.audio_end;
            if reply.terminated {
                self.active = None;
                if let Some(error) = problem {
                    return Err(error);
                }
                return if ended && total > 0 {
                    Ok(())
                } else {
                    Err(unavailable())
                };
            }
        }
    }
}

fn enqueue(
    audio: Bytes,
    mut total: usize,
    timestamps: Option<Alignment>,
    send: &mpsc::Sender<Packet>,
) -> Result<usize> {
    let mut character = 0;
    if timestamps
        .as_ref()
        .is_some_and(|t| t.characters.len() != t.character_start_times_seconds.len())
    {
        return Err(unavailable());
    }
    for offset in (0..audio.len()).step_by(PACKET) {
        let end = (offset + PACKET).min(audio.len());
        total += end - offset;
        let mut spoken = String::new();
        if let Some(times) = &timestamps {
            let through = total as f64 / BYTES_PER_SECOND as f64;
            while let Some(&start) = times.character_start_times_seconds.get(character) {
                if start > through && end < audio.len() {
                    break;
                }
                spoken.push_str(&times.characters[character]);
                character += 1;
            }
        }
        send.try_send(Packet {
            audio: audio.slice(offset..end),
            spoken,
        })
        .map_err(|_| unavailable())?;
    }
    Ok(total)
}

fn passage(text: &str, limit: usize) -> (&str, &str) {
    let mut split = 0;
    for (n, (at, c)) in text.char_indices().enumerate() {
        if n == limit {
            return text.split_at(if split == 0 { at } else { split });
        }
        if c.is_whitespace() || matches!(c, '。' | '？' | '！' | '，') {
            split = at + c.len_utf8();
        }
    }
    (text, "")
}

fn passages<'a>(
    text: &'a str,
    fallback: &'a str,
    emotion: Option<Emotion>,
) -> impl Iterator<Item = (&'a str, Cow<'a, str>)> {
    let mut rest = text.trim();
    let language = language(rest, fallback);
    let mut tag = emotion.map(Emotion::tag);
    std::iter::from_fn(move || {
        while !rest.is_empty() {
            let (next, more) = passage(rest, 240 - tag.map_or(0, |tag| tag.len() + 1));
            rest = more.trim_start();
            // Only a typed cue may introduce Soniox markup, never the words being read.
            let mut words = Cow::Borrowed(next);
            if next.contains(['[', ']']) {
                words = Cow::Owned(next.replace(['[', ']'], ""));
                if words.trim().is_empty() {
                    continue;
                }
            }
            if let Some(tag) = tag.take() {
                words = Cow::Owned(format!("{tag} {words}"));
            }
            return Some((language, words));
        }
        None
    })
}

// Alignment may echo the cue, even split across audio packets. Recognition needs only words.
fn remove_cue(spoken: &mut String, cue: &mut &str) {
    if cue.is_empty() {
        return;
    }
    if let Some(rest) = cue.strip_prefix(spoken.as_str()) {
        *cue = rest;
        spoken.clear();
    } else {
        if spoken.starts_with(*cue) {
            spoken.drain(..cue.len());
        }
        *cue = "";
    }
}

pub(crate) async fn speak(
    voice: &mut Synthesis,
    text: &str,
    fallback: &str,
    timed: bool,
    emotion: Option<Emotion>,
    mut play: impl FnMut(&[u8], String) -> Result<()>,
) -> Result<()> {
    let mut cue = emotion.map_or("", Emotion::tag);
    for (language, words) in passages(text, fallback, emotion) {
        let mut retried = false;
        loop {
            if voice.disconnected() {
                voice.reconnect().await?;
            }
            let mut started = false;
            let result = voice
                .passage(&words, language, timed, &mut |audio, mut spoken| {
                    started = true;
                    remove_cue(&mut spoken, &mut cue);
                    play(audio, spoken)
                })
                .await;
            // TTS has no resume offset. Never replay sound the person may have heard.
            if result.is_err() && voice.disconnected() && !started && !retried {
                retried = true;
                continue;
            }
            result?;
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_voice_cue_goes_only_to_the_first_tts_passage_not_the_accent_or_recognizer() {
        for (text, expected) in [("Ναι.", "el"), ("好。", "zh")] {
            let (accent, line) = passages(text, "en", Some(Emotion::Warm)).next().unwrap();
            assert_eq!(accent, expected);
            assert_eq!(line, format!("[warm] {text}"));
        }
        let (_, literal) = passages("Read [shouting] and [warm].", "en", None)
            .next()
            .unwrap();
        assert_eq!(literal, "Read shouting and warm.");
        let long = "开".repeat(500);
        let mut phrases = passages(&long, "en", Some(Emotion::Reassuringly));
        let (_, first) = phrases.next().unwrap();
        assert_eq!(first.chars().count(), 240);
        let mut spoken = first.strip_prefix("[reassuringly] ").unwrap().to_owned();
        for (accent, rest) in phrases {
            assert_eq!(accent, "zh");
            spoken.push_str(&rest);
        }
        assert_eq!(spoken, long);
        for parts in [["[war", "", "m] Ναι."], ["", "Ν", "αι."]] {
            let mut cue = Emotion::Warm.tag();
            let mut echo = String::new();
            for part in parts {
                let mut part = part.to_owned();
                remove_cue(&mut part, &mut cue);
                echo.push_str(&part);
            }
            assert_eq!(echo.trim(), "Ναι.");
        }
    }

    #[test]
    fn mixed_text_keeps_the_primary_delivery_language_not_the_longest_name() {
        for (text, hint, expected) in [
            ("Άνοιξε το GitHub Copilot.", "en", "el"),
            ("打开 GitHub Copilot。", "en", "zh"),
            ("Το Kodosi;", "hr", "el"),
            ("用 Kodosi。", "hr", "zh"),
            ("Άνοιξε GitHub Copilot.", "el", "el"),
            ("Say 你好 in Mandarin.", "en", "en"),
            ("Open the Ελληνικά folder.", "en", "en"),
            ("Open GitHub Copilot.", "zh", "en"),
            ("日本語の設定を開く。", "ja", "ja"),
            ("日本語の設定を GitHub Copilot で開く。", "en", "ja"),
            ("設定を開く。", "zh", "ja"),
            ("GitHub 설정을 확인해요.", "en", "ko"),
        ] {
            assert_eq!(language(text, hint), expected, "{text}");
        }
    }

    #[tokio::test]
    async fn agent_context_follows_character_starts_across_audio_only_frames() {
        let (tx, mut rx) = mpsc::channel(4);
        let first = Bytes::from(vec![0; PACKET]);
        let sent = enqueue(first, 0, None, &tx).unwrap();
        let timing = Alignment {
            characters: vec!["Ν".into(), "αι".into(), " ".into(), "好".into()],
            character_start_times_seconds: vec![0.08, 0.11, 0.12, 0.21],
        };
        let second = Bytes::from(vec![1; 2 * PACKET]);
        enqueue(second.clone(), sent, Some(timing), &tx).unwrap();
        drop(tx);
        assert!(rx.recv().await.unwrap().spoken.is_empty());
        let mut pcm = Vec::new();
        let mut words = Vec::new();
        while let Some(packet) = rx.recv().await {
            pcm.extend_from_slice(&packet.audio);
            words.push(packet.spoken);
        }
        assert_eq!(pcm, second);
        assert_eq!(words, ["Ναι ", "好"]);
    }
}
