//! How a recognition goes on over a new connection: the service gives a token for it, and numbers its
//! answers so that none is lost or heard twice.

use std::time::Duration;

use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::json;
use tokio::time::{Instant, sleep_until, timeout_at};
use tokio_tungstenite::tungstenite::Message;

use super::{PING, Response, response};
use crate::speech::{Client, Result, Socket, unavailable};

#[derive(Default)]
pub(super) struct Reconnect {
    token: String,
    url: String,
    sequence: u64,
}

impl Reconnect {
    pub(super) fn accept(&mut self, seq: Option<u64>) -> Result<bool> {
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

    pub(super) fn offer(&mut self, endpoint: &str, token: String, url: String) -> Result<()> {
        // Preserve the opaque query verbatim. Send the key only within its project region.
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

    pub(super) async fn resume(
        &mut self,
        client: &Client,
        expires: Instant,
    ) -> Result<(Socket, u64)> {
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
