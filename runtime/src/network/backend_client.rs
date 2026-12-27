//! The connection of one sign-in to Kodosi's server: who is signed in, what is open, and what it
//! keeps.

use std::{
    collections::BTreeSet,
    sync::{
        Arc, MutexGuard, PoisonError, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use reqwest::{Method, Url};
use serde_json::json;
use tokio::sync::{Mutex, RwLock as AsyncRwLock, RwLockReadGuard, mpsc};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{
    BackendConfig, BackendEvent, Error, NetworkEvent, RemoteConnection, Result, TypingLine,
    http::{Credentials, Http},
    invalid,
    names::Names,
    terminal_connections,
    wire::{self, SessionDto},
};
use crate::{
    Command, EventBody,
    identity::{
        friends::FriendLists,
        oidc::Oidc,
        pins::{IdentityBundle, Pins},
        storage::{CredentialStore, Secrets, kept},
    },
};

#[derive(Clone)]
pub(crate) struct BackendClient {
    pub(super) inner: Arc<Inner>,
}

pub(crate) struct Inner {
    pub(crate) http: Arc<Http>,
    pub(crate) config: BackendConfig,
    signed_in: RwLock<account::SignedIn>,
    /// Commands that change the sign-in, the devices or the friends hold it alone.
    pub(crate) operations: AsyncRwLock<()>,
    kept: Mutex<Kept>,
    friends_sync: Mutex<()>,
    oidc: Arc<Oidc>,
    events: std::sync::Mutex<Option<mpsc::UnboundedSender<BackendEvent>>>,
    pub(crate) shutdown: CancellationToken,
    initialized: AtomicBool,
    pub(crate) link: Arc<terminal_connections::Link>,
    pub(crate) calls: terminal_connections::Lines,
    peers: std::sync::Mutex<Option<Arc<terminal_connections::Peers>>>,
    update_required: AtomicBool,
    secrets: Secrets,
    pins: std::sync::Mutex<Pins>,
    pub(crate) friends_changed: tokio::sync::Notify,
    /// Has the part that keeps the sign-in look at it now.
    look: Arc<tokio::sync::Notify>,
    signing_in: std::sync::Mutex<sign_in::SigningIn>,
    sign_ins: std::sync::Mutex<Option<mpsc::Sender<SignIn>>>,
    #[cfg(feature = "host")]
    owner: tokio::sync::watch::Sender<Option<String>>,
}

/// What this device saves for each account that signs in on it, beside the pins.
struct Kept {
    friend_lists: FriendLists,
    blocked_devices: BTreeSet<(String, String)>,
}

const PAUSE_WAIT: Duration = Duration::from_secs(1);
const LOOK_EVERY: Duration = Duration::from_secs(10);
const LOOK_AGAIN: Duration = Duration::from_secs(1);

impl BackendClient {
    /// The connection of this device to the server.
    pub(crate) fn link(&self) -> &Arc<terminal_connections::Link> {
        &self.inner.link
    }

    /// What this device uses to reach other services.
    pub(crate) fn web(&self) -> Result<reqwest::Client> {
        self.inner.http.client()
    }

    pub(crate) fn websocket_tls(&self) -> &Arc<rustls::ClientConfig> {
        &self.inner.http.websocket_tls
    }

    pub(crate) fn new(config: BackendConfig) -> Result<Self> {
        let issuer = Url::parse(&config.issuer).ok();
        let names = Names::load(
            config.data_root.join("network/names.json"),
            [&config.api_url].into_iter().chain(&issuer),
        );
        let http = Arc::new(Http::new(config.api_url.clone(), names)?);
        let service = Arc::clone(&http);
        let oidc = Oidc::new(
            move || service.client(),
            &config.issuer,
            config.client_id.clone(),
            &config.scopes,
        )?;
        let pins = Pins::load(config.data_root.join("network/device-pins.json"))?;
        let friend_lists = FriendLists::load(config.data_root.join("network/friend-lists.json"))?;
        let blocked = config.data_root.join(device_identity::BLOCKED_DEVICES);
        let blocked_devices = kept(&blocked, 1024 * 1024)?;
        let secrets = Secrets::new(
            config.data_root.join("secrets"),
            &config.secret_service,
            config.isolated,
        );
        let shutdown = CancellationToken::new();
        let office = Office {
            oidc: Arc::new(oidc),
            secrets: secrets.clone(),
            look: Arc::default(),
        };
        Ok(Self {
            inner: Arc::new(Inner {
                http,
                config,
                signed_in: RwLock::new(account::SignedIn::at_start(office.clone(), &shutdown)),
                operations: AsyncRwLock::new(()),
                kept: Mutex::new(Kept {
                    friend_lists,
                    blocked_devices,
                }),
                friends_sync: Mutex::new(()),
                oidc: office.oidc,
                events: std::sync::Mutex::new(None),
                initialized: AtomicBool::new(false),
                link: Arc::default(),
                calls: terminal_connections::Lines::default(),
                peers: std::sync::Mutex::new(None),
                update_required: AtomicBool::new(false),
                secrets,
                pins: std::sync::Mutex::new(pins),
                friends_changed: tokio::sync::Notify::new(),
                look: office.look,
                signing_in: std::sync::Mutex::new(sign_in::SigningIn {
                    cancel: shutdown.child_token(),
                    page: None,
                }),
                sign_ins: std::sync::Mutex::new(None),
                #[cfg(feature = "host")]
                owner: tokio::sync::watch::channel(None).0,
                shutdown,
            }),
        })
    }

    pub(crate) fn retry_now(&self) {
        self.inner.look.notify_one();
        self.inner.link.retry_now();
    }

    pub(crate) fn pause(&self) -> impl Future<Output = ()> + Send + use<> {
        self.inner.link.set_background(true);
        let link = Arc::clone(&self.inner.link);
        let peers = self.kept_peers();
        async move {
            if let Some(peers) = peers {
                peers.forget_bound().await;
            }
            drop(tokio::time::timeout(PAUSE_WAIT, link.until_down()).await);
        }
    }

    /// The app is back on the screen. The sign-in can have run out meanwhile.
    pub(crate) fn resume(&self) {
        self.inner.link.set_background(false);
        self.inner.look.notify_one();
    }

    pub(crate) fn network_changed(&self) {
        self.inner.http.forget_connections();
        self.retry_now();
        self.inner.link.probe();
        if let Some(peers) = self.kept_peers() {
            peers.network_changed();
        }
    }

    fn kept_peers(&self) -> Option<Arc<terminal_connections::Peers>> {
        self.inner.peers.lock().ok()?.clone()
    }

    pub(crate) fn report_server(&self) -> String {
        self.inner.config.api_url.origin().ascii_serialization()
    }

    /// Where this device keeps its keys.
    pub(crate) fn credential_place(&self) -> (Option<CredentialStore>, Option<String>) {
        let (store, folder) = self.inner.secrets.location().unzip();
        (
            store,
            folder.flatten().map(|folder| folder.display().to_string()),
        )
    }

    pub(crate) fn needs_update(&self) -> bool {
        self.inner.update_required.load(Ordering::Acquire)
    }

    #[cfg(feature = "host")]
    pub(crate) fn owner(&self) -> tokio::sync::watch::Receiver<Option<String>> {
        self.inner.owner.subscribe()
    }

    /// What the server tells, and what the commands of a person changed there, for the engine. It
    /// hears each message once and in the order in which it was told, also after it was busy.
    pub(crate) fn events(&self) -> mpsc::UnboundedReceiver<BackendEvent> {
        let (sender, receiver) = mpsc::unbounded_channel();
        *self.teller() = Some(sender);
        receiver
    }

    fn teller(&self) -> MutexGuard<'_, Option<mpsc::UnboundedSender<BackendEvent>>> {
        self.inner
            .events
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) async fn initialize(&self) -> Result<()> {
        let account = self.account();
        if self.inner.initialized.swap(true, Ordering::AcqRel) {
            return Ok(());
        }
        tokio::spawn(self.clone().stay_signed_in());
        let _operation = self.inner.operations.write().await;
        self.still(&account)?;
        match self.restore_saved(&account).await {
            Err(error) if Over::of(&error).is_some() => Ok(()),
            Err(error) if error.unanswered() => {
                tracing::warn!(%error, "saved sign-in was not restored; it will be tried again");
                Ok(())
            }
            result => result,
        }
    }

    /// Keeps the sign-in: renews its pass in time, tries a saved one again that got no answer, and
    /// ends the one that is over.
    async fn stay_signed_in(self) {
        let mut failure = crate::diagnostics::Repeats::new();
        let mut pause = LOOK_EVERY;
        loop {
            let next = async {
                tokio::select! {
                    () = tokio::time::sleep(pause) => {}
                    () = self.inner.look.notified() => {}
                }
                self.inner.link.until_background(false).await;
            };
            if self
                .inner
                .shutdown
                .run_until_cancelled(next)
                .await
                .is_none()
            {
                return;
            }
            pause = LOOK_EVERY;
            match self.look_after_sign_in().await {
                Ok(()) => failure.worked(),
                Err(Error::Busy) => pause = LOOK_AGAIN,
                Err(error) if Over::of(&error).is_some() => {}
                Err(error) if error.user_facing() && failure.new_failure(&error) => {
                    tracing::warn!(%error, "the account was not refreshed; it will be tried again");
                }
                Err(_) => {}
            }
        }
    }

    async fn look_after_sign_in(&self) -> Result<()> {
        let account = self.account();
        if account.pass.over().is_some() {
            let _operation = self.inner.operations.write().await;
            self.still(&account)?;
            return self.end_sign_in(&account).await;
        }
        let signed_in = self.identity().is_some();
        if signed_in {
            // The pass ends in time, whatever else goes on.
            self.renew_in_time().await?;
        }
        // The rest waits for a moment in which nobody works with the sign-in.
        let operation = self.inner.operations.try_write();
        let _operation = operation.map_err(|_| Error::Busy)?;
        if signed_in {
            self.refresh().await
        } else {
            self.restore_saved(&account).await
        }
    }

    pub(crate) fn update_required(&self) {
        if !self.inner.update_required.swap(true, Ordering::AcqRel) {
            self.emit_now(EventBody::SystemUpdateRequired {});
        }
    }

    /// Waits until no command changes the sign-in, the devices or the friends, and holds them
    /// back. Fails when another sign-in took its place meanwhile.
    async fn settled(&self) -> Result<RwLockReadGuard<'_, ()>> {
        let account = self.account();
        let operation = self.inner.operations.read().await;
        self.still(&account)?;
        Ok(operation)
    }

    fn emit_as(&self, credentials: &Credentials, event: impl Into<NetworkEvent>) {
        self.emit(
            credentials.account.number,
            Some(credentials.user_id.clone()),
            event.into(),
        );
    }

    /// Tells it in the name of whoever is signed in now.
    fn emit_now(&self, event: impl Into<NetworkEvent>) {
        let user = self.identity().map(|identity| identity.user_id);
        self.emit(self.generation(), user, event.into());
    }

    fn emit(&self, generation: u64, user_id: Option<String>, event: NetworkEvent) {
        let told = BackendEvent {
            generation,
            user_id,
            event,
        };
        if let Some(engine) = self.teller().as_ref() {
            drop(engine.send(told));
        }
    }

    /// The keys of this device for channels, and its direct connections to others. A device that
    /// got new keys starts again.
    pub(crate) fn peers(
        &self,
        credentials: &Credentials,
    ) -> Result<Arc<terminal_connections::Peers>> {
        let mut kept = self.inner.peers.lock().map_err(|_| Error::Closed)?;
        let own = credentials.keys.signing_public();
        if let Some(peers) = kept.as_ref().filter(|peers| peers.keys.belongs_to(own)) {
            return Ok(Arc::clone(peers));
        }
        let keys = terminal_connections::ChannelKeys::new(credentials.keys.signing_pkcs8(), own)?;
        let fresh = terminal_connections::Peers::new(Arc::new(keys));
        *kept = Some(Arc::clone(&fresh));
        drop(kept);
        Ok(fresh)
    }

    /// Opens a session of another computer. What was typed on `typing` before goes on there.
    pub(crate) async fn connect_remote(
        &self,
        id: Uuid,
        typing: Arc<TypingLine>,
    ) -> Result<RemoteConnection> {
        terminal_connections::connect_remote(self.clone(), self.credentials()?, id, typing).await
    }

    /// Has another computer of this person do something. Gives its answer.
    pub(crate) async fn ask_computer(&self, device: &str, command: &Command) -> Result<EventBody> {
        let request = serde_json::to_value(command)?;
        let answer = terminal_connections::ask_computer(self, device, request).await?;
        serde_json::from_value(answer).map_err(|_| Error::Text(crate::error::other_version()))
    }

    pub(crate) async fn public_ipv4(&self) -> Option<std::net::Ipv4Addr> {
        let credentials = self.credentials().ok()?;
        self.peers(&credentials).ok()?.public_ipv4().await
    }

    #[cfg(feature = "host")]
    pub(crate) fn answer_calls(&self, answering: terminal_connections::Answering) {
        terminal_connections::answer_calls(self.clone(), answering);
    }
}

