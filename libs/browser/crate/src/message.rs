use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[cfg(feature = "host")]
mod wire;

#[cfg(feature = "host")]
pub(crate) use wire::{Act, Input, ToViewer, ToWindow};

pub use stream::viewer::Viewer;

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    pub tabs: Vec<Tab>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selection: Option<u32>,
    pub width: u32,
    pub height: u32,
    pub shape: String,
    pub pointers: Vec<Pointer>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub menu: Option<Menu>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dialog: Option<Dialog>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chooser: Option<Chooser>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub copied: Option<String>,
    pub downloads: Vec<Download>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub icons: BTreeMap<String, String>,
    /// Any process that knows this ID can show the page, so only a local hosting view receives it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layer: Option<u32>,
    /// On Linux and Windows the layer is an anonymous mapping in this child process.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layer_process: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layer_revision: Option<u32>,
    pub adblock: Adblock,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Adblock {
    pub enabled: bool,
    pub paused: bool,
}

impl Default for Adblock {
    fn default() -> Self {
        Self {
            enabled: true,
            paused: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tab {
    pub id: String,
    pub title: String,
    pub address: String,
    pub active: bool,
    pub loading: bool,
    pub blocked: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pointer {
    pub viewer: String,
    pub person: String,
    pub name: String,
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Menu {
    pub id: u32,
    pub viewer: String,
    pub x: f64,
    pub y: f64,
    pub items: Vec<MenuItem>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<MenuContext>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MenuContext {
    pub selection: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MenuItem {
    pub label: String,
    pub enabled: bool,
    pub chosen: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DialogKind {
    Alert,
    Confirm,
    Prompt,
    Beforeunload,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Dialog {
    pub kind: DialogKind,
    pub message: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Chooser {
    pub id: String,
    pub several: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Download {
    pub name: String,
    pub path: String,
    pub done: bool,
}
