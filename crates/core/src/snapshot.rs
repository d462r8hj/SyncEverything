//! One consistent, metadata-only picture of the local Syncthing instance.
//!
//! [`Snapshot`] is safe to hand to other programs and AI agents: it carries no
//! file names, no paths, no error texts and no secrets. Names that a person
//! needs on screen are kept apart in [`LocalDetails`], which deliberately
//! cannot be serialized.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::conflicts::{self, ConflictFile, ScanResult, ScanState};
use crate::health::{self, Health, Issue, IssueCode};
use crate::platform::Platform;
use crate::redundancy::{self, Redundancy, RemoteCopy};
use crate::syncthing::{Client, Completion, Error, FolderConfig, FolderStatus, VersioningConfig};

/// Bumped on incompatible changes of the serialized form.
pub const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize)]
pub struct Snapshot {
    pub schema_version: u32,
    pub profile: DeviceProfile,
    pub health: Health,
    pub devices: Vec<Device>,
    pub folders: Vec<Folder>,
}

/// The device this application runs on.
#[derive(Debug, Clone, Serialize)]
pub struct DeviceProfile {
    pub device_id: String,
    pub platform: &'static str,
    pub syncthing_version: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub this_device: bool,
    pub connected: bool,
    pub paused: bool,
    /// Receives only encrypted data.
    pub untrusted: bool,
    pub last_seen: Option<String>,
    pub folder_ids: Vec<String>,
    pub health: Health,
    pub issues: Vec<Issue>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FolderState {
    Idle,
    Scanning,
    Syncing,
    Error,
    Paused,
    Unknown,
}

#[derive(Debug, Clone, Serialize)]
pub struct Versioning {
    pub enabled: bool,
    /// `simple`, `staggered`, `trashcan`, `external` or empty.
    pub kind: String,
    /// Only retention settings; commands and paths are left out.
    pub settings: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ConflictSummary {
    pub count: u64,
    pub newest: Option<String>,
    pub affects_password_database: bool,
    pub scan: Option<ScanState>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Folder {
    pub id: String,
    pub label: String,
    /// `sendreceive`, `sendonly`, `receiveonly` or `receiveencrypted`.
    pub kind: String,
    pub state: FolderState,
    pub global_files: Option<u64>,
    pub global_bytes: Option<u64>,
    pub need_items: Option<u64>,
    pub need_bytes: Option<u64>,
    /// Remote devices the folder is shared with.
    pub shared_with: Vec<String>,
    pub versioning: Versioning,
    pub conflicts: ConflictSummary,
    pub contains_password_database: bool,
    pub redundancy: Redundancy,
    pub health: Health,
    pub issues: Vec<Issue>,
}

/// File system information for the person in front of this device only.
#[derive(Debug, Clone, Default)]
pub struct LocalDetails {
    pub folder_paths: BTreeMap<String, PathBuf>,
    pub conflict_files: BTreeMap<String, Vec<ConflictFile>>,
}

/// Names come from other devices, so they are treated as untrusted text.
fn clean(text: &str) -> String {
    text.chars()
        .filter(|c| {
            !c.is_control()
                && !matches!(c, '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
        })
        .take(80)
        .collect()
}

fn versioning(config: &VersioningConfig) -> Versioning {
    Versioning {
        enabled: !config.kind.is_empty(),
        kind: clean(&config.kind),
        settings: config
            .params
            .iter()
            .filter(|(k, _)| ["keep", "cleanoutDays", "maxAge"].contains(&k.as_str()))
            .map(|(k, v)| (k.clone(), clean(v)))
            .collect(),
    }
}

fn folder_state(paused: bool, status: Option<&FolderStatus>) -> FolderState {
    let Some(status) = status else {
        return if paused {
            FolderState::Paused
        } else {
            FolderState::Unknown
        };
    };
    if !status.error.is_empty() || !status.invalid.is_empty() {
        return FolderState::Error;
    }
    match status.state.as_str() {
        "idle" if status.need_total_items > 0 => FolderState::Syncing,
        "idle" => FolderState::Idle,
        "error" => FolderState::Error,
        "scanning" | "scan-waiting" => FolderState::Scanning,
        "syncing" | "sync-waiting" | "sync-preparing" | "cleaning" | "clean-waiting" => {
            FolderState::Syncing
        }
        _ => FolderState::Unknown,
    }
}

/// Turns request-local failures into `None`, everything else aborts.
fn optional<T>(result: Result<T, Error>) -> Result<Option<T>, Error> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(e) if e.is_local_to_request() => Ok(None),
        Err(e) => Err(e),
    }
}

/// Collects snapshots. Directory listings can be expensive, so they are reused
/// for `scan_interval`.
pub struct Collector<'a> {
    client: Client,
    platform: &'a dyn Platform,
    scan_interval: Duration,
    scans: HashMap<String, (PathBuf, Instant, ScanResult)>,
}

impl<'a> Collector<'a> {
    pub fn new(client: Client, platform: &'a dyn Platform) -> Self {
        Collector {
            client,
            platform,
            scan_interval: Duration::ZERO,
            scans: HashMap::new(),
        }
    }

