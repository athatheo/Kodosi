//! Signing in with the system browser, the app's own page or a code, and with what this device saved.

use std::{
    sync::{Arc, MutexGuard, PoisonError},
    time::Duration,
};

use reqwest::Method;
use serde_json::Value;
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use super::{
    BackendClient,
    account::{Account, SavedSignIn, Waits},
    pass::Over,
};
use crate::{
    EventBody,
    identity::{
        keys::DeviceKeys,
        loopback::{self, Loopback},
        oidc::{APP_REDIRECT, BrowserLogin, Tokens},
        storage::Secrets,
    },
    network::{AccountNews, Error, Result, http::Credentials, invalid, wire},
    protocol::{ErrorCause, SignInBrowser},
    text::Text,
};

pub(crate) const SIGN_IN_LIFE: Duration = Duration::from_mins(15);

/// Asks the owner in the app whether this account may sign in here.
pub(crate) struct SignIn {
    pub(crate) user_id: String,
    pub(crate) handle: String,
    pub(crate) request_id: String,
    pub(crate) reply: oneshot::Sender<Result<()>>,
}

/// The sign-in that runs. A new one, a cancel and a sign-out end it together with its page.
pub(super) struct SigningIn {
    pub(super) cancel: CancellationToken,
    pub(super) page: Option<AppLogin>,
}

/// A sign-in page that the app shows itself.
pub(super) struct AppLogin {
    login: BrowserLogin,
    account: Arc<Account>,
    until: tokio::time::Instant,
    request: String,
}

impl BackendClient {
    pub(super) fn signing_in(&self) -> MutexGuard<'_, SigningIn> {
        self.inner
            .signing_in
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn stop_signing_in(&self) {
        let mut signing_in = self.signing_in();
        signing_in.cancel.cancel();
        signing_in.page = None;
    }

    /// Ends the sign-in that runs. The new one gets the token that is returned.
    pub(super) fn sign_in_anew(&self) -> CancellationToken {
        let mut signing_in = self.signing_in();
        signing_in.cancel.cancel();
        *signing_in = SigningIn {
            cancel: self.inner.shutdown.child_token(),
            page: None,
        };
        signing_in.cancel.clone()
    }

    pub(super) async fn restore_saved(&self, account: &Arc<Account>) -> Result<()> {
        self.still(account)?;
        if self.identity().is_some() || account.state().saved == SavedSignIn::Settled {
            return Ok(());
        }
        let cancel = self.signing_in().cancel.clone();
        if !account.pass.has_tokens() && !self.load_saved(account, &cancel).await? {
            account.state().saved = SavedSignIn::Settled;
            self.emit_now(AccountNews::Changed);
            return Ok(());
        }
        let restored = async {
            let who = |token: Zeroizing<String>| async move { self.profile(&token).await };
            let profile = account.pass.show(who).await?;
            self.enter(account, &profile, &cancel).await
        }
        .await;
        match &restored {
            Ok(()) => {
                account.state().saved = SavedSignIn::Settled;
                self.emit_now(AccountNews::Changed);
            }
            Err(error) => {
                if let Some(reason) = waits_for(error) {
                    self.waits(account, reason);
                }
            }
        }
        restored
    }

    /// Takes the tokens that this device saved. Says whether there are any.
    async fn load_saved(&self, account: &Account, cancel: &CancellationToken) -> Result<bool> {
        let loading = |store: &Secrets| store.load("tokens");
        let saved = match self.inner.secrets.run(cancel.clone(), loading).await {
            Ok(Some(saved)) => saved,
            Ok(None) => return Ok(false),
            Err(error) => {
                if !matches!(error, Error::Busy | Error::Stale | Error::Closed) {
                    self.waits(account, Waits::Keys);
                }
                return Err(error);
            }
        };
        let Ok(tokens) = serde_json::from_str(&saved) else {
            tracing::warn!("the saved sign-in is damaged; a new sign-in replaces it");
            account.pass.end(Over::Ended);
            return Err(Error::SignedOut);
        };
        account.pass.take(tokens, true);
        Ok(true)
    }

    fn waits(&self, account: &Account, reason: Waits) {
        if reason == Waits::Update {
            self.update_required();
        }
        let waits = SavedSignIn::Waits(Some(reason));
        if std::mem::replace(&mut account.state().saved, waits) != waits {
            self.emit_now(AccountNews::Changed);
        }
    }