fn unsupported() -> Error {
    invalid("Unsupported network command.")
}

/// The id that an app sent.
fn named(id: &str) -> Result<Uuid> {
    Uuid::parse_str(id).map_err(|_| invalid("Invalid identity."))
}

fn path_segment(value: &str) -> Result<String> {
    if value.is_empty() || value.len() > 256 {
        return Err(invalid("Invalid resource identity."));
    }
    let mut url =
        reqwest::Url::parse("https://path.invalid/").map_err(|_| invalid("Invalid URL."))?;
    url.path_segments_mut()
        .map_err(|()| invalid("Invalid URL."))?
        .push(value);
    Ok(url.path().trim_start_matches('/').to_owned())
}

pub(crate) fn host_label() -> String {
    let label = device_label().or_else(|| {
        std::env::var("HOSTNAME")
            .ok()
            .and_then(|value| normalize_host_label(&value))
    });
    #[cfg(feature = "host")]
    let label = label.or_else(|| {
        kodosi_os::process::computer_name().and_then(|value| normalize_host_label(&value))
    });
    label.unwrap_or_else(|| "Unnamed computer".to_owned())
}

pub(crate) fn device_label() -> Option<String> {
    std::env::var("KODOSI_DEVICE_LABEL")
        .ok()
        .and_then(|value| normalize_host_label(&value))
}

