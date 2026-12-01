//! The parts of Syncthing's answers this application uses. Unknown fields are
//! ignored, so secrets such as folder encryption passwords are never kept.

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer};

#[derive(Debug, Clone, Deserialize)]
pub struct SystemStatus {
    #[serde(rename = "myID")]
    pub my_id: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Version {
    pub version: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DeviceConfig {
    #[serde(rename = "deviceID")]
    pub device_id: String,
    pub name: String,
    pub paused: bool,
    pub untrusted: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FolderConfig {
    pub id: String,
    pub label: String,
    pub path: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub paused: bool,
    pub devices: Vec<FolderDevice>,
    pub versioning: VersioningConfig,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct FolderDevice {
    #[serde(rename = "deviceID")]
    pub device_id: String,
    /// Only whether a password is set; the password itself is discarded.
    #[serde(rename = "encryptionPassword", deserialize_with = "is_set")]
    pub encrypted: bool,
}

fn is_set<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    Ok(!String::deserialize(d)?.is_empty())
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct VersioningConfig {
    #[serde(rename = "type")]
    pub kind: String,
    pub params: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Connections {
    #[serde(default)]
    pub connections: BTreeMap<String, ConnectionState>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ConnectionState {
    pub connected: bool,
}

pub type DeviceStats = BTreeMap<String, DeviceStat>;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DeviceStat {
    pub last_seen: String,
}

impl DeviceStat {
    /// Syncthing reports the Unix epoch for devices it has never seen.
    pub fn seen(&self) -> Option<&str> {
        let never = ["1969-", "1970-", "0001-"];
        (!self.last_seen.is_empty() && !never.iter().any(|p| self.last_seen.starts_with(p)))
            .then_some(self.last_seen.as_str())
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FolderStatus {
    pub state: String,
    pub error: String,
    pub invalid: String,
    pub watch_error: String,
    pub errors: u64,
    pub pull_errors: u64,
    pub global_bytes: u64,
    pub global_files: u64,
    pub global_total_items: u64,
    pub need_bytes: u64,
    pub need_total_items: u64,
    pub receive_only_total_items: u64,
    pub ignore_patterns: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Completion {
    pub completion: f64,
    pub need_bytes: u64,
    pub need_items: u64,
    pub need_deletes: u64,
    /// `valid`, `paused`, `notSharing` or `unknown` (not connected).
    pub remote_state: String,
}
