//! A server on a local port that answers in tests in place of Kodosi's backend.

use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader},
    net::{TcpListener, TcpStream},
};
use uuid::Uuid;

pub(crate) struct Request {
    /// The method and the path, such as `GET /api/projects`.
    pub(crate) line: String,
    /// The request line and the headers.
    pub(crate) head: String,
    pub(crate) body: Vec<u8>,
}

/// Answers the next request that comes to `listener` with the status and the JSON that `answer`
/// gives for it, or no body for `Null`, and returns the request.
pub(crate) async fn answer_next(
    listener: &TcpListener,
    answer: impl FnOnce(&Request) -> (u16, Value),
) -> Request {
    loop {
        let Ok((stream, _)) = listener.accept().await else {
            continue;
        };
        let mut reader = BufReader::new(stream);
        let Some(request) = read(&mut reader).await else {
            continue;
        };
        let (status, body) = answer(&request);
        let body = if body.is_null() {
            String::new()
        } else {
            body.to_string()
        };
        let reply = format!(
            "HTTP/1.1 {status} Answer\r\ncontent-type: application/json\r\netag: \"answer\"\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
        let stream = reader.get_mut();
        drop(stream.write_all(reply.as_bytes()).await);
        drop(stream.shutdown().await);
        return request;
    }
}

/// A server that answers each request with what `answer` gives for it, and its address.
pub(crate) async fn serve(
    mut answer: impl FnMut(&Request) -> (u16, Value) + Send + 'static,
) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        loop {
            answer_next(&listener, &mut answer).await;
        }
    });
    address
}

/// What the server answers a device that checks its versions and opens a device session.
pub(crate) fn admits(line: &str) -> Option<(u16, Value)> {
    match line {
        "GET /health/ready" => Some((200, super::http::current_versions())),
        "POST /api/me/devices/challenge" => Some((
            200,
            json!({"challengeId": Uuid::now_v7(), "challengeBytes": BASE64.encode([7; 32])}),
        )),
        "POST /api/me/device-sessions" => Some((200, json!({"session": "session"}))),
        _ => None,
    }
}

async fn read(reader: &mut BufReader<TcpStream>) -> Option<Request> {
    let mut head = String::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).await.ok()? == 0 {
            return None;
        }
        if line == "\r\n" {
            break;
        }
        head.push_str(&line);
    }
    let length = head
        .lines()
        .find_map(|line| {
            line.to_ascii_lowercase()
                .strip_prefix("content-length:")?
                .trim()
                .parse()
                .ok()
        })
        .unwrap_or(0);
    let mut body = vec![0; length];
    reader.read_exact(&mut body).await.ok()?;
    let line = head.lines().next()?.rsplit_once(' ')?.0.to_owned();
    Some(Request { line, head, body })
}
