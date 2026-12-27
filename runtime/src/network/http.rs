//! Requests to Kodosi's server, each with the proof of the person and the device that ask.

use std::{
    sync::{Arc, MutexGuard, PoisonError},
    time::Duration,
};

use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use futures_util::{TryFutureExt as _, future::BoxFuture};
use reqwest::{Client, Method, RequestBuilder, Url};
use serde::de::{DeserializeOwned, IgnoredAny};
use serde_json::{Value, json};
use tokio::sync::Mutex;
use zeroize::Zeroizing;

use super::{
    Error, Identity, Moment, Result, backend_client::Account, invalid, names::Names, proofs, wire,
};
use crate::{
    identity::{crypto, keys::DeviceKeys},
    text::Text,
    web::{read_bounded, validate_url},
};

mod refusals;
pub(crate) use refusals::message;

pub(crate) struct Http {
    pool: std::sync::Mutex<Option<(Client, Moment)>>,
    pub(crate) websocket_tls: Arc<rustls::ClientConfig>,
    pub(super) names: Names,
    base: Url,
    compatibility: Mutex<Option<tokio::time::Instant>>,
    device_session: Mutex<Option<DeviceSession>>,
}

struct DeviceSession {
    user_id: String,
    device_id: String,
    token: Zeroizing<String>,
}

/// The account and the device that work goes on for, as they were when it began.
#[derive(Clone)]
pub(crate) struct Credentials {
    pub(crate) http: Arc<Http>,
    pub(crate) account: Arc<Account>,
    pub(crate) user_id: String,
    pub(crate) display_name: String,
    pub(crate) keys: Arc<DeviceKeys>,
    pub(crate) enrolled: bool,
    pub(crate) notice: Option<Text>,
}

/// Who asks the server.
#[derive(Clone, Copy)]
pub(crate) struct Asker<'a> {
    credentials: &'a Credentials,
    role: Role,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Person,
    Device,
    Leaving,
}

impl Http {
    pub(crate) fn new(mut base: Url, names: Names) -> Result<Self> {
        validate_url(&base)?;
        if !base.path().ends_with('/') {
            base.set_path(&format!("{}/", base.path()));
        }
        let websocket_tls = rustls::ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .and_then(rustls_platform_verifier::BuilderVerifierExt::with_platform_verifier)
        .map_err(|_| invalid("Kodosi could not load the system certificate verifier."))?
        .with_no_client_auth();
        Ok(Self {
            pool: std::sync::Mutex::new(None),
            websocket_tls: Arc::new(websocket_tls),
            names,
            base,
            compatibility: Mutex::new(None),
            device_session: Mutex::new(None),
        })
    }

    fn pool(&self) -> MutexGuard<'_, Option<(Client, Moment)>> {
        self.pool.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn forget_connections(&self) {
        *self.pool() = None;
    }

    /// Reuse connections on the same network. After sleep the monotonic clock can make a
    /// dead connection look new. Requests already in flight keep their own client.
    pub(super) fn client(&self) -> Result<Client> {
        let mut pool = self.pool();
        let now = Moment::now();
        if let Some((client, last)) = pool.as_mut()
            && !last.slept_until(now)
        {
            *last = now;
            return Ok(client.clone());
        }
        let client = Client::builder()
            .timeout(Duration::from_secs(20))
            .connect_timeout(Duration::from_secs(5))
            .dns_resolver(Arc::new(self.names.clone()))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        *pool = Some((client.clone(), now));
        Ok(client)
    }

    pub(crate) fn url(&self, path: &str) -> Result<Url> {
        if path.starts_with('/') || path.contains("..") {
            return Err(invalid("Backend path escaped its configured root."));
        }
        let url = self
            .base
            .join(path)
            .map_err(|_| invalid("Invalid backend path."))?;
        if url.origin() != self.base.origin() || !url.path().starts_with(self.base.path()) {
            return Err(invalid("Backend path escaped its configured root."));
        }
        Ok(url)
    }

    pub(crate) fn websocket_url(&self, path: &str) -> Result<Url> {
        let mut url = self.url(path)?;
        let scheme = if url.scheme() == "https" { "wss" } else { "ws" };
        url.set_scheme(scheme)
            .map_err(|()| invalid("Invalid connection service URL."))?;
        Ok(url)
    }

    pub(crate) async fn compatible(&self) -> Result<()> {
        let mut checked = self.compatibility.lock().await;
        if checked.is_some_and(|at| at.elapsed() < Duration::from_secs(30)) {
            return Ok(());
        }
        let asked = self
            .client()?
            .get(self.url("health/live")?)
            .timeout(Duration::from_secs(5));
        let told = asked.send().err_into().and_then(read);
        let value: Value = parse(&told.await.map_err(Error::only_asked)?)?;
        *checked = None;
        let reported = |name: &str| {
            value
                .get(name)
                .and_then(Value::as_u64)
                .ok_or_else(|| invalid("The server did not report its Kodosi versions."))
        };
        supported(
            crate::limits::BACKEND_API_VERSION,
            reported("oldestApiContractVersion")?,
            reported("apiContractVersion")?,
        )?;
        let auth = reported("authContractVersion")?;
        supported(crate::limits::AUTH_VERSION, auth, auth)?;
        supported(
            crate::limits::TERMINAL_CONNECTION_VERSION,
            reported("oldestTerminalConnectionProtocolVersion")?,
            reported("terminalConnectionProtocolVersion")?,
        )?;
        *checked = Some(tokio::time::Instant::now());
        drop(checked);
        Ok(())
    }

