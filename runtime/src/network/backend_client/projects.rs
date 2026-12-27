//! What this device holds of the person's projects: their keys, messages, tasks and repositories.

use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    identity::{
        self, crypto,
        pins::{IdentityBundle, VerifiedIdentity},
    },
    network::{Error, Result},
    projects::{
        self, Payload, crypto as project_crypto,
        crypto::{Secret, SignedState, VerifiedState},
    },
    protocol::{ProjectInvitationEntry, ProjectMemberEntry},
};

const MEMBER_CHECK: Duration = Duration::from_mins(5);
const PAGE_LIMIT: usize = 200;
const SHOWN_MESSAGES: usize = 100;
const KEPT_MESSAGES: usize = 1000;

/// What one device of one person holds of their projects. `Credentials::projects` opens it.
#[derive(Default)]
pub(crate) struct ProjectCache {
    user: String,
    device: String,
    projects: BTreeMap<Uuid, CachedProject>,
    contents: BTreeMap<Uuid, Content>,
    hidden: BTreeMap<Hidden, Uuid>,
    /// Dosi's project, once its two files were read in this run.
    #[cfg(feature = "host")]
    dosi_files: Option<Uuid>,
}
#[derive(Clone, Default)]
struct CachedProject {
    states: BTreeMap<u64, VerifiedState>,
    keys: BTreeMap<u64, Secret>,
    #[cfg(feature = "host")]
    issues_checked: Option<tokio::time::Instant>,
    members_checked: Option<tokio::time::Instant>,
}
#[derive(Default)]
struct Content {
    sequence: u64,
    last_deletion: u64,
    messages: BTreeMap<u64, projects::Message>,
    replacements: BTreeMap<u64, projects::Message>,
    shown_older: BTreeMap<u64, (String, String)>,
    tasks: BTreeMap<String, projects::Task>,
    repositories: BTreeMap<String, projects::Repository>,
    has_older: bool,
    history_trimmed: bool,
    cleared_position: u64,
    last_message_purge_sequence: u64,
    shown: u64,
}
#[derive(Default)]
pub(super) struct Lookups {
    bundles: BTreeMap<String, IdentityBundle>,
    keys: BTreeMap<String, Vec<RecipientKey>>,
}
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Item {
    id: Uuid,
    kind: String,
    version: u64,
    sequence: u64,
    position: u64,
    key_version: u64,
    user_id: String,
    device_id: String,
    created_at: String,
    body: String,
    signature: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct KeyHistory {
    owner_user_id: String,
    members: Vec<String>,
    version: u64,
    states: Vec<SignedState>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ContentPage {
    sequence: u64,
    key_version: u64,
    has_more: bool,
    history_trimmed: bool,
    cleared_position: u64,
    last_message_purge_sequence: u64,
    items: Vec<Item>,
}
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecipientKey {
    user_id: String,
    device_id: String,
    public_key: String,
    signature: String,
}
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProjectMember {
    pub(crate) user_id: String,
    #[serde(default)]
    pub(crate) handle: String,
}
/// The projects of a person and their invitations, as the server lists them.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct Catalog {
    projects: Vec<Listed>,
    invitations: Vec<ProjectInvitationEntry>,
    dosi: Option<Uuid>,
    notes: Option<Uuid>,
    speech: Option<Uuid>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Listed {
    id: Uuid,
    name: String,
    owner_user_id: String,
    #[serde(default)]
    marked_unread: bool,
    #[serde(default)]
    members: Vec<ProjectMemberEntry>,
}
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Head {
    version: u64,
    hash: String,
    owner_root: Option<identity::pins::Root>,
}
type Heads = BTreeMap<String, BTreeMap<Uuid, Head>>;

struct Standing {
    members: BTreeMap<String, IdentityBundle>,
    identities: BTreeMap<String, VerifiedIdentity>,
    replaced: BTreeSet<String>,
}

mod actions;
mod cache;
mod content;
mod dosi;
mod hidden;
mod keys;
#[cfg(feature = "host")]
mod linked_issues;
mod members;
mod membership;
mod notes;
mod speech;
#[cfg(test)]
mod tests;

use hidden::Hidden;
#[cfg(test)]
pub(crate) use notes::tests::NotesServer;
pub(crate) use notes::{NoteWrite, NotesPage};

fn no_keys() -> Error {
    Error::Text(text!("Project keys are missing."))
}

pub(super) fn project_key_proof(user: &str, device: &str, public: &[u8]) -> Result<Vec<u8>> {
    crypto::signed_fields(
        project_crypto::RECIPIENT_DOMAIN,
        &[user.as_bytes(), device.as_bytes(), public],
    )
}
