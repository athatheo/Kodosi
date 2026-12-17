use std::{collections::VecDeque, time::Duration};

use futures_util::{SinkExt as _, StreamExt as _};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::{
    sync::mpsc,
    time::{Instant, sleep_until, timeout, timeout_at},
};
use tokio_tungstenite::tungstenite::Message;
use tokio_util::sync::CancellationToken;

use super::{Client, ListenWord, Result, STT, Socket, close, failure, unavailable};

const IDLE: Duration = Duration::from_secs(20);
const PING: Duration = Duration::from_secs(IDLE.as_secs() / 4);
const MAX_BACKLOG: usize = 16_000 * 2 * 22 + 64 * 1024;
const MAX_WORDS: usize = 64 * 1024;

pub(crate) enum Input {
    Audio(Vec<u8>),
    #[cfg(feature = "talk")]
    Agent {
        text: String,
        end: bool,
    },
    Flush,
    Finish,
}

#[derive(Clone, Copy)]
pub(crate) enum Recognition {
    Dictation,
    Meeting {
        speakers: bool,
    },
    #[cfg(feature = "talk")]
    Talk,
}

pub(crate) enum Transcript {
    Phrase {
        text: String,
        settled: bool,
        start: u32,
        end: u32,
        language: String,
    },
    Meeting {
        words: Vec<ListenWord>,
        until: u32,
    },
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Token {
    text: String,
    start_ms: Option<u32>,
    end_ms: Option<u32>,
    is_final: bool,
    speaker: Option<String>,
    language: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Response {
    #[serde(rename = "type")]
    kind: String,
    error_code: Option<u16>,
    error_type: String,
    tokens: Vec<Token>,
    final_audio_proc_ms: u32,
    finished: bool,
    id: Option<u64>,
    seq: Option<u64>,
    reconnect_token: String,
    reconnect_url: String,
    last_request: Option<u64>,
}

pub(crate) fn hints(languages: &[String]) -> Vec<String> {
    const SUPPORTED: &str = "af sq ar az eu be bn bs bg ca zh hr cs da nl en et fi fr gl de el gu he hi hu is id it ja kn kk ko lv lt mk ms ml mr no fa pl pt pa ro ru sr sk sl es su sw sv tl ta te th tr uk ur uz vi cy";
    let mut hints = Vec::new();
    for language in languages.iter().take(10) {
        let code = language
            .split(['-', '_'])
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        if SUPPORTED
            .split_ascii_whitespace()
            .any(|known| known == code)
            && !hints.contains(&code)
        {
            hints.push(code);
        }
    }
    hints
}

impl Recognition {
    fn configuration(self, languages: &[String]) -> Value {
        let mut config = json!({
            "model": STT, "audio_format":"pcm_s16le", "sample_rate":16000, "num_channels":1,
            "enable_language_identification":true, "enable_reconnect":true,
            "context":{"terms":["Kodosi","Dosi"]},
        });
        let hints = hints(languages);
        if !hints.is_empty() {
            config["language_hints"] = json!(hints);
        }
        match self {
            Self::Dictation => {}
            Self::Meeting { speakers } => {
                config["enable_speaker_diarization"] = speakers.into();
            }
            #[cfg(feature = "talk")]
            Self::Talk => {
                config["enable_endpoint_detection"] = true.into();
                config["endpoint_latency_adjustment_level"] = 2.into();
                config["endpoint_sensitivity"] = 0.3.into();
                config["max_endpoint_delay_ms"] = json!(super::ENDPOINT_DELAY.as_millis());
                config["enable_agent_text_input"] = true.into();
            }
        }
        config
    }
}

#[derive(Default)]
struct Words {
    confirmed: String,
    preview: String,
    first: Option<u32>,
    last: u32,
    languages: Vec<(String, usize)>,
    speakers: Vec<String>,
    space: bool,
    until: u32,
}

impl Words {
    fn phrase(
        &mut self,
        settled: bool,
        preview_first: Option<u32>,
        preview_end: u32,
    ) -> Transcript {
        let mut text = self.confirmed.clone();
        text.push_str(&self.preview);
        let detected = self
            .languages
            .iter()
            .max_by_key(|(_, n)| *n)
            .map_or("", |(code, _)| code.as_str());
        let language = if settled && !detected.is_empty() {
            super::language(&text, detected)
        } else {
            detected
        };
        let phrase = Transcript::Phrase {
            text,
            settled,
            start: self.first.or(preview_first).unwrap_or(self.last),
            end: self.last.max(preview_end),
            language: language.to_owned(),
        };
        if settled {
            self.confirmed.clear();
            self.preview.clear();
            self.languages.clear();
            self.first = None;
        }
        phrase
    }

    fn dictation(
        &mut self,
        tokens: Vec<Token>,
        output: &mut impl FnMut(Transcript) -> Result<()>,
    ) -> Result<()> {
        let had_preview = !self.preview.is_empty();
        self.preview.clear();
        let mut changed = had_preview;
        let mut preview_first = None;
        let mut preview_end = 0;
        for token in tokens {
            if matches!(token.text.as_str(), "<end>" | "<fin>") {
                if token.is_final {
                    output(self.phrase(true, None, 0))?;
                    preview_first = None;
                    preview_end = 0;
                    changed = false;
                }
                continue;
            }
            if token.is_final {
                if let Some(start) = token.start_ms {
                    self.first.get_or_insert(start);
                }
                self.last = self.last.max(token.end_ms.unwrap_or_default());
                if let Some(language) = token.language.filter(|s| s.len() == 2) {
                    if let Some((_, count)) =
                        self.languages.iter_mut().find(|(l, _)| l == &language)
                    {
                        *count += token.text.chars().count();
                    } else if self.languages.len() < 64 {
                        self.languages.push((language, token.text.chars().count()));
                    }
                }
                self.confirmed.push_str(&token.text);
            } else {
                if let Some(start) = token.start_ms {
                    preview_first.get_or_insert(start);
                }
                preview_end = preview_end.max(token.end_ms.unwrap_or_default());
                self.preview.push_str(&token.text);
            }
            if self.confirmed.len() + self.preview.len() > MAX_WORDS {
                return Err(unavailable());
            }
            changed = true;
        }
        if changed {
            output(self.phrase(false, preview_first, preview_end))?;
        }
        Ok(())
    }

    fn meeting(
        &mut self,
        response: Response,
        output: &mut impl FnMut(Transcript) -> Result<()>,
    ) -> Result<()> {
        if response.final_audio_proc_ms > crate::protocol::MAX_LISTEN_TIME {
            return Err(unavailable());
        }
        let mut words = Vec::<ListenWord>::new();
        for token in response.tokens.into_iter().filter(|t| t.is_final) {
            if matches!(token.text.as_str(), "<end>" | "<fin>") {
                continue;
            }
            if token.text.trim().is_empty() {
                self.space = true;
                continue;
            }
            let speaker = if let Some(name) = token.speaker {
                if name.len() > 64 {
                    return Err(unavailable());
                }
                match self.speakers.iter().position(|s| s == &name) {
                    Some(n) => Some(n as u8),
                    None if self.speakers.len() < usize::from(u8::MAX) => {
                        self.speakers.push(name);
                        Some((self.speakers.len() - 1) as u8)
                    }
                    None => None,
                }
            } else {
                None
            };
            let start = token.start_ms.unwrap_or(self.last);
            let end = token.end_ms.unwrap_or(start).max(start);
            if start > crate::protocol::MAX_LISTEN_TIME || end > crate::protocol::MAX_LISTEN_TIME {
                return Err(unavailable());
            }
            self.last = self.last.max(end);
            let mut text = token.text;
            if std::mem::take(&mut self.space) && !text.starts_with(char::is_whitespace) {
                text.insert(0, ' ');
            }
            if text.len() > 400 {
                return Err(unavailable());
            }
            if let Some(last) = words.last_mut()
                && last.speaker == speaker
                && !text.starts_with(char::is_whitespace)
                && last.text.len() + text.len() <= 400
                && start.saturating_sub(last.end) < 150
            {
                last.text.push_str(&text);
                last.end = end;
            } else {
                words.push(ListenWord {
                    text,
                    start,
                    end,
                    speaker,
                });
            }
        }
        if !words.is_empty()
            || response.finished
            || response.final_audio_proc_ms >= self.until.saturating_add(500)
        {
            for chunk in words.chunks(400) {
                self.until = self.until.max(chunk.last().map_or(0, |w| w.end));
                output(Transcript::Meeting {
                    words: chunk.to_vec(),
                    until: self.until,
                })?;
            }
            if response.final_audio_proc_ms > self.until {
                self.until = response.final_audio_proc_ms;
                output(Transcript::Meeting {
                    words: vec![],
                    until: self.until,
                })?;
            }
        }
        Ok(())
    }
}

struct Outgoing {
    input: mpsc::Receiver<Input>,
    waiting: VecDeque<Message>,
    bytes: usize,
    confirmed: u64,
    written: u64,
    finishing: bool,
}

impl Outgoing {
    fn new(input: mpsc::Receiver<Input>) -> Self {
        Self {
            input,
            waiting: VecDeque::new(),
            bytes: 0,
            confirmed: 0,
            written: 0,
            finishing: false,
        }
    }

    async fn collect(&mut self) -> Result<()> {
        let message = match self.input.recv().await.ok_or(crate::Error::Stopped)? {
            Input::Audio(data) => Message::binary(data),
            Input::Flush => Message::text(r#"{"type":"finalize"}"#),
            Input::Finish => {
                self.finishing = true;
                Message::text("")
            }
            #[cfg(feature = "talk")]
            Input::Agent { text, end } => Message::text(
                json!({"type":"agent_text","text":text,"end_of_segment":end}).to_string(),
            ),
        };
        if self.bytes + message.len() > MAX_BACKLOG || self.waiting.len() >= 2048 {
            return Err(unavailable());
        }
        self.bytes += message.len();
        self.waiting.push_back(message);
        Ok(())
    }

    // Keep draining the microphone during TLS, stalled writes and network changes.
    async fn during<F: Future>(&mut self, operation: F) -> Result<F::Output> {
        tokio::pin!(operation);
        loop {
            tokio::select! {
                biased;
                result = &mut operation => return Ok(result),
                result = self.collect(), if !self.finishing => result?,
            }
        }
    }

    async fn next(&mut self) -> Result<Message> {
        let index = (self.written - self.confirmed) as usize;
        if index == self.waiting.len() {
            if self.finishing {
                return std::future::pending().await;
            }
            self.collect().await?;
        }
        self.written += 1;
        Ok(self.waiting[index].clone())
    }

    fn finish_sent(&self) -> bool {
        self.finishing && self.written - self.confirmed == self.waiting.len() as u64
    }

    fn acknowledge(&mut self, through: u64) -> Result<()> {
        if !(self.confirmed..=self.written).contains(&through) {
            return Err(unavailable());
        }
        for message in self.waiting.drain(..(through - self.confirmed) as usize) {
            self.bytes -= message.len();
        }
        self.confirmed = through;
        Ok(())
    }

    fn resume(&mut self, through: u64) -> Result<()> {
        self.acknowledge(through)?;
        self.written = through;
        Ok(())
    }
}

#[derive(Default)]
struct Reconnect {
    token: String,
    url: String,
    sequence: u64,
}

impl Reconnect {
    fn accept(&mut self, seq: Option<u64>) -> Result<bool> {
        match seq {
            None if self.token.is_empty() => Ok(true),
            Some(seq) if seq <= self.sequence => Ok(false),
            Some(seq) if seq == self.sequence + 1 => {
                self.sequence = seq;
                Ok(true)
            }
            _ => Err(unavailable()),
        }
    }

    fn offer(&mut self, endpoint: &str, token: String, url: String) -> Result<()> {
        // Preserve the opaque query verbatim, but never forward a key outside its project region.
        let suffix = url.strip_prefix(endpoint).ok_or_else(unavailable)?;
        if !self.token.is_empty()
            || token.is_empty()
            || token.len() > 8192
            || url.len() > 8192
            || !(suffix.is_empty() || suffix.starts_with('?'))
            || suffix.contains('#')
        {
            return Err(unavailable());
        }
        self.url = url;
        self.token = token;
        Ok(())
    }

    async fn attempt(&self, client: &Client) -> Result<Option<(Socket, Response)>> {
        let Ok(mut socket) = client.connect(&self.url).await else {
            return Ok(None);
        };
        let request =
            json!({"type":"reconnect","reconnect_token":self.token,"last_seq":self.sequence});
        if socket
            .send(Message::text(request.to_string()))
            .await
            .is_err()
        {
            return Ok(None);
        }
        loop {
            match socket.next().await {
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
                Some(Ok(Message::Text(text))) => {
                    let response = response(&text)?;
                    if response.kind != "reconnected"
                        || response.reconnect_token.is_empty()
                        || response.reconnect_token.len() > 8192
                        || response.last_request.is_none()
                    {
                        return Err(unavailable());
                    }
                    return Ok(Some((socket, response)));
                }
                _ => return Ok(None),
            }
        }
    }

    async fn resume(&mut self, client: &Client, expires: Instant) -> Result<(Socket, u64)> {
        if self.token.is_empty() {
            return Err(unavailable());
        }
        while Instant::now() < expires {
            let deadline = expires.min(Instant::now() + PING);
            if let Ok(answer) = timeout_at(deadline, self.attempt(client)).await
                && let Some((socket, reply)) = answer?
            {
                self.token = reply.reconnect_token;
                return Ok((socket, reply.last_request.ok_or_else(unavailable)?));
            }
            sleep_until(expires.min(Instant::now() + Duration::from_millis(500))).await;
        }
        Err(unavailable())
    }
}

fn response(text: &str) -> Result<Response> {
    let response: Response = serde_json::from_str(text).map_err(|_| unavailable())?;
    if let Some(code) = response.error_code {
        return Err(failure(code, &response.error_type));
    }
    Ok(response)
}

pub(crate) async fn listen(
    client: Client,
    mode: Recognition,
    languages: Vec<String>,
    input: mpsc::Receiver<Input>,
    cancel: &CancellationToken,
    mut output: impl FnMut(Transcript) -> Result<()>,
) -> Result<()> {
    let endpoint = client.stt_url();
    let mut outgoing = Outgoing::new(input);
    let mut socket = tokio::select! {
        biased;
        () = cancel.cancelled() => return Err(crate::Error::Stopped),
        connected = outgoing.during(client.connect(&endpoint)) => Some(connected??),
    };
    let stream = transcribe(
        &client,
        mode,
        &languages,
        &mut socket,
        &mut outgoing,
        &mut output,
    );
    let result = tokio::select! {
        biased;
        () = cancel.cancelled() => Err(crate::Error::Stopped),
        result = stream => result,
    };
    if let Some(mut socket) = socket {
        close(&mut socket).await;
    }
    result
}

async fn transcribe(
    client: &Client,
    mode: Recognition,
    languages: &[String],
    connection: &mut Option<Socket>,
    outgoing: &mut Outgoing,
    output: &mut impl FnMut(Transcript) -> Result<()>,
) -> Result<()> {
    let mut state = Reconnect::default();
    let mut words = Words::default();
    let mut ready = false;
    let mut confirmed_at = Instant::now();
    let mut deadline = confirmed_at + super::CONNECT;
    let mut ping_id = 0u64;
    let mut pending = None;
    let start = Message::text(mode.configuration(languages).to_string());
    let socket = connection.as_mut().ok_or_else(unavailable)?;
    outgoing
        .during(timeout(PING, socket.send(start)))
        .await?
        .map_err(|_| unavailable())?
        .map_err(|_| unavailable())?;
    loop {
        let socket = connection.as_mut().ok_or_else(unavailable)?;
        let message = tokio::select! {
            biased;
            () = sleep_until(deadline) => {
                if ready && pending.is_none() {
                    ping_id += 1;
                    let ping = Message::text(json!({"type":"ping","id":ping_id}).to_string());
                    pending = Some((ping_id, outgoing.written));
                    deadline = Instant::now() + PING;
                    if matches!(outgoing.during(timeout_at(deadline, socket.send(ping))).await?, Ok(Ok(()))) {
                        continue;
                    }
                }
                None
            }
            incoming = socket.next() => incoming.and_then(std::result::Result::ok),
            message = outgoing.next() => {
                let write_until = deadline.min(Instant::now() + PING);
                if matches!(outgoing.during(timeout_at(write_until, socket.send(message?))).await?, Ok(Ok(()))) {
                    continue;
                }
                None
            }
        };
        let text = match message {
            Some(Message::Text(text)) => text,
            Some(Message::Close(_)) | None => {
                // A normal close here would tell Soniox to discard the reconnectable stream.
                drop(connection.take());
                let (new, through) = outgoing
                    .during(state.resume(client, confirmed_at + IDLE))
                    .await??;
                *connection = Some(new);
                outgoing.resume(through)?;
                pending = None;
                confirmed_at = Instant::now();
                deadline = confirmed_at + PING;
                continue;
            }
            _ => continue,
        };
        let response = response(&text)?;
        if !ready {
            ready = true;
            confirmed_at = Instant::now();
            deadline = confirmed_at + PING;
        }
        match response.kind.as_str() {
            "reconnect" => {
                state.offer(
                    &client.stt_url(),
                    response.reconnect_token,
                    response.reconnect_url,
                )?;
                continue;
            }
            "pong" => {
                if let Some((id, through)) = pending
                    && response.id == Some(id)
                {
                    outgoing.acknowledge(through)?;
                    confirmed_at = Instant::now();
                    pending = None;
                }
                continue;
            }
            _ => {}
        }
        if !state.accept(response.seq)? {
            continue;
        }
        let finished = response.finished;
        match mode {
            Recognition::Meeting { .. } => words.meeting(response, output)?,
            _ => words.dictation(response.tokens, output)?,
        }
        if finished {
            return if outgoing.finish_sent() {
                Ok(())
            } else {
                Err(unavailable())
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn reconnect_replays_only_missing_audio_and_controls_including_the_stop_frame() {
        let (input, audio) = mpsc::channel(4);
        let mut queue = Outgoing::new(audio);
        input.try_send(Input::Audio(vec![1, 2])).unwrap();
        input.try_send(Input::Flush).unwrap();
        input.try_send(Input::Audio(vec![3, 4])).unwrap();
        input.try_send(Input::Finish).unwrap();
        let _first = queue.next().await.unwrap();
        queue.acknowledge(1).unwrap();
        let flush = queue.next().await.unwrap();
        let audio = queue.next().await.unwrap();
        queue.collect().await.unwrap();
        assert!(!queue.finish_sent());
        assert!(queue.resume(0).is_err());
        assert!(queue.resume(4).is_err());
        queue.resume(1).unwrap();
        assert_eq!(queue.next().await.unwrap(), flush);
        assert_eq!(queue.next().await.unwrap(), audio);
        assert_eq!(queue.next().await.unwrap(), Message::text(""));
        queue.resume(3).unwrap();
        assert!(!queue.finish_sent());
        assert_eq!(queue.next().await.unwrap(), Message::text(""));
        queue.acknowledge(4).unwrap();
        assert!(queue.finish_sent());
        assert!(queue.waiting.is_empty());
    }

    #[test]
    fn reconnect_is_bound_to_the_original_region_and_one_continuous_transcript() {
        let mut state = Reconnect::default();
        let endpoint = "wss://stt-rt.eu.soniox.com/transcribe-websocket";
        for url in [
            "wss://stt-rt.soniox.com/transcribe-websocket?reconnect=true",
            "wss://stt-rt.eu.soniox.com@other.invalid/transcribe-websocket",
            "wss://stt-rt.eu.soniox.com/transcribe-websocket/other",
        ] {
            assert!(state.offer(endpoint, "ticket".into(), url.into()).is_err());
        }
        state
            .offer(
                endpoint,
                "ticket".into(),
                format!("{endpoint}?reconnect=true&r=a%2Fb"),
            )
            .unwrap();
        assert!(state.accept(Some(1)).unwrap());
        assert!(!state.accept(Some(1)).unwrap());
        assert!(state.accept(Some(3)).is_err());
        assert!(state.accept(None).is_err());
        assert!(state.accept(Some(2)).unwrap());
    }

    #[test]
    fn an_english_product_name_does_not_change_the_speakers_language_at_an_endpoint() {
        let mut words = Words::default();
        let mut turns = Vec::new();
        for (phrase, language) in [("Άνοιξε το", "el"), ("打开", "zh"), ("Open", "en")] {
            let tokens = json!([
                {"text":phrase,"language":language,"is_final":true},
                {"text":" GitHub","language":"en","is_final":true},
                {"text":" Copilot","language":"en","is_final":true},
                {"text":"<end>","is_final":true}
            ]);
            words
                .dictation(serde_json::from_value(tokens).unwrap(), &mut |frame| {
                    if let Transcript::Phrase {
                        language,
                        settled: true,
                        ..
                    } = frame
                    {
                        turns.push(language);
                    }
                    Ok(())
                })
                .unwrap();
        }
        assert_eq!(turns, ["el", "zh", "en"]);
    }

    #[test]
    fn revised_fragments_are_replaced_and_finalized_only_once() {
        let mut words = Words::default();
        let mut heard = Vec::new();
        for input in [
            json!([{"text":"Καλη","is_final":true},{"text":"foo"}]),
            json!([{"text":"μέρα ","is_final":true},{"text":"你好","is_final":true},{"text":"<fin>","is_final":true}]),
        ] {
            words
                .dictation(serde_json::from_value(input).unwrap(), &mut |frame| {
                    if let Transcript::Phrase { text, settled, .. } = frame {
                        heard.push((text, settled));
                    }
                    Ok(())
                })
                .unwrap();
        }
        assert_eq!(
            heard,
            [("Καληfoo".into(), false), ("Καλημέρα 你好".into(), true)]
        );
    }

    #[test]
    fn a_sixteenth_speaker_does_not_end_the_meeting_or_lose_later_words() {
        let mut words = Words::default();
        let mut labels = Vec::new();
        let tokens = (0..20)
            .chain([0])
            .map(|index| Token {
                text: " Hi.".into(),
                speaker: Some(index.to_string()),
                is_final: true,
                ..Token::default()
            })
            .collect();
        words
            .meeting(
                Response {
                    tokens,
                    ..Response::default()
                },
                &mut |frame| {
                    if let Transcript::Meeting { words, .. } = frame {
                        labels.extend(words.into_iter().map(|word| word.speaker));
                    }
                    Ok(())
                },
            )
            .unwrap();
        assert_eq!(labels, (0..20).chain([0]).map(Some).collect::<Vec<_>>());
    }

    #[test]
    fn only_final_speaker_tokens_and_confirmed_time_reach_the_file() {
        let mut words = Words::default();
        let mut got = Vec::new();
        let reply = serde_json::from_value(json!({"final_audio_proc_ms":501,"total_audio_proc_ms":900,"tokens":[
            {"text":"Hel","is_final":true,"speaker":"5","start_ms":0,"end_ms":120},
            {"text":"lo","is_final":true,"speaker":"5","start_ms":120,"end_ms":200},
            {"text":" ","is_final":true},{"text":"there","speaker":"3","is_final":true,"start_ms":200,"end_ms":501},
            {"text":" discarded","speaker":"5","is_final":false}
        ]})).unwrap();
        words
            .meeting(reply, &mut |frame| {
                if let Transcript::Meeting { words, until } = frame {
                    assert_eq!(until, 501);
                    got.extend(words.into_iter().map(|word| (word.text, word.speaker)));
                }
                Ok(())
            })
            .unwrap();
        assert_eq!(got, [("Hello".into(), Some(0)), (" there".into(), Some(1))]);
    }

    #[test]
    fn dropped_non_final_preview_does_not_latch_later_phrase_start() {
        let mut words = Words::default();
        let mut starts = Vec::new();
        // Transient non-final token at t=100ms, then dropped, then final token at t=5000ms.
        let frames = [
            vec![Token {
                text: "echo".into(),
                is_final: false,
                start_ms: Some(100),
                end_ms: Some(200),
                ..Token::default()
            }],
            vec![Token {
                text: "hello".into(),
                is_final: true,
                start_ms: Some(5000),
                end_ms: Some(5400),
                ..Token::default()
            }],
        ];
        for tokens in frames {
            words
                .dictation(tokens, &mut |frame| {
                    if let Transcript::Phrase { text, start, .. } = frame {
                        starts.push((text, start));
                    }
                    Ok(())
                })
                .unwrap();
        }
        assert_eq!(starts, [("echo".into(), 100), ("hello".into(), 5000)]);
    }

    #[test]
    fn meeting_rejects_timestamps_above_max_listen_time() {
        let mut words = Words::default();
        let overflow = Response {
            tokens: vec![Token {
                text: "bad".into(),
                is_final: true,
                start_ms: Some(u32::MAX),
                end_ms: Some(u32::MAX),
                ..Token::default()
            }],
            ..Response::default()
        };
        assert!(words.meeting(overflow, &mut |_| Ok(())).is_err());
    }
}
