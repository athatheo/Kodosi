//! The person's friends: the signed list, how it syncs, and whom this device trusts.

use serde::Deserialize;

use super::{
    BTreeSet, BackendClient, Credentials, Error, EventBody, IdentityBundle, Method, Result, Uuid,
    json,
};
use crate::{
    hex::hex,
    identity::{
        friends::{Chain, Friend, FriendList, Head, Newest, SignedFriendList, broken},
        pins::Root,
        recovery::is_recovery_device,
    },
    network::new_identity,
    protocol::{FriendEntry, FriendIdentityState, FriendRequestEntry},
};

mod changes;

#[cfg(feature = "host")]
const MISS_WAIT: std::time::Duration = std::time::Duration::from_secs(30);
#[cfg(feature = "host")]
const MOST_MISSES: usize = 64;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredLists {
    revision: u64,
    lists: Vec<SignedFriendList>,
}

impl BackendClient {
    async fn kept_friends(&self, credentials: &Credentials) -> Result<Option<FriendList>> {
        let kept = self.inner.kept.lock().await;
        kept.friend_lists.get(&credentials.user_id)
    }

    async fn keep_friends(&self, credentials: &Credentials, list: SignedFriendList) -> Result<()> {
        let mut kept = self.inner.kept.lock().await;
        kept.friend_lists.put(&credentials.user_id, list)
    }