    pub fn with_scan_interval(mut self, interval: Duration) -> Self {
        self.scan_interval = interval;
        self
    }

    fn scan(&mut self, folder: &str, path: PathBuf) -> ScanResult {
        match self.scans.get(folder) {
            Some((p, at, result)) if *p == path && at.elapsed() < self.scan_interval => {
                result.clone()
            }
            _ => {
                let result = conflicts::scan(&path, conflicts::DEFAULT_ENTRY_LIMIT);
                self.scans
                    .insert(folder.to_string(), (path, Instant::now(), result.clone()));
                result
            }
        }
    }

    pub fn collect(&mut self) -> Result<(Snapshot, LocalDetails), Error> {
        let my_id = self.client.system_status()?.my_id;
        let version = self.client.version()?.version;
        let device_configs = self.client.devices()?;
        let folder_configs = self.client.folders()?;
        let connections = self.client.connections()?.connections;
        let stats = self.client.device_stats()?;

        let mut devices: Vec<Device> = device_configs
            .iter()
            .map(|d| {
                let this_device = d.device_id == my_id;
                let connected =
                    this_device || connections.get(&d.device_id).is_some_and(|c| c.connected);
                let mut issues = Vec::new();
                if !this_device {
                    if d.paused {
                        issues.push(Issue::new(IssueCode::DevicePaused));
                    } else if !connected {
                        issues.push(Issue::new(IssueCode::DeviceOffline));
                    }
                }
                Device {
                    id: d.device_id.clone(),
                    name: clean(&d.name),
                    this_device,
                    connected,
                    paused: d.paused,
                    untrusted: d.untrusted,
                    last_seen: (!this_device)
                        .then(|| stats.get(&d.device_id).and_then(|s| s.seen()))
                        .flatten()
                        .map(clean),
                    folder_ids: Vec::new(),
                    health: Health::Synced,
                    issues,
                }
            })
            .collect();
        devices.sort_by_key(|d| (!d.this_device, d.name.to_lowercase()));

        let mut details = LocalDetails::default();
        let mut folders = Vec::new();
        for config in &folder_configs {
            folders.push(self.folder(config, &my_id, &mut devices, &mut details)?);
        }
        folders.sort_by_key(|f| f.label.to_lowercase());

        for device in &mut devices {
            device.health = health::worst(&device.issues);
        }
        let health = devices
            .iter()
            .map(|d| d.health)
            .chain(folders.iter().map(|f| f.health))
            .max()
            .unwrap_or_default();

        let snapshot = Snapshot {
            schema_version: SCHEMA_VERSION,
            profile: DeviceProfile {
                device_id: my_id,
                platform: self.platform.name(),
                syncthing_version: clean(&version),
            },
            health,
            devices,
            folders,
        };
        Ok((snapshot, details))
    }