    fn request(&self, method: Method, path: &str, body: &Value) -> Result<RequestBuilder> {
        let request = self.client()?.request(method, self.url(path)?);
        Ok(if body.is_null() {
            request
        } else {
            request.json(body)
        })
    }

    /// What someone asks who has this token, before Kodosi knows who they are.
    pub(crate) async fn bearer<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        token: &str,
        body: Value,
    ) -> Result<T> {
        self.compatible().await?;
        let request = self.request(method, path, &body)?.bearer_auth(token);
        parse(&read(request.send().await?).await?)
    }
}

impl Credentials {
    /// This approved device. Its requests carry its own session and end with the sign-in.
    pub(crate) const fn device(&self) -> Asker<'_> {
        self.asks_as(Role::Device)
    }

    /// The person, also before this device is approved.
    pub(crate) const fn person(&self) -> Asker<'_> {
        self.asks_as(Role::Person)
    }

    /// This device, which takes back what it gave the server after its person signed out.
    pub(crate) const fn leaving(&self) -> Asker<'_> {
        self.asks_as(Role::Leaving)
    }

    const fn asks_as(&self, role: Role) -> Asker<'_> {
        Asker {
            credentials: self,
            role,
        }
    }

    pub(crate) fn check(&self) -> Result<()> {
        self.account.check()
    }

    pub(crate) fn identity(&self) -> Identity {
        Identity {
            user_id: self.user_id.clone(),
            device_id: self.keys.device_id.clone(),
            display_name: self.display_name.clone(),
            enrolled: self.enrolled,
        }
    }

    pub(crate) async fn device_session(&self) -> Result<Zeroizing<String>> {
        let mut held = self.http.device_session.lock().await;
        if let Some(session) = held.as_ref().filter(|session| {
            session.user_id == self.user_id && session.device_id == self.keys.device_id
        }) {
            return Ok(session.token.clone());
        }
        let ask = |path: &'static str, body: Value| {
            let opening = self.account.pass.show(move |token| {
                let body = body.clone();
                async move {
                    self.http
                        .bearer::<Value>(Method::POST, path, &token, body)
                        .await
                }
            });
            // What the person does comes after this.
            opening.map_err(Error::only_asked)
        };
        let challenge = ask("api/me/devices/challenge", Value::Null).await?;
        let challenge_id = wire::id(&challenge, "challengeId")?;
        let preimage = proofs::device_session(
            &self.user_id,
            &self.keys.device_id,
            &challenge_id,
            &wire::decode_b64(&challenge, "challengeBytes", 32)?,
        )?;
        let signature = crypto::sign(self.keys.signing_key(), &preimage)?;
        let proof = json!({
            "deviceId": self.keys.device_id,
            "challengeId": challenge_id,
            "signature": BASE64.encode(signature),
        });
        let opened = ask("api/me/device-sessions", proof).await?;
        let token = Zeroizing::new(wire::text(&opened, "session")?.to_owned());
        *held = Some(DeviceSession {
            user_id: self.user_id.clone(),
            device_id: self.keys.device_id.clone(),
            token: token.clone(),
        });
        drop(held);
        Ok(token)
    }

    /// Sends it from this device. A session that the server no longer knows opens again once.
    async fn send_from_here(&self, request: RequestBuilder) -> Result<reqwest::Response> {
        let in_session = |request: RequestBuilder, session: &str| {
            request
                .header("X-Kodosi-Device-Id", &self.keys.device_id)
                .header("X-Kodosi-Device-Session", session)
                .send()
        };
        let session = self.device_session().await?;
        let response = in_session(again(&request)?, &session).await?;
        if response.status() != reqwest::StatusCode::PRECONDITION_REQUIRED {
            return Ok(response);
        }
        self.forget_device_session(&session).await;
        let session = self.device_session().await?;
        Ok(in_session(request, &session).await?)
    }

    pub(crate) async fn forget_device_session(&self, token: &str) {
        let mut held = self.http.device_session.lock().await;
        held.take_if(|session| session.token.as_str() == token);
    }
}

impl<'a> Asker<'a> {
    pub(crate) async fn get<T: DeserializeOwned>(self, path: &str) -> Result<T> {
        let answer = self.ask(Method::GET, path, Value::Null);
        answer.map_err(Error::only_asked).await
    }