    async fn stored_friends(
        &self,
        credentials: &Credentials,
        after: Option<u64>,
    ) -> Result<Option<StoredLists>> {
        let path = after.map_or_else(
            || "api/me/friend-list".to_owned(),
            |after| format!("api/me/friend-list?after={after}"),
        );
        match credentials.device().get(&path).await {
            Ok(stored) => Ok(Some(stored)),
            Err(Error::Backend { status: 404, .. }) => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub(super) async fn sync_friends(
        &self,
        credentials: &Credentials,
    ) -> Result<(FriendList, Head)> {
        let _friends = self.inner.friends_sync.lock().await;
        self.sync_friends_locked(credentials).await
    }

    async fn sync_friends_locked(&self, credentials: &Credentials) -> Result<(FriendList, Head)> {
        for _ in 0..3 {
            match self.follow_friends(credentials).await {
                Err(Error::Backend { status: 409, .. }) => {}
                result => return result,
            }
        }
        Err(Error::Busy)
    }

    async fn follow_friends(&self, credentials: &Credentials) -> Result<(FriendList, Head)> {
        let user = &credentials.user_id;
        let kept = self.inner.kept.lock().await.friend_lists.signed(user);
        let kept_head = kept
            .as_ref()
            .map(|kept| FriendList::read(kept, user))
            .transpose()?;
        let stored = self
            .stored_friends(
                credentials,
                kept_head
                    .as_ref()
                    .map(|(_, head)| head.revision.saturating_sub(1)),
            )
            .await?;
        let Some(mut stored) = stored else {
            return match kept_head {
                Some((list, head)) => self.put_friends(credentials, list, &head, 0).await,
                None => Ok((FriendList::new(user), Head::default())),
            };
        };
        if kept_head
            .as_ref()
            .is_some_and(|(_, head)| stored.revision < head.revision)
        {
            return Err(broken());
        }
        let bundle = credentials.bundle(user).await?;
        let own = self.verify_bundle(&bundle, None).await?;
        let removed = self.pins()?.revoked(user);
        let mut chain = Chain::new(user, &own.devices, &removed);
        if let Some(kept) = kept {
            chain.anchor(kept)?;
        }
        loop {
            let more = !stored.lists.is_empty();
            for signed in stored.lists {
                chain.follow(signed)?;
            }
            if !more || chain.revision() >= stored.revision {
                break;
            }
            stored = self
                .stored_friends(credentials, Some(chain.revision()))
                .await?
                .ok_or(Error::Busy)?;
        }
        match chain.end()? {
            Newest::Signed(list, head, signed) => {
                if kept_head.is_none_or(|(_, kept)| kept != head) {
                    self.keep_friends(credentials, signed).await?;
                }
                Ok((list, head))
            }
            Newest::Resign(list, head) => {
                let expected = head.revision;
                self.put_friends(credentials, list, &head, expected).await
            }
        }
    }

    async fn put_friends(
        &self,
        credentials: &Credentials,
        mut list: FriendList,
        on: &Head,
        expected: u64,
    ) -> Result<(FriendList, Head)> {
        let (signed, head) = list.sign(
            on,
            &credentials.keys.device_id,
            credentials.keys.signing_key(),
        )?;
        credentials.device().tell(Method::PUT, "api/me/friend-list", json!({"expectedRevision":expected,"revision":head.revision,"body":signed.body,"signature":signed.signature}))
            .await?;
        self.keep_friends(credentials, signed).await?;
        Ok((list, head))
    }

    async fn change_friends(
        &self,
        credentials: &Credentials,
        change: impl Fn(&mut FriendList) -> bool,
    ) -> Result<FriendList> {
        let _friends = self.inner.friends_sync.lock().await;
        for _ in 0..3 {
            let (mut list, head) = self.sync_friends_locked(credentials).await?;
            if !change(&mut list) {
                return Ok(list);
            }
            let expected = head.revision;
            match self.put_friends(credentials, list, &head, expected).await {
                Err(Error::Backend { status: 409, .. }) => {}
                result => return result.map(|(list, _)| list),
            }
        }
        Err(Error::Busy)
    }

    pub(super) async fn resign_friends(&self, credentials: &Credentials) -> Result<()> {
        let _friends = self.inner.friends_sync.lock().await;
        let (list, head) = self.sync_friends_locked(credentials).await?;
        if head.revision > 0 {
            let expected = head.revision;
            self.put_friends(credentials, list, &head, expected).await?;
        }
        Ok(())
    }

    pub(super) async fn relist_friends(&self, credentials: &Credentials) -> Result<()> {
        let (friends, requests) = friend_directory(credentials).await?;
        let friends = friends
            .into_iter()
            .map(|friend| (friend.user_id, friend.handle));
        let asked = requests.outgoing.into_iter();
        let people = friends
            .chain(asked.map(|person| (person.user_id, person.handle)))
            .collect::<Vec<_>>();
        self.change_friends(credentials, |list| {
            let before = list.friends.len();
            for (user, handle) in &people {
                list.friends.entry(user.clone()).or_insert_with(|| Friend {
                    handle: handle.to_ascii_lowercase(),
                    root: None,
                    verified: false,
                });
            }
            list.friends.len() != before
        })
        .await?;
        self.forget_relist()
    }

    pub(super) fn mark_relist(&self, credentials: &Credentials) -> Result<()> {
        Ok(kodosi_os::fs::write_private(
            &self.relist_marker(),
            &relist_mark(credentials),
        )?)
    }

    pub(super) fn forget_relist(&self) -> Result<()> {
        match std::fs::remove_file(self.relist_marker()) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        }
    }

    fn relist_pending(&self, credentials: &Credentials) -> Result<bool> {
        if std::fs::read(self.relist_marker()).ok() != Some(relist_mark(credentials)) {
            return Ok(false);
        }
        let alone = {
            let pins = self.pins()?;
            pins.devices(&credentials.user_id)
                .all(|device| *device == credentials.keys.device_id || is_recovery_device(device))
        };
        if !alone {
            self.forget_relist()?;
        }
        Ok(alone)
    }

    fn relist_marker(&self) -> std::path::PathBuf {
        self.inner.config.data_root.join("network/relist-friends")
    }

    /// The identity that this person's list of friends has for a friend, unless it was replaced.
    pub(super) async fn recorded_root(
        &self,
        credentials: &Credentials,
        user_id: &str,
    ) -> Result<Option<Root>> {
        let trusted = !credentials.account.identity_changed(user_id);
        Ok(self
            .kept_friends(credentials)
            .await?
            .filter(|_| trusted)
            .and_then(|list| list.friends.get(user_id).and_then(Friend::root)))
    }

    /// The identity that this person trusts for a friend. The first one that this device sees of a
    /// friend is fixed for all devices of this person.
    pub(super) async fn friend_root(
        &self,
        credentials: &Credentials,
        user_id: &str,
        bundle: &IdentityBundle,
    ) -> Result<Root> {
        let root = self.fixed_root(credentials, user_id, bundle).await?;
        if bundle.root()? == root {
            return Ok(root);
        }
        let mut state = credentials.account.state();
        state.identities.remove(user_id);
        let newly = state.changed_friends.insert(user_id.to_owned());
        drop(state);
        if newly {
            self.inner.friends_changed.notify_one();
        }
        Err(new_identity())
    }

    async fn fixed_root(
        &self,
        credentials: &Credentials,
        user_id: &str,
        bundle: &IdentityBundle,
    ) -> Result<Root> {
        let list = match self.kept_friends(credentials).await? {
            Some(list) if list.friends.contains_key(user_id) => list,
            _ => self.sync_friends(credentials).await?.0,
        };
        let friend = list.friends.get(user_id).ok_or_else(|| {
            Error::Trust(text!(
                "Trust the identity of this friend in Friends before you share or connect."
            ))
        })?;
        if let Some(root) = friend.root() {
            return Ok(root);
        }
        let pinned = self.pins()?.root(user_id);
        let root = match pinned {
            Some(root) => root,
            None => bundle.root()?,
        };
        let recorded = self
            .change_friends(credentials, |list| {
                list.friends
                    .get_mut(user_id)
                    .filter(|friend| friend.root.is_none())
                    .is_some_and(|friend| {
                        friend.root = Some(hex(&root));
                        true
                    })
            })
            .await;
        if let Err(error) = recorded {
            tracing::warn!(%error, "the identity of a friend is fixed on this device only");
        }
        Ok(root)
    }

    #[cfg(feature = "host")]
    pub(super) async fn require_trusted_friends(
        &self,
        credentials: &Credentials,
        users: &BTreeSet<String>,
    ) -> Result<()> {
        if users.is_empty() {
            return Ok(());
        }
        let list = match self.kept_friends(credentials).await? {
            Some(list) if users.iter().all(|user| list.friends.contains_key(user)) => list,
            _ => self.sync_friends(credentials).await?.0,
        };
        shareable(&list, &credentials.account.state().changed_friends, users)
    }

    #[cfg(feature = "host")]
    pub(crate) async fn signed_friend(&self, credentials: &Credentials, user: &str) -> bool {
        if self
            .kept_friends(credentials)
            .await
            .ok()
            .flatten()
            .is_some_and(|list| list.friends.contains_key(user))
        {
            return true;
        }
        if !credentials.account.fetches_for(user) {
            return false;
        }
        self.sync_friends(credentials)
            .await
            .is_ok_and(|(list, _)| list.friends.contains_key(user))
    }

    #[cfg(all(test, feature = "host"))]
    pub(crate) async fn sign_friends(&self, friends: &[&str]) {
        let credentials = self.credentials().unwrap();
        let mut list = FriendList::new(&credentials.user_id);
        for user in friends {
            list.friends.insert(
                (*user).to_owned(),
                Friend {
                    handle: (*user).to_owned(),
                    root: None,
                    verified: false,
                },
            );
        }
        let (signed, _) = list
            .sign(
                &Head::default(),
                &credentials.keys.device_id,
                credentials.keys.signing_key(),
            )
            .unwrap();
        self.keep_friends(&credentials, signed).await.unwrap();
    }

    pub(crate) async fn signed_friends(&self) -> Result<(FriendList, BTreeSet<String>)> {
        let credentials = self.credentials()?;
        let (list, _) = self.sync_friends(&credentials).await?;
        let changed = credentials.account.state().changed_friends.clone();
        Ok((list, changed))
    }

    pub(super) async fn friend_event(&self) -> Result<EventBody> {
        let credentials = self.credentials()?;
        if !credentials.enrolled {
            return Ok(EventBody::FriendsSnapshot {
                friends: Vec::new(),
                incoming: Vec::new(),
                outgoing: Vec::new(),
                blocked: Vec::new(),
            });
        }
        if self.relist_pending(&credentials)?
            && let Err(error) = self.relist_friends(&credentials).await
        {
            tracing::warn!(%error, "the friends were not listed again after starting fresh");
        }
        let (friends, requests) = friend_directory(&credentials).await?;
        let blocked = credentials.device().get("api/friends/blocked").await?;
        let (list, _) = self.sync_friends(&credentials).await?;
        let unfixed = {
            let pins = self.pins()?;
            friends
                .iter()
                .filter_map(|friend| {
                    let user = &friend.user_id;
                    let root = list.friends.get(user)?.root();
                    (root.is_none() || pins.root(user).is_some_and(|pinned| Some(pinned) != root))
                        .then(|| user.clone())
                })
                .collect::<Vec<_>>()
        };
        for user in &unfixed {
            match self.fetch_identity(&credentials, user).await {
                Ok(_) => {
                    credentials.account.state().changed_friends.remove(user);
                }
                Err(error) => tracing::warn!(%error, "the identity of a friend is not fixed yet"),
            }
        }
        let list = self
            .kept_friends(&credentials)
            .await?
            .unwrap_or_else(|| FriendList::new(&credentials.user_id));
        let replaced = {
            let pins = self.pins()?;
            friends
                .iter()
                .filter_map(|friend| {
                    let pinned = pins.incarnation(&friend.user_id)?;
                    (friend.identity_incarnation_id != Some(pinned)).then(|| friend.user_id.clone())
                })
                .collect::<Vec<_>>()
        };
        let changed_friends = {
            let changed = &mut credentials.account.state().changed_friends;
            changed.extend(replaced);
            changed.clone()
        };
        let friends = friends.into_iter().map(|friend| {
            let record = list.friends.get(&friend.user_id);
            let changed = record.is_none() || changed_friends.contains(&friend.user_id);
            FriendEntry {
                handle: record.map_or(friend.handle, |record| record.handle.clone()),
                display_name: friend.display_name,
                verified: !changed && record.is_some_and(|record| record.verified),
                identity_state: if changed {
                    FriendIdentityState::Changed
                } else {
                    FriendIdentityState::Fixed
                },
                invite_needed: changed && record.is_none_or(|record| record.verified),
                user_id: friend.user_id,
            }
        });
        Ok(EventBody::FriendsSnapshot {
            friends: friends.collect(),
            incoming: requests.incoming,
            outgoing: requests.outgoing,
            blocked,
        })
    }
}

/// A friend as the server lists them.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Listed {
    user_id: String,
    handle: String,
    display_name: String,
    identity_incarnation_id: Option<Uuid>,
}

