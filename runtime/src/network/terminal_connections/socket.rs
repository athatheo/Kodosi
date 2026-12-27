//! The socket to the server, and how this device is let in.

use std::{sync::Arc, time::Duration};

use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio_tungstenite::{
    Connector, MaybeTlsStream, WebSocketStream,
    tungstenite::{Message, client::IntoClientRequest as _, protocol::WebSocketConfig},
};
use zeroize::Zeroizing;

use crate::network::{
    BackendClient, Error, Result,
    http::{Credentials, Http, refusal},
    invalid, wire,
};

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

const MESSAGE_LIMIT: usize = 256 * 1024 + 4096;
static CONNECTION_FAILURE: std::sync::Mutex<crate::diagnostics::Repeats> =
    std::sync::Mutex::new(crate::diagnostics::Repeats::new());

pub(super) async fn socket(network: &BackendClient, credentials: &Credentials) -> Result<Socket> {
    credentials.check()?;
    credentials.http.compatible().await?;
    let device_session = credentials.device_session().await?;
    if let Some(admitted) = admitted(network, credentials, &device_session).await? {
        return Ok(admitted);
    }
    credentials.forget_device_session(&device_session).await;
    let device_session = credentials.device_session().await?;
    admitted(network, credentials, &device_session)
        .await?
        .ok_or_else(|| Error::Text(text!("The connection service did not admit this device.")))
}

async fn admitted(
    network: &BackendClient,
    credentials: &Credentials,
    device_session: &str,
) -> Result<Option<Socket>> {
    let pass = &credentials.account.pass;
    let mut socket = pass.show(|token| open(&credentials.http, token)).await?;
    if let Ok(mut failure) = CONNECTION_FAILURE.lock() {
        failure.worked();
    }
    send_json(&mut socket, json!({"type":"hello","protocolVersion":crate::limits::TERMINAL_CONNECTION_VERSION,"deviceId":credentials.keys.device_id,"deviceSession":device_session,"hosts":cfg!(feature = "host")})).await?;
    let ready = read_json(&mut socket).await?;
    match wire::text(&ready, "type")? {
        "ready" => {
            if let Ok(peers) = network.peers(credentials) {
                peers.relay_at(relay(&ready));
            }
            Ok(Some(socket))
        }
        "refused" if ready.get("reason").and_then(Value::as_str) == Some("version") => {
            let reported = |name: &str| ready.get(name).and_then(Value::as_u64).unwrap_or_default();
            super::super::http::supported(
                crate::limits::TERMINAL_CONNECTION_VERSION,
                reported("oldest"),
                reported("current"),
            )?;
            Err(Error::Text(text!(
                "The connection service did not admit this device."
            )))
        }
        "refused" => Ok(None),
        _ => Err(Error::Text(text!(
            "The connection service did not admit this device."
        ))),
    }
}

async fn open(http: &Http, token: Zeroizing<String>) -> Result<Socket> {
    let url = http.websocket_url("ws/device")?;
    let mut request = url
        .as_str()
        .into_client_request()
        .map_err(|_| invalid("Invalid terminal connection service address."))?;
    request.headers_mut().insert(
        "Authorization",
        format!("Bearer {}", token.as_str())
            .parse()
            .map_err(|_| invalid("Invalid access token."))?,
    );
    let settings = WebSocketConfig::default()
        .max_message_size(Some(MESSAGE_LIMIT))
        .max_frame_size(Some(MESSAGE_LIMIT));
    let tls = Connector::Rustls(Arc::clone(&http.websocket_tls));
    let opening = async {
        let stream = http.names.connect(&url).await?;
        tokio_tungstenite::client_async_tls_with_config(request, stream, Some(settings), Some(tls))
            .await
    };
    let opened = tokio::time::timeout(Duration::from_secs(10), opening)
        .await
        .map_err(|_| out_of_reach())?;
    let (socket, _) = opened.map_err(|error| {
        if let tokio_tungstenite::tungstenite::Error::Http(response) = &error
            && let Some(refusal) = refusal(response.status().as_u16())
        {
            return refusal;
        }
        if CONNECTION_FAILURE
            .lock()
            .is_ok_and(|mut failure| failure.new_failure(&error))
        {
            tracing::warn!(%error, "terminal connection failed");
        }
        out_of_reach()
    })?;
    Ok(socket)
}

fn out_of_reach() -> Error {
    Error::Text(text!("Kodosi could not reach the connection service."))
}

fn relay(ready: &Value) -> Option<String> {
    let relay = ready.get("relay")?;
    let address = relay
        .get("address")?
        .as_str()
        .filter(|address| (1..=253).contains(&address.len()))?;
    let port = u16::try_from(relay.get("port")?.as_u64()?)
        .ok()
        .filter(|port| *port != 0)?;
    Some(if address.contains(':') {
        format!("[{address}]:{port}")
    } else {
        format!("{address}:{port}")
    })
}

async fn send_json(socket: &mut Socket, value: Value) -> Result<()> {
    let text = serde_json::to_string(&value)?;
    if text.len() > MESSAGE_LIMIT {
        return Err(invalid("Connection message exceeds its limit."));
    }
    tokio::time::timeout(Duration::from_secs(10), socket.send(Message::text(text)))
        .await
        .map_err(|_| Error::Closed)?
        .map_err(|error| {
            tracing::warn!(%error, "terminal connection send failed");
            Error::Closed
        })
}
async fn read_json(socket: &mut Socket) -> Result<Value> {
    let message = tokio::time::timeout(Duration::from_secs(10), socket.next())
        .await
        .map_err(|_| Error::Closed)?
        .ok_or(Error::Closed)?
        .map_err(|error| {
            tracing::warn!(%error, "terminal connection read failed");
            Error::Closed
        })?;
    match message {
        Message::Text(text) => serde_json::from_str(&text).map_err(Into::into),
        _ => Err(invalid("Expected a connection handshake message.")),
    }
}