    fn folder(
        &mut self,
        config: &FolderConfig,
        my_id: &str,
        devices: &mut [Device],
        details: &mut LocalDetails,
    ) -> Result<Folder, Error> {
        let status = if config.paused {
            None
        } else {
            optional(self.client.folder_status(&config.id))?
        };
        let state = folder_state(config.paused, status.as_ref());

        let mut issues = Vec::new();
        match state {
            FolderState::Paused => issues.push(Issue::new(IssueCode::FolderPaused)),
            FolderState::Unknown => issues.push(Issue::new(IssueCode::StatusUnknown)),
            FolderState::Error => issues.push(Issue::new(IssueCode::FolderError)),
            FolderState::Syncing => issues.push(Issue::new(IssueCode::Syncing)),
            FolderState::Idle | FolderState::Scanning => {}
        }
        if let Some(s) = &status {
            // Syncthing's own `errors` and `pullErrors` describe the same items.
            let failed = s.errors.max(s.pull_errors);
            if failed > 0 {
                issues.push(Issue::new(IssueCode::FailedItems).count(failed));
            }
        }

        // Conflict copies. Encrypted folders only contain scrambled names.
        let path = self.platform.expand_home(&config.path);
        details.folder_paths.insert(config.id.clone(), path.clone());
        let mut conflicts = ConflictSummary {
            count: 0,
            newest: None,
            affects_password_database: false,
            scan: None,
        };
        let mut contains_password_database = false;
        if config.kind != "receiveencrypted" {
            let scan = self.scan(&config.id, path);
            contains_password_database = scan.contains_password_database;
            conflicts = ConflictSummary {
                count: scan.conflicts.len() as u64,
                newest: scan.conflicts.first().map(|c| c.created.clone()),
                affects_password_database: scan.conflicts.iter().any(|c| c.password_database),
                scan: Some(scan.state),
            };
            if conflicts.count > 0 {
                issues.push(Issue::new(IssueCode::Conflicts).count(conflicts.count));
            }
            if scan.state == ScanState::Unavailable && !config.paused {
                issues.push(Issue::new(IssueCode::ConflictScanUnavailable));
            }
            details
                .conflict_files
                .insert(config.id.clone(), scan.conflicts);
        }

        // Folder related issues also belong to this device's status.
        let shared_with: Vec<String> = config
            .devices
            .iter()
            .map(|d| d.device_id.clone())
            .filter(|id| id != my_id)
            .collect();
        if let Some(me) = devices.iter_mut().find(|d| d.this_device) {
            me.folder_ids.push(config.id.clone());
            me.issues
                .extend(issues.iter().cloned().map(|i| i.folder(&config.id)));
        }

        let mut completions: Vec<(String, Option<Completion>)> = Vec::new();
        for id in &shared_with {
            let completion = if config.paused {
                None
            } else {
                optional(self.client.completion(&config.id, id))?
            };
            completions.push((id.clone(), completion));
        }

        let mut remotes = Vec::new();
        for (id, completion) in &completions {
            let Some(device) = devices.iter_mut().find(|d| &d.id == id) else {
                continue;
            };
            device.folder_ids.push(config.id.clone());
            remotes.push(RemoteCopy {
                device_id: id,
                connected: device.connected,
                ever_seen: device.last_seen.is_some() || device.connected,
                completion: completion.as_ref(),
            });
            if !device.connected || config.paused {
                continue;
            }
            let issue = match completion {
                None => Some(IssueCode::StatusUnknown),
                Some(c) => match c.remote_state.as_str() {
                    "notSharing" => Some(IssueCode::FolderNotAccepted),
                    "paused" => Some(IssueCode::RemoteFolderPaused),
                    "valid" if c.need_items + c.need_deletes + c.need_bytes > 0 => {
                        Some(IssueCode::Syncing)
                    }
                    "valid" => None,
                    _ => Some(IssueCode::StatusUnknown),
                },
            };
            if let Some(code) = issue {
                let issue = Issue::new(code);
                device.issues.push(issue.clone().folder(&config.id));
                // Somebody still being behind also matters for the folder.
                let mut own = issue;
                own.folder_id = None;
                if !issues.contains(&own) {
                    issues.push(own);
                }
            }
        }

        let redundancy = redundancy::assess(my_id, status.as_ref(), &remotes);
        let label = if config.label.is_empty() {
            &config.id
        } else {
            &config.label
        };
        Ok(Folder {
            id: config.id.clone(),
            label: clean(label),
            kind: clean(&config.kind),
            state,
            global_files: status.as_ref().map(|s| s.global_files),
            global_bytes: status.as_ref().map(|s| s.global_bytes),
            need_items: status.as_ref().map(|s| s.need_total_items),
            need_bytes: status.as_ref().map(|s| s.need_bytes),
            shared_with,
            versioning: versioning(&config.versioning),
            conflicts,
            contains_password_database,
            redundancy,
            health: health::worst(&issues),
            issues,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_control_and_bidi_characters() {
        assert_eq!(clean("a\u{1b}[31m\nb\u{202E}c"), "a[31mbc");
        assert_eq!(clean(&"x".repeat(500)).len(), 80);
    }

    #[test]
    fn versioning_hides_commands() {
        let config = VersioningConfig {
            kind: "external".into(),
            params: [("command".to_string(), "/home/me/x.sh".to_string())].into(),
        };
        assert!(versioning(&config).settings.is_empty());
    }
}
