//! The account, its devices, friends and projects.

use serde::{Deserialize, Serialize};

use crate::{identity::storage::CredentialStore, text::Text};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum SignInBrowser {
    System,
    App,
}

/// Only an explicit report can send text to the operator. Agent output needs no
/// conversation or filesystem identifiers.
#[derive(
    Debug,
    Clone,
    Serialize,
    Deserialize,
    PartialEq,
    Eq,
    specta::Type,
    kodosi_protocol_derive::Checked,
)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum ReportTarget {
    Person {
        #[check(user)]
        username: String,
    },
    ProjectMessage {
        #[check(id)]
        project_id: String,
        #[check(id)]
        item_id: String,
    },
    AgentReply,
    DosiReply,
    Image,
    Sketch,
}

/// Where the sign-in of this device is. Only one of these is true at a time.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum AccountStep {
    /// Kodosi signs this device in with what it saved.
    Restoring,
    #[default]
    SignedOut,
    /// The sign-in service has to give its page first.
    Opening,
    /// The person signs in on the page.
    Browser,
    Finishing,
    /// Signed in, but no device of the account trusts this one yet. The person picks a way.
    Choosing,
    /// This device asks for a code that another device can take.
    Asking,
    /// Another device has to take the code that this one shows.
    ShowingCode,
    /// Another device has to answer the code that this one scanned.
    Joining,
    Recovering,
    StartingFresh,
    /// This device may start fresh after a while, unless another device stops it.
    Waiting,
    Ready,
}

/// What a saved sign-in waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum Waits {
    /// This device does not reach the server.
    Offline,
    /// The server does not answer as it should.
    Server,
    Update,
    /// This device cannot read where it keeps its keys.
    Keys,
}

/// The sign-in of this device. An app draws it as it is and keeps none of it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AccountState {
    pub step: AccountStep,
    /// How much of the sign-in is behind the person, of three parts.
    pub done: u8,
    /// What went wrong, or what Kodosi waits for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<Text>,
    /// Why a saved sign-in is not in use yet. The apps show the message. The command has a way out of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waits_for: Option<Waits>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    /// The server operator who receives reports for this sign-in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report_server: Option<String>,
    /// This device, once somebody is signed in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
    /// The page that signs the person in. An app opens it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
    /// The page where the person types the code of a sign-in. No app opens it: it belongs to the
    /// `kodosi` command, which names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code_page: Option<String>,
    /// What the person types on that page or on another device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// The same code for a camera.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qr: Option<Vec<String>>,
    /// The new start that this device waits for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset: Option<DeviceReset>,
    /// The account is on its way to be deleted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deletion: Option<AccountDeletion>,
    /// Where this device keeps its keys.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential_store: Option<CredentialStore>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential_folder: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AccountDeletion {
    /// The page where the person confirms it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeviceEntry {
    pub device_id: String,
    pub label: String,
    pub cert_issued_at_ms: i64,
    pub recovery_key: bool,
    /// What the person gives up with it, for the question before they remove it.
    pub removal: Text,
}

/// A device wants to start fresh. The other devices can stop it until then.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeviceReset {
    pub reset_id: String,
    pub device_label: String,
    pub ready_at_ms: i64,
    /// It may start now.
    pub ready: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum DeviceLinkOutcome {
    Approved,
    Cancelled,
    Expired,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeviceLinkRequest {
    pub request_id: String,
    pub device_label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FriendEntry {
    pub user_id: String,
    pub handle: String,
    pub display_name: String,
    pub verified: bool,
    pub identity_state: FriendIdentityState,
    pub invite_needed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum FriendIdentityState {
    Fixed,
    Changed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum Befriended {
    Accepted,
    Requested,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FriendRequestEntry {
    pub user_id: String,
    pub handle: String,
    pub display_name: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BlockedEntry {
    pub user_id: String,
    pub handle: String,
    pub display_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectEntry {
    pub id: String,
    pub name: String,
    pub owner_user_id: String,
    /// There is something new, or the person marked it as unread.
    #[serde(default)]
    pub unread: bool,
    /// How many messages of others the person did not see.
    #[serde(default)]
    pub new_messages: u32,
    /// Everybody in it, by their user names.
    #[serde(default)]
    pub members: Vec<ProjectMemberEntry>,
}

/// What is new in a project now.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectNews {
    pub id: String,
    pub unread: bool,
    pub new_messages: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectInvitationEntry {
    pub id: String,
    pub project_id: String,
    pub project_name: String,
    pub inviter_user_id: String,
    pub inviter_name: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProjectMemberEntry {
    pub user_id: String,
    pub handle: String,
    pub display_name: String,
    pub is_owner: bool,
    /// How many of their sessions in the project this person does not get, because the two are no friends.
    #[serde(default)]
    pub friend_only_terminals: u32,
}
