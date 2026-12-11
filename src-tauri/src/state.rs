//! Application-wide mutable state shared across Tauri commands.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

/// One shareable resource. Identified by a random opaque token that lives in
/// the URL path (e.g. /s/<id>). Only the `id` is exposed externally; the
/// `path` stays server-side.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShareSession {
    pub id: String,
    /// Human-facing unique number: a random UUID v4 generated once when the
    /// card is created. Appears on the card and in the access history.
    #[serde(default, deserialize_with = "de_card_number")]
    pub number: String,
    pub name: String,
    pub path: String,
    pub kind: ShareKind,
    /// bytes for a file, recursive file count for a folder
    pub size: u64,
    /// sum of all file sizes (only meaningful for folder shares)
    pub total_bytes: u64,
    pub created_at: i64,
}

/// Accepts both the current UUID string and the legacy integer counter, so
/// `shares.json` / `sites.json` written by older builds still load.
fn de_card_number<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct CardNumberVisitor;

    impl<'de> serde::de::Visitor<'de> for CardNumberVisitor {
        type Value = String;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a UUID string or a legacy integer card number")
        }

        fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<String, E> {
            Ok(v.to_string())
        }

        fn visit_string<E: serde::de::Error>(self, v: String) -> Result<String, E> {
            Ok(v)
        }

        fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<String, E> {
            Ok(v.to_string())
        }

        fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<String, E> {
            Ok(v.to_string())
        }
    }

    deserializer.deserialize_any(CardNumberVisitor)
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ShareKind {
    File,
    Folder,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SiteSession {
    pub id: String,
    /// Same UUID scheme as shares so a number identifies exactly one card.
    #[serde(default, deserialize_with = "de_card_number")]
    pub number: String,
    pub name: String,
    pub path: String,
    pub size: u64,
    pub total_bytes: u64,
    pub created_at: i64,
    /// Port the dedicated site server is bound to.
    #[serde(default)]
    pub port: u16,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ReceiveEncryption {
    None,
    Common,
    Custom,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReceiveSession {
    pub id: String,
    pub name: String,
    /// Lowercase extensions without the leading dot; `["*"]` means any file.
    pub extensions: Vec<String>,
    pub encryption: ReceiveEncryption,
    #[serde(default)]
    pub custom_password: Option<String>,
    pub created_at: i64,
    #[serde(default)]
    pub received_count: u64,
    #[serde(default)]
    pub received_bytes: u64,
}

pub struct AppState {
    /// Stable application data directory holding config.json and shares.json.
    pub base_dir: Mutex<PathBuf>,
    /// Download-history directory (created if missing); user-configurable.
    pub data_dir: Mutex<PathBuf>,
    /// TCP port that the embedded receiver listens on (mutable so the
    /// runtime can reflect the actually-bound port after fallback).
    pub port: Mutex<u16>,
    /// Active shares, keyed by their random token.
    pub shares: Mutex<HashMap<String, ShareSession>>,
    /// Static website sessions, keyed by their random token.
    pub sites: Mutex<HashMap<String, SiteSession>>,
    /// File receive cards, keyed by their random token.
    pub receivers: Mutex<HashMap<String, ReceiveSession>>,
}

impl AppState {
    pub fn new(base_dir: PathBuf, data_dir: PathBuf, port: u16) -> Self {
        Self {
            base_dir: Mutex::new(base_dir),
            data_dir: Mutex::new(data_dir),
            port: Mutex::new(port),
            shares: Mutex::new(HashMap::new()),
            sites: Mutex::new(HashMap::new()),
            receivers: Mutex::new(HashMap::new()),
        }
    }
}