fn normalize_host_label(value: &str) -> Option<String> {
    use unicode_properties::{GeneralCategory, UnicodeGeneralCategory as _};
    let visible = value
        .chars()
        .filter(|letter| {
            matches!(letter, '\u{200C}' | '\u{200D}')
                || letter.general_category() != GeneralCategory::Format
        })
        .collect::<String>();
    let value = visible.trim();
    if value.is_empty() || value.chars().any(char::is_control) {
        return None;
    }
    Some(
        value[..value.floor_char_boundary(128)]
            .trim_end()
            .to_owned(),
    )
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Marked {
    Session(Uuid),
    Project(Uuid),
}

mod account;
pub(crate) use account::{Account, SavedSignIn, Waits};
mod pass;
use pass::Office;
pub(crate) use pass::Over;
mod commands;
mod deletion;
pub(crate) use deletion::DELETION_LIFE;
mod device_identity;
mod enrollment;
mod friends;
pub(crate) use friends::shareable;
mod notifications;
mod projects;
#[cfg(test)]
pub(crate) use projects::NotesServer;
pub(crate) use projects::{NoteWrite, NotesPage, ProjectMember};
#[cfg(feature = "host")]
mod publications;
#[cfg(feature = "host")]
pub(crate) use publications::publication_body;
mod push;
mod recovery;
mod session_close;
#[cfg(feature = "host")]
pub(crate) use session_close::close_signature_holds;
mod session_projects;
mod sessions;
mod sign_in;
pub(crate) use enrollment::LINK_LIFE;
pub(crate) use sign_in::{SIGN_IN_LIFE, SignIn};
#[cfg(test)]
mod tests;