    pub(crate) fn saved_sign_in(&self) -> SavedSignIn {
        self.account().state().saved
    }

    /// Signs in the person of this `profile`, whose tokens the pass of the account holds.
    async fn enter(
        &self,
        account: &Arc<Account>,
        profile: &Value,
        cancel: &CancellationToken,
    ) -> Result<()> {
        let user = wire::text(profile, "id")?.to_owned();
        self.still(account)?;
        let secrets = &self.inner.secrets;
        let key_user = user.clone();
        let keys = secrets
            .run(cancel.clone(), move |store| {
                DeviceKeys::load_or_create(store, &key_user)
            })
            .await?;
        account.pass.keep().await?;
        let credentials = Credentials {
            http: Arc::clone(&self.inner.http),
            account: Arc::clone(account),
            user_id: user,
            display_name: profile
                .get("displayName")
                .and_then(Value::as_str)
                .unwrap_or("You")
                .to_owned(),
            keys: Arc::new(keys),
            enrolled: false,
            notice: None,
        };
        if cancel.is_cancelled() {
            return Err(Error::Stale);
        }
        self.sign_in(credentials.clone())?;
        self.ensure_enrolled().await?;
        for event in self.enrollment_events().await? {
            self.emit_as(&credentials, event);
        }
        if self.credentials()?.enrolled {
            self.emit_as(&credentials, self.session_event().await?);
        }
        Ok(())
    }

    pub(super) async fn complete_login(
        &self,
        account: Arc<Account>,
        tokens: impl Future<Output = Result<Tokens>>,
        cancel: CancellationToken,
        request: String,
    ) {
        let complete = async {
            self.still(&account)?;
            let tokens = tokens.await?;
            self.still(&account)?;
            let profile = self.profile(&tokens.access_token).await?;
            self.may_sign_in(&profile, &request).await?;
            let _operation = self.inner.operations.write().await;
            self.still(&account)?;
            self.emit_now(AccountNews::Finishing);
            account.pass.take(tokens, false);
            self.enter(&account, &profile, &cancel).await
        };
        let result = tokio::select! {
            biased;
            () = cancel.cancelled() => Err(Error::Stale),
            () = account.lifetime.cancelled() => Err(Error::Stale),
            result = complete => result,
        };
        if self.inner.shutdown.is_cancelled() || matches!(result, Err(Error::Closed)) {
            return;
        }
        let operation = "auth.login.start";
        let answer = match result {
            Ok(()) => EventBody::done(&request, operation),
            Err(error) if error.user_facing() && !cancel.is_cancelled() => {
                let declined = matches!(error, Error::NotAllowed(_));
                let cause = declined.then_some(ErrorCause::Declined);
                EventBody::failed(&request, operation, error.text(), cause)
            }
            Err(_) => EventBody::failed(&request, operation, sign_in_cancelled(), None),
        };
        self.emit_now(answer);
    }

    pub(crate) fn hear_sign_ins(&self) -> mpsc::Receiver<SignIn> {
        let (sender, receiver) = mpsc::channel(1);
        *self
            .inner
            .sign_ins
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(sender);
        receiver
    }

    async fn profile(&self, token: &str) -> Result<Value> {
        let http = &self.inner.http;
        http.bearer(Method::GET, "api/me", token, Value::Null).await
    }

    async fn may_sign_in(&self, profile: &Value, request: &str) -> Result<()> {
        let Some(sign_ins) = self
            .inner
            .sign_ins
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
        else {
            return Ok(());
        };
        let (reply, answer) = oneshot::channel();
        let asking = SignIn {
            user_id: wire::text(profile, "id")?.to_owned(),
            handle: profile
                .get("handle")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            request_id: request.to_owned(),
            reply,
        };
        sign_ins.send(asking).await.map_err(|_| Error::Closed)?;
        answer.await.map_err(|_| Error::Stale)?
    }

    /// Signs the old account out only once the sign-in service showed its page or its code. The
    /// new account is the one that the answer signs in.
    async fn challenge<T>(
        &self,
        cancel: &CancellationToken,
        prepare: impl Future<Output = Result<T>>,
    ) -> Result<(T, Arc<Account>)> {
        let challenge = cancel
            .run_until_cancelled(prepare)
            .await
            .ok_or(Error::Stale)??;
        // Finish retiring the old account even if cancelled during cleanup.
        self.logout().await?;
        if cancel.is_cancelled() {
            return Err(Error::Stale);
        }
        Ok((challenge, self.account()))
    }

