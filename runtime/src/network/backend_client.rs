use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc, RwLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use reqwest::Method;
use serde_json::{Value, json};
use tokio::sync::{
    Mutex, RwLock as AsyncRwLock, RwLockReadGuard, RwLockWriteGuard, broadcast, mpsc, oneshot,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use zeroize::Zeroizing;

use super::{
    BackendConfig, BackendEvent, BackendReply, Error, Identity, RemoteConnection, Result, crypto,
    http::{Credentials, Http},
    invalid, terminal_connections, untrusted,
    wire::{self, SessionDto},
};
#[cfg(feature = "host")]
use super::{HostRequest, LocalPublication, PublicationOutput, PublishedMark};
use crate::identity::{
    self,
    device_cert::{build_cert_for, build_self_cert},
    friends::FriendLists,
    keys::DeviceKeys,
    loopback::{self, Loopback},
    oidc::{APP_REDIRECT, BrowserLogin, DiscoveryCache, Oidc, Tokens},
    pins::{IdentityBundle, Pins, VerifiedIdentity},
    qr_code,
    signed_device_list::{DeviceListEntry, build_bootstrap_list, build_replacement_list},
    storage::{CredentialLocation, Secrets},
};

#[derive(Clone)]
pub(crate) struct BackendClient {
    pub(crate) inner: Arc<Inner>,
}

pub(crate) struct Inner {
    pub(crate) http: Http,
    pub(crate) config: BackendConfig,
    pub(crate) generation: AtomicU64,
    pub(crate) credentials: RwLock<Option<Credentials>>,
    pub(crate) state: Mutex<State>,
    pub(crate) operations: AsyncRwLock<()>,
    token_refresh: Mutex<()>,
    friends_sync: Mutex<()>,
    oidc_discovery: DiscoveryCache,
    pub(crate) events: broadcast::Sender<BackendEvent>,
    pub(crate) shutdown: CancellationToken,
    initialized: AtomicBool,
    #[cfg(feature = "host")]
    pub(crate) publications: Mutex<BTreeMap<Uuid, Arc<terminal_connections::Publication>>>,
    pub(crate) connections: Mutex<Vec<CancellationToken>>,
    pub(crate) link: Arc<terminal_connections::Link>,
    pub(crate) calls: terminal_connections::Lines,
    channel_keys: std::sync::Mutex<Option<Arc<terminal_connections::ChannelKeys>>>,
    peers: std::sync::Mutex<Option<Arc<terminal_connections::Peers>>>,
    identities: std::sync::Mutex<BTreeMap<String, device_identity::KeptIdentity>>,
    sessions: std::sync::Mutex<BTreeMap<Uuid, SessionDto>>,
    notifications: Mutex<Option<CancellationToken>>,
    restore_pending: AtomicBool,
    enrollment_checked: AtomicU64,
    renew_connections: AtomicBool,
    identity_settled: AtomicBool,
    update_required: AtomicBool,
    restoring: std::sync::Mutex<Option<crate::protocol::AuthRestoringReason>>,
    deleted: std::sync::Mutex<Option<String>>,
    credential_location: CredentialLocation,
    pub(crate) friends_changed: tokio::sync::Notify,
    retry: tokio::sync::Notify,
    login_interrupt: std::sync::Mutex<CancellationToken>,
    app_login: std::sync::Mutex<Option<AppLogin>>,
    sign_ins: std::sync::Mutex<Option<mpsc::Sender<SignIn>>>,
    projects: Mutex<projects::ProjectCache>,
    #[cfg(feature = "host")]
    owner: tokio::sync::watch::Sender<Option<String>>,
}

pub(crate) struct SignIn {
    pub(crate) user_id: String,
    pub(crate) handle: String,
    pub(crate) request_id: String,
    pub(crate) reply: oneshot::Sender<Result<()>>,
}

struct AppLogin {
    login: BrowserLogin,
    cancel: CancellationToken,
    generation: u64,
    until: tokio::time::Instant,
    request: String,
}

enum OperationGuard<'a> {
    Read(#[expect(dead_code, reason = "held for lock lifetime")] RwLockReadGuard<'a, ()>),
    Write(#[expect(dead_code, reason = "held for lock lifetime")] RwLockWriteGuard<'a, ()>),
}

pub(crate) const SIGN_IN_LIFE: Duration = Duration::from_mins(15);
const PAUSE_WAIT: Duration = Duration::from_secs(1);

pub(crate) struct State {
    tokens: Option<Tokens>,
    unsaved_tokens: bool,
    token_save_failing: bool,
    secrets: Secrets,
    pub(crate) pins: Arc<std::sync::Mutex<Pins>>,
    blocked_devices: BTreeSet<(String, String)>,
    account_cancel: CancellationToken,
    link: Option<enrollment::PendingLink>,
    offer: Option<enrollment::PendingOffer>,
    deletion: Option<tokio::time::Instant>,
    friend_lists: FriendLists,
    changed_friends: BTreeSet<String>,
    #[cfg(feature = "host")]
    friend_misses: BTreeMap<String, tokio::time::Instant>,
}

impl BackendClient {
    pub(crate) fn new(config: BackendConfig) -> Result<Self> {
        let http = Http::new(config.api_url.clone())?;
        let pins = Pins::load(config.data_root.join("network/device-pins.json"))?;
        let friend_lists = FriendLists::load(config.data_root.join("network/friend-lists.json"))?;
        let blocked_devices = match std::fs::read(
            config
                .data_root
                .join("network/pending-device-removals.json"),
        ) {
            Ok(bytes) => {
                if bytes.len() > 1024 * 1024 {
                    return Err(invalid(
                        "Pending device removals exceed their storage limit.",
                    ));
                }
                serde_json::from_slice(&bytes)?
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => BTreeSet::new(),
            Err(error) => return Err(error.into()),
        };
        let secrets = Secrets::new(
            config.data_root.join("secrets"),
            &config.secret_service,
            config.isolated,
        );
        let credential_location = secrets.location();
        let (events, _) = broadcast::channel(128);
        Ok(Self {
            inner: Arc::new(Inner {
                http,
                config,
                generation: AtomicU64::new(1),
                credentials: RwLock::new(None),
                state: Mutex::new(State {
                    tokens: None,
                    unsaved_tokens: false,
                    token_save_failing: false,
                    secrets,
                    pins: Arc::new(std::sync::Mutex::new(pins)),
                    blocked_devices,
                    account_cancel: CancellationToken::new(),
                    link: None,
                    offer: None,
                    friend_lists,
                    changed_friends: BTreeSet::new(),
                    #[cfg(feature = "host")]
                    friend_misses: BTreeMap::new(),
                    deletion: None,
                }),
                operations: AsyncRwLock::new(()),
                token_refresh: Mutex::new(()),
                friends_sync: Mutex::new(()),
                oidc_discovery: Arc::default(),
                events,
                shutdown: CancellationToken::new(),
                initialized: AtomicBool::new(false),
                #[cfg(feature = "host")]
                publications: Mutex::new(BTreeMap::new()),
                connections: Mutex::new(Vec::new()),
                link: Arc::default(),
                calls: terminal_connections::Lines::default(),
                channel_keys: std::sync::Mutex::new(None),
                peers: std::sync::Mutex::new(None),
                identities: std::sync::Mutex::default(),
                sessions: std::sync::Mutex::default(),
                notifications: Mutex::new(None),
                restore_pending: AtomicBool::new(true),
                enrollment_checked: AtomicU64::new(0),
                renew_connections: AtomicBool::new(false),
                identity_settled: AtomicBool::new(false),
                update_required: AtomicBool::new(false),
                restoring: std::sync::Mutex::new(None),
                deleted: std::sync::Mutex::new(None),
                credential_location,
                friends_changed: tokio::sync::Notify::new(),
                retry: tokio::sync::Notify::new(),
                login_interrupt: std::sync::Mutex::new(CancellationToken::new()),
                app_login: std::sync::Mutex::new(None),
                sign_ins: std::sync::Mutex::new(None),
                projects: Mutex::new(projects::ProjectCache::default()),
                #[cfg(feature = "host")]
                owner: tokio::sync::watch::channel(None).0,
            }),
        })
    }

    pub(crate) fn generation(&self) -> u64 {
        self.inner.generation.load(Ordering::Acquire)
    }

    pub(crate) fn retry_now(&self) {
        self.inner.retry.notify_one();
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

    pub(crate) fn resume(&self) {
        self.inner.link.set_background(false);
    }

    pub(crate) fn network_changed(&self) {
        self.retry_now();
        self.inner.link.probe();
        if let Some(peers) = self.kept_peers() {
            peers.network_changed();
        }
    }

    fn kept_peers(&self) -> Option<Arc<terminal_connections::Peers>> {
        self.inner.peers.lock().ok()?.clone()
    }

    pub(crate) fn ready_event(&self, user_id: &str, enrolled: bool) -> Value {
        let display_name = self.inner.credentials.read().ok().and_then(|credentials| {
            credentials
                .as_ref()
                .filter(|credentials| credentials.user_id == user_id)
                .map(|credentials| credentials.display_name.clone())
        });
        let mut event = json!({"type":"auth.ready","userId":user_id,"displayName":display_name,"enrolled":enrolled});
        self.credential_fields(&mut event);
        event
    }

    fn credential_fields(&self, event: &mut Value) {
        if let Some((store, folder)) = self.inner.credential_location.get() {
            event["credentialStore"] = json!(store);
            if let Some(folder) = folder {
                event["credentialFolder"] = json!(folder.display().to_string());
            }
        }
    }

    pub(crate) fn deleted_account(&self) -> Option<String> {
        self.inner.deleted.lock().ok()?.clone()
    }

    pub(crate) fn needs_update(&self) -> bool {
        self.inner.update_required.load(Ordering::Acquire)
    }

    #[cfg(feature = "host")]
    pub(crate) fn owner(&self) -> tokio::sync::watch::Receiver<Option<String>> {
        self.inner.owner.subscribe()
    }

    #[cfg(feature = "host")]
    pub(crate) fn account(&self) -> Option<String> {
        let (name, handle) = self
            .inner
            .credentials
            .read()
            .ok()?
            .as_ref()
            .map(|credentials| (credentials.display_name.clone(), credentials.handle.clone()))?;
        Some(match (name.trim(), handle.as_str()) {
            (name, "") => name.to_owned(),
            ("", handle) => format!("@{handle}"),
            (name, handle) => format!("{name} (@{handle})"),
        })
    }

    pub(crate) fn identity(&self) -> Option<Identity> {
        if !self.inner.identity_settled.load(Ordering::Acquire) {
            return None;
        }
        let credentials = self.inner.credentials.read().ok()?;
        credentials.as_ref().map(|credentials| Identity {
            user_id: credentials.user_id.clone(),
            device_id: credentials.keys.device_id.clone(),
            display_name: credentials.display_name.clone(),
            enrolled: credentials.enrolled,
        })
    }
    pub(crate) fn events(&self) -> broadcast::Receiver<BackendEvent> {
        self.inner.events.subscribe()
    }

    pub(crate) async fn initialize(&self) -> Result<()> {
        let generation = self.generation();
        if self.inner.initialized.swap(true, Ordering::AcqRel) {
            return Ok(());
        }
        let this = self.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(10));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            tick.tick().await;
            let mut failure = crate::diagnostics::Repeats::new();
            loop {
                tokio::select! {
                    ()=this.inner.shutdown.cancelled()=>break,
                    _=tick.tick()=>{}
                    ()=this.inner.retry.notified()=>{}
                }
                if this.inner.link.in_background() {
                    tokio::select! {
                        ()=this.inner.shutdown.cancelled()=>break,
                        ()=this.inner.link.until_background(false)=>{}
                    }
                }
                let Ok(_operation) = this.inner.operations.try_write() else {
                    continue;
                };
                let result = if this.identity().is_some() {
                    this.refresh().await
                } else if this.inner.restore_pending.load(Ordering::Acquire) {
                    this.restore_saved(this.generation()).await
                } else {
                    Ok(())
                };
                match this.sign_in_kept(result).await {
                    Ok(()) => failure.worked(),
                    Err(error) if error.user_facing() && failure.new_failure(&error) => {
                        tracing::warn!(%error, "the account was not refreshed; it will be tried again");
                    }
                    Err(_) => {}
                }
            }
        });
        let _operation = self.inner.operations.write().await;
        terminal_connections::check_generation(self, generation)?;
        let restored = self.restore_saved(generation).await;
        match self.sign_in_kept(restored).await {
            Err(error) if error.unanswered() => {
                tracing::warn!(%error, "saved sign-in was not restored; it will be tried again");
                Ok(())
            }
            result => result,
        }
    }

    async fn complete_login(
        &self,
        tokens: impl Future<Output = Result<Tokens>>,
        cancel: CancellationToken,
        generation: u64,
        request: String,
    ) {
        let result = async {
            let tokens = tokens.await?;
            self.may_sign_in(&tokens, &request, &cancel).await?;
            let _operation = self.inner.operations.write().await;
            if cancel.is_cancelled() || self.generation() != generation {
                return Err(Error::Stale);
            }
            self.emit_for(generation, None, json!({"type":"auth.finalizing"}));
            tokio::select! {
                () = cancel.cancelled() => Err(Error::Stale),
                () = self.inner.shutdown.cancelled() => Err(Error::Closed),
                result = self.finish_login(tokens, generation) => result,
            }
        }
        .await;
        let answer = match result {
            Ok(()) => {
                json!({"type":"auth.result","requestId":request,"operation":"auth.login.start"})
            }
            Err(Error::Closed) => return,
            Err(error) if error.user_facing() && !cancel.is_cancelled() => {
                let mut answer = json!({"type":"auth.error","requestId":request,"operation":"auth.login.start","message":error.text()});
                if matches!(error, Error::NotAllowed(_)) {
                    answer["refused"] = json!(true);
                }
                answer
            }
            Err(_) => {
                json!({"type":"auth.error","requestId":request,"operation":"auth.login.start","message":text!("The sign-in was cancelled.")})
            }
        };
        self.emit_for(
            self.generation(),
            self.identity().map(|identity| identity.user_id),
            answer,
        );
    }

    pub(crate) fn hear_sign_ins(&self) -> mpsc::Receiver<SignIn> {
        let (sender, receiver) = mpsc::channel(1);
        *self
            .inner
            .sign_ins
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(sender);
        receiver
    }

    async fn may_sign_in(
        &self,
        tokens: &Tokens,
        request: &str,
        cancel: &CancellationToken,
    ) -> Result<()> {
        let Some(sign_ins) = self
            .inner
            .sign_ins
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
        else {
            return Ok(());
        };
        let profile: Value = self
            .inner
            .http
            .bearer(Method::GET, "api/me", &tokens.access_token, None)
            .await?;
        let (reply, answer) = oneshot::channel();
        let asking = SignIn {
            user_id: wire::text(&profile, "id")?.to_owned(),
            handle: profile
                .get("handle")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            request_id: request.to_owned(),
            reply,
        };
        sign_ins.send(asking).await.map_err(|_| Error::Closed)?;
        tokio::select! {
            () = cancel.cancelled() => Err(Error::Stale),
            () = self.inner.shutdown.cancelled() => Err(Error::Closed),
            answer = answer => answer.map_err(|_| Error::Stale)?,
        }
    }

    async fn saved_sign_in_returns(&self, generation: u64) -> Result<bool> {
        if !self.inner.restore_pending.load(Ordering::Acquire) {
            return Ok(false);
        }
        self.new_login_interrupt()?;
        let restored = self.restore_saved(generation).await;
        self.sign_in_kept(restored).await?;
        Ok(self.identity().is_some())
    }

    fn new_login_interrupt(&self) -> Result<CancellationToken> {
        let cancel = CancellationToken::new();
        *self
            .inner
            .login_interrupt
            .lock()
            .map_err(|_| Error::Closed)? = cancel.clone();
        Ok(cancel)
    }

    async fn sign_in_kept(&self, result: Result<()>) -> Result<()> {
        let reason = match result {
            Err(Error::AccountDeleted) => "accountDeleted",
            Err(Error::AccountBanned) => "accountBanned",
            Err(Error::SignedOut) if self.deletion_confirmed().await => "accountDeleted",
            Err(Error::SignedOut) => "expired",
            result => return result,
        };
        tracing::warn!(reason, "the sign-in ended");
        if reason == "accountDeleted" {
            self.forget_deleted_account().await?;
        } else {
            self.logout().await?;
        }
        self.emit_for(
            self.generation(),
            None,
            json!({"type":"auth.required","reason":reason}),
        );
        Ok(())
    }

    pub(crate) async fn execute(&self, operation: &str, args: Value) -> Result<BackendReply> {
        match self.dispatch(operation, args).await {
            Err(Error::AccountDeleted) => {
                let _operation = self.inner.operations.write().await;
                self.sign_in_kept(Err(Error::AccountDeleted)).await?;
                Err(Error::Stale)
            }
            Err(Error::UpdateRequired) => {
                self.update_required();
                Err(Error::UpdateRequired)
            }
            result => result,
        }
    }

    pub(crate) fn update_required(&self) {
        if !self.inner.update_required.swap(true, Ordering::AcqRel) {
            self.emit_for(
                self.generation(),
                self.identity().map(|identity| identity.user_id),
                json!({"type":"system.updateRequired"}),
            );
        }
    }

    async fn operation_guard(&self, operation: &str) -> OperationGuard<'_> {
        if is_read_operation(operation) {
            OperationGuard::Read(self.inner.operations.read().await)
        } else {
            OperationGuard::Write(self.inner.operations.write().await)
        }
    }

    async fn dispatch(&self, operation: &str, args: Value) -> Result<BackendReply> {
        if matches!(
            operation,
            "auth.logout" | "auth.login.start" | "auth.login.cancel"
        ) {
            if operation != "auth.login.start"
                && let Some(credentials) = self
                    .inner
                    .credentials
                    .read()
                    .map_err(|_| Error::Closed)?
                    .as_ref()
            {
                credentials.cancel.cancel();
            }
            self.inner
                .login_interrupt
                .lock()
                .map_err(|_| Error::Closed)?
                .cancel();
            self.inner
                .app_login
                .lock()
                .map_err(|_| Error::Closed)?
                .take();
        }
        let before = self.generation();
        let _operation = self.operation_guard(operation).await;
        terminal_connections::check_generation(self, before)?;
        let request = wire::text(&args, "requestId")?.to_owned();
        let mut events = Vec::new();
        let mut answered_later = false;
        match operation {
            "auth.login.start" if self.saved_sign_in_returns(before).await? => {}
            "auth.login.start" => match args.get("browser").and_then(Value::as_str) {
                None => {
                    let oidc = self.oidc()?;
                    let login = oidc.start().await?;
                    self.logout().await?;
                    let cancel = self.new_login_interrupt()?;
                    let generation = self.generation();
                    events.push(json!({"type":"auth.device_code","requestId":request,"userCode":login.user_code,"verificationUri":login.code_page()}));
                    answered_later = true;
                    let this = self.clone();
                    tokio::spawn(async move {
                        let waiting = cancel.clone();
                        let tokens = oidc.poll(login, &waiting);
                        this.complete_login(tokens, cancel, generation, request)
                            .await;
                    });
                }
                Some("system") => {
                    let oidc = self.oidc()?;
                    let loopback = Loopback::bind().await?;
                    let language = sign_in_language(&args);
                    let login = oidc.browser(loopback.redirect_uri(), language).await?;
                    self.logout().await?;
                    let cancel = self.new_login_interrupt()?;
                    let generation = self.generation();
                    events
                        .push(json!({"type":"auth.browser","requestId":request,"url":login.page}));
                    answered_later = true;
                    let this = self.clone();
                    let waiting = cancel.clone();
                    tokio::spawn(async move {
                        let tokens = async {
                            let (answer, stream) = tokio::select! {
                                () = waiting.cancelled() => return Err(Error::Stale),
                                () = this.inner.shutdown.cancelled() => return Err(Error::Closed),
                                () = tokio::time::sleep(SIGN_IN_LIFE) => {
                                    return Err(Error::Text(text!("The sign-in took too long. Try again.")));
                                }
                                answer = loopback.answer(&login) => answer?,
                            };
                            let tokens = oidc.redeem(&login, &answer).await;
                            let outcome = tokens.as_ref().map(|_| ()).map_err(Error::text);
                            loopback::finish(stream, outcome, language).await;
                            tokens
                        };
                        this.complete_login(tokens, cancel, generation, request)
                            .await;
                    });
                }
                Some("app") => {
                    let login = self
                        .oidc()?
                        .browser(APP_REDIRECT, sign_in_language(&args))
                        .await?;
                    self.logout().await?;
                    let cancel = self.new_login_interrupt()?;
                    events
                        .push(json!({"type":"auth.browser","requestId":request,"url":login.page}));
                    answered_later = true;
                    *self.inner.app_login.lock().map_err(|_| Error::Closed)? = Some(AppLogin {
                        login,
                        cancel,
                        generation: self.generation(),
                        until: tokio::time::Instant::now() + SIGN_IN_LIFE,
                        request,
                    });
                }
                Some(_) => return Err(invalid("Unknown sign-in browser.")),
            },
            "auth.login.finish" => {
                let answer = reqwest::Url::parse(wire::text(&args, "url")?)
                    .map_err(|_| invalid("The sign-in answer is not an address."))?;
                let pending = {
                    let mut pending = self.inner.app_login.lock().map_err(|_| Error::Closed)?;
                    if !pending.as_ref().is_some_and(|app| app.login.owns(&answer)) {
                        return Err(invalid("This answer does not belong to the sign-in."));
                    }
                    pending.take().ok_or(Error::Stale)?
                };
                if tokio::time::Instant::now() > pending.until {
                    return Err(Error::Text(text!("The sign-in took too long. Try again.")));
                }
                let oidc = self.oidc()?;
                let this = self.clone();
                tokio::spawn(async move {
                    let tokens = oidc.redeem(&pending.login, &answer);
                    this.complete_login(
                        tokens,
                        pending.cancel,
                        pending.generation,
                        pending.request,
                    )
                    .await;
                });
            }
            "auth.logout" => {
                self.unregister_push_before_sign_out().await;
                self.logout().await?;
                events.push(json!({"type":"auth.required","reason":"signedOut"}));
            }
            "auth.login.cancel" => {
                self.logout().await?;
                events.push(json!({"type":"auth.required","reason":"cancelled"}));
            }
            "auth.deleteAccount" => {
                let credentials = self.credentials()?;
                let profile: Value = self
                    .inner
                    .http
                    .bearer(Method::GET, "api/me", &credentials.token, None)
                    .await?;
                if let Some(page) = profile.get("deletionUri").and_then(Value::as_str) {
                    let page = self.deletion_page(page)?;
                    events.push(json!({"type":"auth.deletion_pending","requestId":request,"confirmationUri":page}));
                    answered_later = true;
                    self.watch_deletion(credentials, request).await;
                } else {
                    let _response: Value = self
                        .inner
                        .http
                        .bearer(Method::DELETE, "api/me", &credentials.token, None)
                        .await?;
                    credentials.cancel.cancel();
                    self.forget_deleted_account().await?;
                    events.push(json!({"type":"auth.required","reason":"accountDeleted"}));
                }
            }
            "auth.deleteAccount.cancel" => {
                self.inner.state.lock().await.deletion = None;
            }
            "auth.refresh" => {
                let refreshed = self.refresh().await;
                self.sign_in_kept(refreshed).await?;
                if let Some(identity) = self.identity() {
                    events.push(self.ready_event(&identity.user_id, identity.enrolled));
                }
            }
            "devices.refresh" => {
                events.extend(self.device_events().await?);
            }
            "devices.reset" => {
                events.extend(self.reset_devices().await?);
            }
            "devices.reset.cancel" => {
                self.cancel_reset(wire::text(&args, "resetId")?).await?;
                events.extend(self.device_events_after_change().await);
            }
            "devices.link.startSelf" => {
                let scanned = args.get("code").and_then(Value::as_str);
                let mut result =
                    json!({"type":"devices.result","requestId":request,"operation":operation});
                let shown = self.start_link(scanned).await?;
                if let Some(shown) = &shown {
                    result["qr"] = json!(qr_code::rows(&shown.link));
                    result["code"] = json!(shown.code);
                }
                events.push(result);
                self.watch_link(shown.is_none()).await;
            }
            "devices.link.offer" => {
                let link = self.offer_link().await?;
                events.push(json!({"type":"devices.result","requestId":request,"operation":operation,"qr":qr_code::rows(&link),"text":link}));
            }
            "devices.link.offer.cancel" => {
                self.cancel_offer().await;
                events.push(json!({"type":"devices.link.offerResolved","outcome":"cancelled"}));
            }
            "devices.link.cancelSelf" => {
                self.cancel_link().await?;
                events.push(json!({"type":"devices.link.selfResolved","outcome":"cancelled"}));
            }
            "devices.link.check" => {
                let label = self.link_label(wire::text(&args, "code")?).await?;
                events.push(json!({"type":"devices.result","requestId":request,"operation":operation,"deviceLabel":label}));
            }
            "devices.link.approve" => {
                let label = self.approve_link(wire::text(&args, "code")?).await?;
                events.push(
                    json!({"type":"devices.link.resolved","deviceLabel":label,"outcome":"approved"}),
                );
                events.extend(self.device_events_after_change().await);
            }
            "devices.revoke" => {
                self.revoke_device(wire::text(&args, "deviceId")?).await?;
                events.extend(self.device_events_after_change().await);
            }
            "devices.recovery.create" => {
                let key = self.create_recovery_key().await?;
                events.push(json!({"type":"devices.result","requestId":request,"operation":operation,"key":key}));
                events.extend(self.device_events_after_change().await);
            }
            "devices.recovery.use" => {
                events.extend(self.use_recovery_key(wire::text(&args, "key")?).await?);
            }
            "push.register" => self.register_push(&args).await?,
            "push.unregister" => self.unregister_push().await?,
            "project.act" => events.extend(self.act_in_project(&args).await?),
            "friends.refresh" => events.push(self.friend_event().await?),
            operation if operation.starts_with("friends.") => {
                events.extend(self.friend_command(operation, &args).await?);
            }
            "session.list" => events.push(self.session_event().await?),
            #[cfg(feature = "host")]
            "session.share" => {
                let id = wire::id(&args, "sessionId")?;
                let expected = wire::id(&args, "expectedRuntimeIncarnationId")?;
                let users = args
                    .get("userIds")
                    .and_then(Value::as_array)
                    .ok_or_else(|| Error::Text(text!("Choose friends to share with.")))?
                    .iter()
                    .map(|value| {
                        value
                            .as_str()
                            .map(str::to_owned)
                            .ok_or_else(|| invalid("Invalid friend identity."))
                    })
                    .collect::<Result<BTreeSet<_>>>()?;
                if let Some(expected_users) =
                    args.get("expectedUserIds").filter(|value| !value.is_null())
                {
                    let expected_users: BTreeSet<String> =
                        serde_json::from_value(expected_users.clone())?;
                    let publication = self
                        .inner
                        .publications
                        .lock()
                        .await
                        .get(&id)
                        .cloned()
                        .ok_or(Error::Stale)?;
                    if publication.info.read().await.shared_with != expected_users {
                        return Err(Error::Text(crate::runtime::sharing_changed()));
                    }
                }
                self.require_trusted_friends(&self.credentials()?, &users)
                    .await?;
                self.set_shares(id, expected, users).await?;
                events.push(self.session_event().await?);
                events.push(session_result(operation, &args));
            }
            "session.leave" => {
                let credentials = self.credentials()?;
                let current = self.current_session(&credentials, &args).await?;
                let _response:Value=self.inner.http.device(Method::DELETE,&format!("api/sessions/{}/members/me",current.id),&credentials,Some(json!({"incarnationId":current.incarnation_id,"expectedRevision":current.authorization_revision}))).await?;
                events.push(self.session_event().await?);
                events.push(session_result(operation, &args));
            }
            "session.unread" => {
                let id = wire::id(&args, "sessionId")?;
                self.mark(Marked::Session(id), args["unread"] == true)
                    .await?;
                events.push(self.session_event().await?);
                events.push(session_result(operation, &args));
            }
            "session.hide" => {
                let credentials = self.credentials()?;
                let current = self.current_session(&credentials, &args).await?;
                let _response: Value = self
                    .inner
                    .http
                    .device(
                        Method::PUT,
                        &format!("api/sessions/{}/hidden", current.id),
                        &credentials,
                        Some(json!({"incarnationId":current.incarnation_id})),
                    )
                    .await?;
                events.push(self.session_event().await?);
                events.push(session_result(operation, &args));
            }
            "session.close" => {
                let credentials = self.credentials()?;
                let current = self.current_session(&credentials, &args).await?;
                let request = Self::close_request(&credentials, &current)?;
                let _response: Value = self
                    .inner
                    .http
                    .device(
                        Method::PUT,
                        &format!("api/sessions/{}/close-request", current.id),
                        &credentials,
                        Some(request),
                    )
                    .await?;
                events.push(self.session_event().await?);
                let mut result = session_result(operation, &args);
                if !current.host_online {
                    result["text"] = json!(format!(
                        "{} is offline. The session closes when it is back.",
                        current.host_name
                    ));
                }
                events.push(result);
            }
            "session.rename" | "session.attachProject" => {
                let credentials = self.credentials()?;
                let current = self.current_session(&credentials, &args).await?;
                let id = current.id;
                if operation == "session.rename" {
                    let _response:Value=self.inner.http.device(Method::PATCH,&format!("api/sessions/{id}"),&credentials,Some(json!({"incarnationId":current.incarnation_id,"expectedRevision":current.authorization_revision,"name":wire::text(&args,"name")?}))).await?;
                } else {
                    let project = args
                        .get("projectId")
                        .and_then(Value::as_str)
                        .map(|project| {
                            Uuid::parse_str(project)
                                .map_err(|_| invalid("Invalid project identity."))
                        })
                        .transpose()?;
                    let history = if let Some(project) = project {
                        self.refresh_project_keys(
                            &credentials,
                            project,
                            false,
                            &mut projects::Lookups::default(),
                        )
                        .await?;
                        self.project_history(&credentials, project).await?
                    } else {
                        String::new()
                    };
                    let choice = Self::project_choice(&credentials, &current, project, &history)?;
                    let _response:Value=self.inner.http.device(Method::PUT,&format!("api/sessions/{id}/project"),&credentials,Some(json!({"incarnationId":current.incarnation_id,"projectId":project,"choice":choice}))).await?;
                }
                events.push(self.session_event().await?);
                events.push(session_result(operation, &args));
            }
            "project.list" => events.push(self.project_list().await?),
            "project.open" => {
                let credentials = self.credentials()?;
                let id = wire::id(&args, "projectId")?;
                let value: Value = self
                    .inner
                    .http
                    .device(
                        Method::GET,
                        &format!("api/projects/{id}"),
                        &credentials,
                        None,
                    )
                    .await?;
                events.push(json!({"type":"project.result","requestId":args["requestId"],"operation":operation,
                    "projectId":id,"project":value["project"],"members":members_with_friend_only(&value)}));
            }
            "project.create"
            | "project.rename"
            | "project.delete"
            | "project.unread"
            | "project.invite"
            | "project.invitation.accept"
            | "project.invitation.reject"
            | "project.removeMember"
            | "project.leave" => {
                self.project_mutation(operation, &args).await?;
                events.push(self.project_list().await?);
                events.push(json!({"type":"project.result","requestId":args["requestId"],"projectId":args.get("projectId"),"operation":operation}));
            }
            _ => return Err(invalid("Unsupported network command.")),
        }
        if !matches!(
            operation,
            "auth.logout" | "auth.login.start" | "auth.login.cancel" | "auth.deleteAccount"
        ) && before != self.generation()
        {
            return Err(Error::Stale);
        }
        Ok(BackendReply {
            generation: self.generation(),
            user_id: self.identity().map(|value| value.user_id),
            events,
            answered_later,
        })
    }

    pub(crate) fn emit_for(&self, generation: u64, user_id: Option<String>, event: Value) {
        let _outcome = self.inner.events.send(BackendEvent {
            generation,
            user_id,
            event,
        });
    }

    pub(crate) fn check_credentials(&self, credentials: &Credentials) -> Result<()> {
        if credentials.generation != self.generation()
            || credentials.cancel.is_cancelled()
            || self.inner.shutdown.is_cancelled()
        {
            return Err(Error::Stale);
        }
        Ok(())
    }

    pub(crate) fn credentials(&self) -> Result<Credentials> {
        let credentials = self
            .inner
            .credentials
            .read()
            .map_err(|_| Error::Closed)?
            .clone()
            .ok_or(Error::SignedOut)?;
        self.check_credentials(&credentials)?;
        Ok(credentials)
    }

    async fn current_session(&self, credentials: &Credentials, args: &Value) -> Result<SessionDto> {
        let id = wire::id(args, "sessionId")?;
        let current: SessionDto = self
            .inner
            .http
            .device(
                Method::GET,
                &format!("api/sessions/{id}"),
                credentials,
                None,
            )
            .await?;
        if current.incarnation_id != wire::id(args, "expectedRuntimeIncarnationId")? {
            return Err(Error::Stale);
        }
        Ok(current)
    }

    pub(crate) async fn mark(&self, marked: Marked, unread: bool) -> Result<()> {
        let credentials = self.credentials()?;
        let path = match marked {
            Marked::Session(id) => format!("api/sessions/{id}/unread"),
            Marked::Project(id) => format!("api/projects/{id}/unread"),
        };
        let method = if unread { Method::PUT } else { Method::DELETE };
        let _response: Value = self
            .inner
            .http
            .device(method, &path, &credentials, None)
            .await?;
        Ok(())
    }

    pub(crate) async fn listed_terminals(&self) -> Result<Vec<super::RemoteSession>> {
        let credentials = self.credentials()?;
        if !credentials.enrolled {
            return Err(Error::EnrollmentRequired);
        }
        let sessions: Vec<SessionDto> = self
            .inner
            .http
            .device(Method::GET, "api/sessions", &credentials, None)
            .await?;
        Ok(sessions
            .into_iter()
            .map(super::RemoteSession::from)
            .filter(|terminal| terminal.owner_user_id == credentials.user_id)
            .collect())
    }

    async fn session_event(&self) -> Result<Value> {
        let credentials = self.credentials()?;
        if !credentials.enrolled {
            return Ok(json!({"type":"network.sessions","sessions":[]}));
        }
        let sessions: Vec<SessionDto> = self
            .inner
            .http
            .device(Method::GET, "api/sessions", &credentials, None)
            .await?;
        if let Ok(mut kept) = self.inner.sessions.lock() {
            *kept = sessions.iter().map(|dto| (dto.id, dto.clone())).collect();
        }
        #[cfg(feature = "host")]
        {
            let owned = {
                let publications = self.inner.publications.lock().await;
                sessions
                    .iter()
                    .filter_map(|dto| Some((Arc::clone(publications.get(&dto.id)?), dto)))
                    .collect::<Vec<_>>()
            };
            for (publication, dto) in owned {
                if publication.changing.load(Ordering::Acquire)
                    || publication.pending_shares.lock().await.is_some()
                {
                    continue;
                }
                let local = {
                    let info = publication.info.read().await;
                    (info.project_id, info.project_sequence)
                };
                let change = self.project_change(&credentials, local, dto).await;
                let mut info = publication.info.write().await;
                if info.incarnation_id != dto.incarnation_id
                    || dto.host_device_id != credentials.keys.device_id
                {
                    continue;
                }
                info.name.clone_from(&dto.name);
                let change = change.filter(|_| (info.project_id, info.project_sequence) == local);
                let (removed, shown) = follow_sharing(&mut info, dto, change);
                let sharing = json!({
                    "type":"network.sharing", "sessionId":dto.id, "incarnationId":dto.incarnation_id,
                    "sharedWith":shown, "projectId":info.project_id, "projectSequence":info.project_sequence
                });
                drop(info);
                let previous = publication.dto.read().await.clone();
                *publication.dto.write().await = dto.clone();
                if removed
                    || previous.authorization_revision != dto.authorization_revision
                    || previous.close_request != dto.close_request
                {
                    publication.invalidate();
                }
                self.emit_for(
                    credentials.generation,
                    Some(credentials.user_id.clone()),
                    sharing,
                );
            }
        }
        Ok(
            json!({"type":"network.sessions","sessions":sessions.into_iter().map(super::RemoteSession::from).collect::<Vec<_>>()}),
        )
    }

    #[cfg(feature = "host")]
    async fn exclude_friend(&self, user: &str) {
        for publication in self.inner.publications.lock().await.values() {
            let mut info = publication.info.write().await;
            if info.project_id.is_none() && info.shared_with.remove(user) {
                *publication.pending_shares.lock().await = Some(info.shared_with.clone());
                drop(info);
                publication.invalidate();
            }
        }
    }

    async fn project_list(&self) -> Result<Value> {
        let credentials = self.credentials()?;
        if !credentials.enrolled {
            return Ok(json!({"type":"projects.snapshot","projects":[],"invitations":[]}));
        }
        let mut projects: Value = self
            .inner
            .http
            .device(Method::GET, "api/projects", &credentials, None)
            .await?;
        self.learn_hidden(&credentials, &mut projects).await;
        projects["type"] = json!("projects.snapshot");
        Ok(projects)
    }

    async fn project_mutation(&self, operation: &str, args: &Value) -> Result<()> {
        let credentials = self.credentials()?;
        let request_id = wire::id(args, "requestId")?;
        let (method, path, body) = match operation {
            "project.create" => (
                Method::POST,
                "api/projects".to_owned(),
                Some(json!({"id":request_id,"name":wire::text(args,"name")?})),
            ),
            "project.invitation.accept" | "project.invitation.reject" => (
                Method::POST,
                format!(
                    "api/projects/invitations/{}/{}",
                    wire::id(args, "invitationId")?,
                    operation.rsplit('.').next().unwrap_or_default()
                ),
                None,
            ),
            other => {
                let id = wire::id(args, "projectId")?;
                match other {
                    "project.rename" => (
                        Method::PATCH,
                        format!("api/projects/{id}"),
                        Some(json!({"name":wire::text(args,"name")?})),
                    ),
                    "project.delete" => (Method::DELETE, format!("api/projects/{id}"), None),
                    "project.unread" => {
                        return self.mark(Marked::Project(id), args["unread"] == true).await;
                    }
                    "project.invite" => {
                        let user = wire::text(args, "userId")?;
                        let keys = self
                            .prepare_project_membership(&credentials, id, Some(user), None)
                            .await?;
                        (
                            Method::POST,
                            format!("api/projects/{id}/invitations"),
                            Some(json!({"id":request_id,"userId":user,"keys":keys})),
                        )
                    }
                    "project.removeMember" => {
                        let user = wire::text(args, "userId")?;
                        let keys = self
                            .prepare_project_membership(&credentials, id, None, Some(user))
                            .await?;
                        (
                            Method::DELETE,
                            format!("api/projects/{id}/members/{user}"),
                            Some(json!({"keys":keys})),
                        )
                    }
                    "project.leave" => {
                        let keys = self
                            .prepare_project_membership(
                                &credentials,
                                id,
                                None,
                                Some(&credentials.user_id),
                            )
                            .await?;
                        (
                            Method::DELETE,
                            format!("api/projects/{id}/members/{}", credentials.user_id),
                            Some(json!({"keys":keys})),
                        )
                    }
                    _ => return Err(invalid("Unsupported project operation.")),
                }
            }
        };
        let (body, project) = if operation == "project.invitation.reject" {
            let (keys, project) = self.leaving_invitation(&credentials, args).await?;
            (Some(json!({ "keys": keys })), Some(project))
        } else {
            (body, wire::id(args, "projectId").ok())
        };
        let signed = body.as_ref().and_then(|body| body.get("keys")).cloned();
        let _response: Value = self
            .inner
            .http
            .device(method, &path, &credentials, body)
            .await?;
        if let (Some(project), Some(signed)) = (project, signed) {
            self.apply_own_state(&credentials, project, &signed).await?;
        }
        Ok(())
    }

    async fn leaving_invitation(
        &self,
        credentials: &Credentials,
        args: &Value,
    ) -> Result<(Value, Uuid)> {
        let list = self.project_list().await?;
        let invitation = wire::text(args, "invitationId")?;
        let project = list["invitations"]
            .as_array()
            .and_then(|items| {
                items
                    .iter()
                    .find(|item| item["id"].as_str() == Some(invitation))
            })
            .and_then(|item| item["projectId"].as_str())
            .ok_or_else(|| Error::Text(text!("This invitation is unavailable.")))?;
        let project = Uuid::parse_str(project).map_err(|_| invalid("Invalid project identity."))?;
        let keys = self
            .prepare_project_membership(credentials, project, None, Some(&credentials.user_id))
            .await?;
        Ok((keys, project))
    }

    #[cfg(feature = "host")]
    pub(crate) async fn publish(
        &self,
        info: LocalPublication,
        requests: mpsc::Sender<HostRequest>,
        output: PublicationOutput,
        attention: PublishedMark,
    ) -> Result<()> {
        let generation = self.generation();
        let _operation = self.inner.operations.read().await;
        terminal_connections::check_generation(self, generation)?;
        let credentials = self.credentials()?;
        if !credentials.enrolled {
            return Err(Error::EnrollmentRequired);
        }
        if let Some(project) = info.project_id {
            self.refresh_project_keys(
                &credentials,
                project,
                false,
                &mut projects::Lookups::default(),
            )
            .await?;
        }
        if let Some(publication) = self.inner.publications.lock().await.get(&info.session_id) {
            if publication.info.read().await.incarnation_id != info.incarnation_id {
                return Err(Error::Stale);
            }
            return Ok(());
        }
        let body = publication_body(&info, &credentials.keys.device_id, info.project_id);
        let mut dto: SessionDto = self
            .inner
            .http
            .device(Method::POST, "api/sessions", &credentials, Some(body))
            .await?;
        if info.project_id.is_none()
            && dto.shared_with.iter().cloned().collect::<BTreeSet<_>>() != info.shared_with
        {
            dto=self.inner.http.device(Method::PUT,&format!("api/sessions/{}/members",info.session_id),&credentials,Some(json!({"incarnationId":info.incarnation_id,"expectedRevision":dto.authorization_revision,"userIds":info.shared_with}))).await?;
        }
        self.check_credentials(&credentials)?;
        let publication = Arc::new(terminal_connections::Publication::new(
            info, requests, output, attention, dto,
        ));
        self.inner.publications.lock().await.insert(
            publication.info.read().await.session_id,
            Arc::clone(&publication),
        );
        terminal_connections::spawn_host(self.clone(), publication, credentials);
        Ok(())
    }

    #[cfg(feature = "host")]
    pub(crate) async fn unpublish(&self, id: Uuid) -> Result<()> {
        let generation = self.generation();
        let draining = self.inner.publications.lock().await.get(&id).cloned();
        if let Some(publication) = draining {
            let _drained =
                tokio::time::timeout(Duration::from_secs(12), publication.drained.cancelled())
                    .await;
        }
        let _operation = self.inner.operations.read().await;
        terminal_connections::check_generation(self, generation)?;
        let publication = self.inner.publications.lock().await.get(&id).cloned();
        if let Some(publication) = publication {
            publication.cancel.cancel();
            publication.invalidate();
            let info = publication.info.read().await.clone();
            self.delete_session(id, info.incarnation_id).await?;
            let mut publications = self.inner.publications.lock().await;
            if publications
                .get(&id)
                .is_some_and(|current| Arc::ptr_eq(current, &publication))
            {
                publications.remove(&id);
            }
        }
        Ok(())
    }

    pub(crate) async fn end_hosted(&self, id: Uuid, incarnation: Uuid) -> Result<()> {
        let generation = self.generation();
        let _operation = self.inner.operations.read().await;
        terminal_connections::check_generation(self, generation)?;
        self.delete_session(id, incarnation).await
    }

    async fn delete_session(&self, id: Uuid, incarnation: Uuid) -> Result<()> {
        let credentials = self.credentials()?;
        let _response: Value = self
            .inner
            .http
            .device(
                Method::DELETE,
                &format!("api/sessions/{id}?incarnationId={incarnation}"),
                &credentials,
                None,
            )
            .await?;
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn assume_identity(&self, identity: Identity) {
        let mut keys = DeviceKeys::generate().expect("device keys");
        keys.device_id = identity.device_id;
        *self.inner.credentials.write().expect("credentials") = Some(Credentials {
            user_id: identity.user_id,
            display_name: identity.display_name,
            handle: String::new(),
            token: Zeroizing::new(String::new()),
            keys: Arc::new(keys),
            enrolled: identity.enrolled,
            notice: None,
            generation: self.generation(),
            cancel: CancellationToken::new(),
        });
        self.inner.identity_settled.store(true, Ordering::Release);
    }

    #[cfg(feature = "host")]
    async fn set_shares(&self, id: Uuid, incarnation: Uuid, users: BTreeSet<String>) -> Result<()> {
        let publication = self
            .inner
            .publications
            .lock()
            .await
            .get(&id)
            .cloned()
            .ok_or_else(|| Error::Text(crate::runtime::hosted_elsewhere()))?;
        if publication.info.read().await.incarnation_id != incarnation {
            return Err(Error::Stale);
        }
        let credentials = self.credentials()?;
        let previous = publication
            .info
            .read()
            .await
            .shared_with
            .intersection(
                &publication
                    .dto
                    .read()
                    .await
                    .shared_with
                    .iter()
                    .cloned()
                    .collect(),
            )
            .cloned()
            .collect::<BTreeSet<_>>();
        publication.changing.store(true, Ordering::Release);
        publication.invalidate();
        publication.info.write().await.shared_with = users.clone();
        *publication.pending_shares.lock().await = Some(users.clone());
        let result=async {
            let current:SessionDto=self.inner.http.device(Method::GET,&format!("api/sessions/{id}"),&credentials,None).await?;
            if current.incarnation_id != incarnation { return Err(Error::Stale); }
            if current.shared_with.iter().cloned().collect::<BTreeSet<_>>() == users { return Ok(current); }
            if !users.is_subset(&previous) && (current.authorization_revision != publication.dto.read().await.authorization_revision
                || current.shared_with.iter().cloned().collect::<BTreeSet<_>>() != previous) {
                return Err(Error::Backend { status: 409, message: text!("The sharing of this session changed. Refresh before you add people."), limit: None });
            }
            self.inner.http.device::<SessionDto>(Method::PUT,&format!("api/sessions/{id}/members"),&credentials,Some(json!({"incarnationId":incarnation,"expectedRevision":current.authorization_revision,"userIds":users}))).await
        }.await;
        if let Ok(dto) = &result {
            *publication.dto.write().await = dto.clone();
            *publication.pending_shares.lock().await = None;
        } else if matches!(
            &result,
            Err(Error::Backend {
                status: 400 | 401 | 403 | 404 | 409,
                ..
            })
        ) {
            let retained = previous
                .intersection(&users)
                .cloned()
                .collect::<BTreeSet<_>>();
            *publication.pending_shares.lock().await =
                (retained != previous).then_some(retained.clone());
            publication.info.write().await.shared_with = retained;
        }
        publication.changing.store(false, Ordering::Release);
        publication.refresh.notify_one();
        result.map(|_| ())
    }

    #[cfg(feature = "host")]
    async fn reconcile_shares(&self) -> Result<()> {
        let publications = self
            .inner
            .publications
            .lock()
            .await
            .values()
            .cloned()
            .collect::<Vec<_>>();
        for publication in publications {
            let pending = publication.pending_shares.lock().await.clone();
            if let Some(users) = pending {
                let info = publication.info.read().await.clone();
                self.set_shares(info.session_id, info.incarnation_id, users)
                    .await?;
                let credentials = self.credentials()?;
                let event = self.session_event().await?;
                self.emit_for(credentials.generation, Some(credentials.user_id), event);
            }
        }
        Ok(())
    }

    #[cfg(feature = "host")]
    async fn review_access(&self) -> Result<()> {
        for publication in self.inner.publications.lock().await.values() {
            publication.invalidate();
        }
        Ok(())
    }

    pub(crate) fn channel_keys(
        &self,
        credentials: &Credentials,
    ) -> Result<Arc<terminal_connections::ChannelKeys>> {
        let kept = self
            .inner
            .channel_keys
            .lock()
            .map_err(|_| Error::Closed)?
            .as_ref()
            .filter(|keys| keys.belongs_to(credentials.keys.signing_public()))
            .map(Arc::clone);
        if let Some(keys) = kept {
            return Ok(keys);
        }
        let keys = Arc::new(terminal_connections::ChannelKeys::new(
            credentials.keys.signing_pkcs8(),
            credentials.keys.signing_public(),
        )?);
        *self.inner.channel_keys.lock().map_err(|_| Error::Closed)? = Some(Arc::clone(&keys));
        Ok(keys)
    }

    pub(crate) fn peers(
        &self,
        credentials: &Credentials,
    ) -> Result<Arc<terminal_connections::Peers>> {
        let keys = self.channel_keys(credentials)?;
        let mut peers = self.inner.peers.lock().map_err(|_| Error::Closed)?;
        if let Some(kept) = peers.as_ref().filter(|kept| kept.uses(&keys)) {
            return Ok(Arc::clone(kept));
        }
        let fresh = terminal_connections::Peers::new(keys);
        *peers = Some(Arc::clone(&fresh));
        drop(peers);
        Ok(fresh)
    }

    pub(crate) async fn known_session(
        &self,
        credentials: &Credentials,
        id: Uuid,
    ) -> Result<(SessionDto, bool)> {
        let kept = self
            .inner
            .sessions
            .lock()
            .map_err(|_| Error::Closed)?
            .get(&id)
            .cloned();
        match kept {
            Some(dto) => Ok((dto, true)),
            None => Ok((self.fetch_session(credentials, id).await?, false)),
        }
    }

    pub(crate) async fn fetch_session(
        &self,
        credentials: &Credentials,
        id: Uuid,
    ) -> Result<SessionDto> {
        let dto: SessionDto = self
            .inner
            .http
            .device(
                Method::GET,
                &format!("api/sessions/{id}"),
                credentials,
                None,
            )
            .await?;
        if let Ok(mut kept) = self.inner.sessions.lock() {
            kept.insert(id, dto.clone());
        }
        Ok(dto)
    }

    pub(crate) async fn connect_remote(&self, id: Uuid) -> Result<RemoteConnection> {
        let generation = self.generation();
        terminal_connections::check_generation(self, generation)?;
        self.renew_token().await?;
        let credentials = self.credentials()?;
        if credentials.generation != generation {
            return Err(Error::Stale);
        }
        terminal_connections::connect_remote(self.clone(), credentials, id).await
    }

    pub(crate) async fn ask_computer(&self, device: &str, request: Value) -> Result<Value> {
        terminal_connections::ask_computer(self, device, request).await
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

fn is_read_operation(operation: &str) -> bool {
    matches!(
        operation,
        "friends.refresh"
            | "push.register"
            | "push.unregister"
            | "project.list"
            | "project.open"
            | "project.act"
            | "project.create"
            | "project.rename"
            | "project.delete"
            | "project.unread"
            | "project.invite"
            | "project.invitation.accept"
            | "project.invitation.reject"
            | "project.removeMember"
            | "project.leave"
            | "session.list"
            | "session.share"
            | "session.leave"
            | "session.unread"
            | "session.hide"
            | "session.close"
            | "session.rename"
            | "session.attachProject"
    )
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

/// The server can narrow `shared_with` but cannot add recipients to it.
#[cfg(feature = "host")]
fn follow_sharing(
    info: &mut LocalPublication,
    dto: &SessionDto,
    change: Option<(Option<Uuid>, u64)>,
) -> (bool, BTreeSet<String>) {
    if let Some((project, sequence)) = change {
        if info.project_id != project {
            info.shared_with.clear();
        }
        info.project_id = project;
        info.project_sequence = sequence;
    }
    let reported = dto.shared_with.iter().cloned().collect::<BTreeSet<_>>();
    let removed = !info.shared_with.is_subset(&reported);
    info.shared_with.retain(|user| reported.contains(user));
    let shown = if info.project_id.is_some() && info.project_id == dto.project_id {
        reported
    } else {
        info.shared_with.clone()
    };
    (removed, shown)
}

#[cfg(feature = "host")]
pub(crate) fn publication_body(
    info: &LocalPublication,
    device_id: &str,
    project: Option<Uuid>,
) -> Value {
    json!({
        "id": info.session_id,
        "incarnationId": info.incarnation_id,
        "name": info.name,
        "hostDeviceId": device_id,
        "hostName": host_label(),
        "projectId": project,
        "restoredFrom": info.restored_from,
        "dosi": info.dosi,
    })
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
fn sign_in_language(args: &Value) -> crate::text::Language {
    args.get("language")
        .and_then(Value::as_str)
        .map_or_default(crate::text::Language::of)
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Marked {
    Session(Uuid),
    Project(Uuid),
}

fn session_result(operation: &str, args: &Value) -> Value {
    json!({"type":"session.result","requestId":args["requestId"],"sessionId":args["sessionId"],"operation":operation})
}

fn members_with_friend_only(detail: &Value) -> Value {
    let mut members = detail["members"].clone();
    for member in members.as_array_mut().into_iter().flatten() {
        let sessions = detail["friendOnly"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|entry| entry["userId"] == member["userId"])
            .and_then(|entry| entry["terminals"].as_u64())
            .unwrap_or(0);
        member["friendOnlyTerminals"] = json!(sessions);
    }
    members
}

mod account;
pub(crate) use account::DELETION_LIFE;
mod device_identity;
mod enrollment;
mod friends;
pub(crate) use friends::shareable;
mod notifications;
mod projects;
#[cfg(test)]
pub(crate) use projects::NotesServer;
pub(crate) use projects::{NoteWrite, NotesPage, ProjectMember};
mod push;
mod recovery;
mod session_close;
#[cfg(feature = "host")]
pub(crate) use session_close::close_signature_holds;
mod session_projects;
#[cfg(test)]
mod tests;