#[derive(Deserialize)]
struct Requests {
    incoming: Vec<FriendRequestEntry>,
    outgoing: Vec<FriendRequestEntry>,
}

/// The friends of this person, and the requests between them and others.
async fn friend_directory(credentials: &Credentials) -> Result<(Vec<Listed>, Requests)> {
    let device = credentials.device();
    let friends = device.get("api/friends").await?;
    Ok((friends, device.get("api/friends/requests").await?))
}

#[cfg(feature = "host")]
impl super::Account {
    /// Whether a person whom this device does not know as a friend is worth another look.
    fn fetches_for(&self, user: &str) -> bool {
        let now = tokio::time::Instant::now();
        let misses = &mut self.state().friend_misses;
        misses.retain(|_, fetched| now.duration_since(*fetched) < MISS_WAIT);
        if misses.contains_key(user) || misses.len() >= MOST_MISSES {
            return false;
        }
        misses.insert(user.to_owned(), now);
        true
    }
}

pub(crate) fn shareable(
    list: &FriendList,
    changed: &BTreeSet<String>,
    users: &BTreeSet<String>,
) -> Result<()> {
    let record = |user: &String| list.friends.get(user);
    if users
        .iter()
        .all(|user| !changed.contains(user) && record(user).is_some())
    {
        Ok(())
    } else if users
        .iter()
        .any(|user| record(user).is_none_or(|friend| friend.verified && changed.contains(user)))
    {
        Err(Error::Trust(text!(
            "Ask this friend for a new invite to verify their identity."
        )))
    } else {
        Err(new_identity())
    }
}

fn relist_mark(credentials: &Credentials) -> Vec<u8> {
    format!("{} {}", credentials.user_id, credentials.keys.device_id).into_bytes()
}