    /// The page for the person, unless the saved sign-in came back.
    pub(super) async fn start_login(
        &self,
        browser: Option<SignInBrowser>,
        language: Option<&str>,
        request: &str,
        cancel: CancellationToken,
    ) -> Result<Option<AccountNews>> {
        let before = self.account();
        if before.state().saved != SavedSignIn::Settled {
            let restored = cancel
                .run_until_cancelled(self.restore_saved(&before))
                .await
                .ok_or(Error::Stale)?;
            match restored {
                Ok(()) if self.identity().is_some() => return Ok(None),
                // The new sign-in takes the place of one that is over, or that the server refuses.
                Err(error) if Over::of(&error).is_none() && !error.refuses_token() => {
                    return Err(error);
                }
                _ => {}
            }
        }
        let oidc = &self.inner.oidc;
        let this = self.clone();
        let request = request.to_owned();
        let listener = match browser {
            None => {
                let (login, account) = self.challenge(&cancel, oidc.start()).await?;
                let page = AccountNews::Page {
                    address: login.code_page(),
                    code: Some(login.user_code.clone()),
                };
                tokio::spawn(async move {
                    let tokens = this.inner.oidc.poll(login);
                    this.complete_login(account, tokens, cancel, request).await;
                });
                return Ok(Some(page));
            }
            Some(SignInBrowser::System) => Some(Loopback::bind().await?),
            Some(SignInBrowser::App) => None,
        };
        let redirect = listener
            .as_ref()
            .map_or(APP_REDIRECT, Loopback::redirect_uri);
        let language = language.map_or_default(crate::text::Language::of);
        let (login, account) = self
            .challenge(&cancel, oidc.browser(redirect, language))
            .await?;
        let page = AccountNews::Page {
            address: login.page.clone(),
            code: None,
        };
        if let Some(listener) = listener {
            tokio::spawn(async move {
                let tokens = async {
                    let (answer, stream) =
                        tokio::time::timeout(SIGN_IN_LIFE, listener.answer(&login))
                            .await
                            .map_err(|_| took_too_long())??;
                    let tokens = this.inner.oidc.redeem(&login, &answer).await;
                    let outcome = tokens.as_ref().map(|_| ()).map_err(Error::text);
                    loopback::finish(stream, outcome, language).await;
                    tokens
                };
                this.complete_login(account, tokens, cancel, request).await;
            });
        } else {
            let mut signing_in = self.signing_in();
            if cancel.is_cancelled() {
                return Err(Error::Stale);
            }
            signing_in.page = Some(AppLogin {
                login,
                account,
                until: tokio::time::Instant::now() + SIGN_IN_LIFE,
                request,
            });
        }
        Ok(Some(page))
    }

    /// Takes the address that the page of the app ended with.
    pub(super) fn finish_app_login(&self, answer: &str) -> Result<()> {
        let answer = reqwest::Url::parse(answer)
            .map_err(|_| invalid("The sign-in answer is not an address."))?;
        let (page, cancel) = {
            let mut signing_in = self.signing_in();
            let page = signing_in.page.take_if(|page| page.login.owns(&answer));
            let page =
                page.ok_or_else(|| invalid("This answer does not belong to the sign-in."))?;
            (page, signing_in.cancel.clone())
        };
        if tokio::time::Instant::now() > page.until {
            // The try is over. Whoever began it hears so, and the page does not wait for an answer.
            let error = took_too_long();
            let over = EventBody::failed(&page.request, "auth.login.start", error.text(), None);
            self.emit_now(over);
            return Err(error);
        }
        let this = self.clone();
        tokio::spawn(async move {
            let tokens = this.inner.oidc.redeem(&page.login, &answer);
            this.complete_login(page.account, tokens, cancel, page.request)
                .await;
        });
        Ok(())
    }
}

/// What the saved sign-in waits for after this failure, unless it is over.
const fn waits_for(error: &Error) -> Option<Waits> {
    Some(match error {
        Error::UpdateRequired => Waits::Update,
        Error::Dns | Error::Unreachable | Error::Timeout | Error::Dropped => Waits::Offline,
        Error::Stale | Error::Closed => return None,
        _ if Over::of(&error).is_some() => return None,
        _ => Waits::Server,
    })
}

pub(super) fn sign_in_cancelled() -> Text {
    text!("The sign-in was cancelled.")
}

fn took_too_long() -> Error {
    Error::Text(text!("The sign-in took too long. Try again."))
}