    /// `Value::Null` sends no body.
    pub(crate) async fn ask<T: DeserializeOwned>(
        self,
        method: Method,
        path: &str,
        body: Value,
    ) -> Result<T> {
        let request = self.credentials.http.request(method, path, &body)?;
        let answer = self.answer(request).await?;
        let (body, _) = answer.ok_or_else(|| invalid("The server sent no answer."))?;
        parse(&body)
    }

    pub(crate) async fn tell(self, method: Method, path: &str, body: Value) -> Result<()> {
        let IgnoredAny = self.ask(method, path, body).await?;
        Ok(())
    }

    /// The answer with its tag, or nothing when the server still has the one that is known.
    pub(crate) async fn changed<T: DeserializeOwned>(
        self,
        path: &str,
        known: Option<&str>,
    ) -> Result<Option<(T, String)>> {
        let http = &self.credentials.http;
        let mut request = http.request(Method::GET, path, &Value::Null)?;
        if let Some(known) = known {
            request = request.header(reqwest::header::IF_NONE_MATCH, known);
        }
        let answer = self.answer(request).map_err(Error::only_asked);
        answer
            .await?
            .map(|(body, tag)| Ok((parse(&body)?, tag)))
            .transpose()
    }

    /// The body of the answer and its tag, or nothing when it did not change.
    fn answer(self, request: RequestBuilder) -> BoxFuture<'a, Result<Option<(Vec<u8>, String)>>> {
        Box::pin(async move {
            let credentials = self.credentials;
            let answering = async {
                if self.role != Role::Person && !credentials.enrolled {
                    return Err(Error::EnrollmentRequired);
                }
                credentials.http.compatible().await?;
                let pass = &credentials.account.pass;
                pass.show(|token| self.send(again(&request), token)).await
            };
            if self.role != Role::Device {
                return answering.await;
            }
            let lifetime = &credentials.account.lifetime;
            lifetime
                .run_until_cancelled(answering)
                .await
                .ok_or(Error::Stale)?
        })
    }

    async fn send(
        self,
        request: Result<RequestBuilder>,
        token: Zeroizing<String>,
    ) -> Result<Option<(Vec<u8>, String)>> {
        let request = request?.bearer_auth(token.as_str());
        let response = if self.role == Role::Person {
            request.send().await?
        } else {
            self.credentials.send_from_here(request).await?
        };
        if response.status() == reqwest::StatusCode::NOT_MODIFIED {
            return Ok(None);
        }
        let tag = response
            .headers()
            .get(reqwest::header::ETAG)
            .and_then(|tag| tag.to_str().ok())
            .unwrap_or_default()
            .to_owned();
        Ok(Some((read(response).await?, tag)))
    }
}

/// The same request, to send it once more.
fn again(request: &RequestBuilder) -> Result<RequestBuilder> {
    let same = request.try_clone();
    same.ok_or_else(|| invalid("This request cannot be sent twice."))
}

async fn read(response: reqwest::Response) -> Result<Vec<u8>> {
    let status = response.status();
    let bytes = read_bounded(
        response,
        if status.is_success() {
            16 * 1024 * 1024
        } else {
            16 * 1024
        },
    )
    .await?;
    if let Some(refusal) = refusal(status.as_u16()) {
        return Err(refusal);
    }
    if !status.is_success() {
        let body = serde_json::from_slice::<Value>(&bytes).unwrap_or_default();
        return Err(Error::Backend {
            status: status.as_u16(),
            message: message(status.as_u16(), &body),
            limit: body.get("limit").and_then(Value::as_str).map(str::to_owned),
        });
    }
    Ok(bytes)
}

/// What the status alone says about the sign-in that asks.
pub(crate) fn refusal(status: u16) -> Option<Error> {
    match status {
        401 => Some(Error::Backend {
            status,
            message: super::Over::Ended.text(),
            limit: None,
        }),
        410 => Some(Error::AccountDeleted),
        423 => Some(Error::AccountBanned),
        _ => None,
    }
}

fn parse<T: DeserializeOwned>(body: &[u8]) -> Result<T> {
    let body = if body.is_empty() { b"null" } else { body };
    Ok(serde_json::from_slice(body)?)
}

pub(crate) fn supported(own: u32, oldest: u64, current: u64) -> Result<()> {
    (u64::from(own) >= oldest).ok_or(Error::UpdateRequired)?;
    (u64::from(own) <= current).ok_or(Error::ServerOutdated)
}

#[cfg(test)]
pub(crate) fn current_versions() -> Value {
    serde_json::json!({
        "apiContractVersion": crate::limits::BACKEND_API_VERSION,
        "oldestApiContractVersion": crate::limits::BACKEND_API_VERSION,
        "authContractVersion": crate::limits::AUTH_VERSION,
        "terminalConnectionProtocolVersion": crate::limits::TERMINAL_CONNECTION_VERSION,
        "oldestTerminalConnectionProtocolVersion": crate::limits::TERMINAL_CONNECTION_VERSION,
    })
}
