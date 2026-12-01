//! On how many devices does a folder's data really exist?
//!
//! Limitation that cannot be solved through the REST API: Syncthing reports a
//! remote device as complete even if that device excludes files through its
//! own ignore patterns. User interfaces must not present this as a guarantee,
//! and synchronisation is not a backup in any case.

use serde::Serialize;

use crate::syncthing::{Completion, FolderStatus};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// At most one complete copy is known.
    AtRisk,
    /// A second copy exists only as of the last contact with an offline device.
    Unconfirmed,
    /// At least two complete copies are confirmed right now.
    Redundant,
    /// Cannot be judged (paused folder, or this device ignores files).
    Unknown,
    /// There are no files to protect.
    Empty,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Redundancy {
    pub level: Level,
    /// Devices holding a complete copy right now.
    pub confirmed: Vec<String>,
    /// Offline devices that were complete when last seen.
    pub last_known: Vec<String>,
    /// Devices the folder is shared with that lack a complete copy.
    pub incomplete: Vec<String>,
    /// This device excludes files, so its copy may be partial.
    pub local_ignore_patterns: bool,
}

pub struct RemoteCopy<'a> {
    pub device_id: &'a str,
    pub connected: bool,
    pub ever_seen: bool,
    pub completion: Option<&'a Completion>,
}

/// `local` is `None` when the folder is paused or its status is unavailable.
pub fn assess(
    local_id: &str,
    local: Option<&FolderStatus>,
    remotes: &[RemoteCopy<'_>],
) -> Redundancy {
    let mut out = Redundancy {
        level: Level::Unknown,
        confirmed: Vec::new(),
        last_known: Vec::new(),
        incomplete: Vec::new(),
        local_ignore_patterns: local.is_some_and(|s| s.ignore_patterns),
    };
    let Some(status) = local else {
        return out;
    };
    let failed = status.state == "error" || !status.error.is_empty();
    if !failed && status.need_total_items == 0 && status.need_bytes == 0 && !status.ignore_patterns
    {
        out.confirmed.push(local_id.to_string());
    } else {
        out.incomplete.push(local_id.to_string());
    }
    for remote in remotes {
        let id = remote.device_id.to_string();
        // Pending deletions do not reduce which data the device holds.
        let complete = remote
            .completion
            .filter(|c| remote.ever_seen && c.need_bytes == 0 && c.need_items == 0);
        match complete.map(|c| c.remote_state.as_str()) {
            Some("valid") if remote.connected => out.confirmed.push(id),
            Some("unknown") if !remote.connected => out.last_known.push(id),
            _ => out.incomplete.push(id),
        }
    }
    out.level = if failed {
        // A broken folder (for example a missing directory) makes the global
        // counters unreliable, so only confirmed copies can reassure.
        if out.confirmed.len() >= 2 {
            Level::Redundant
        } else {
            Level::Unknown
        }
    } else if status.ignore_patterns {
        // Ignored files are missing from every counter.
        Level::Unknown
    } else if status.global_files == 0 {
        Level::Empty
    } else if out.confirmed.len() >= 2 {
        Level::Redundant
    } else if out.confirmed.len() + out.last_known.len() >= 2 {
        Level::Unconfirmed
    } else {
        Level::AtRisk
    };
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status() -> FolderStatus {
        FolderStatus {
            state: "idle".into(),
            global_files: 3,
            ..Default::default()
        }
    }

    fn completion(need_items: u64, state: &str) -> Completion {
        Completion {
            need_items,
            remote_state: state.into(),
            ..Default::default()
        }
    }

    fn level(local: Option<&FolderStatus>, remote: Option<(bool, bool, Completion)>) -> Level {
        let remotes: Vec<_> = remote
            .iter()
            .map(|(connected, ever_seen, c)| RemoteCopy {
                device_id: "B",
                connected: *connected,
                ever_seen: *ever_seen,
                completion: Some(c),
            })
            .collect();
        assess("A", local, &remotes).level
    }

    #[test]
    fn levels() {
        let s = status();
        let s = Some(&s);
        assert_eq!(level(s, None), Level::AtRisk);
        assert_eq!(
            level(s, Some((true, true, completion(0, "valid")))),
            Level::Redundant
        );
        assert_eq!(
            level(s, Some((false, true, completion(0, "unknown")))),
            Level::Unconfirmed
        );
        assert_eq!(
            level(s, Some((false, false, completion(0, "unknown")))),
            Level::AtRisk
        );
        assert_eq!(
            level(s, Some((true, true, completion(1, "valid")))),
            Level::AtRisk
        );
        assert_eq!(
            level(s, Some((true, true, completion(0, "notSharing")))),
            Level::AtRisk
        );
        assert_eq!(
            level(s, Some((true, true, completion(0, "paused")))),
            Level::AtRisk
        );
        assert_eq!(level(None, None), Level::Unknown);
    }

    #[test]
    fn never_reassures_when_local_counters_are_unreliable() {
        let ignoring = FolderStatus {
            ignore_patterns: true,
            ..status()
        };
        assert_eq!(
            level(Some(&ignoring), Some((true, true, completion(0, "valid")))),
            Level::Unknown
        );
        let broken = FolderStatus {
            state: "error".into(),
            global_files: 0,
            ..status()
        };
        assert_eq!(level(Some(&broken), None), Level::Unknown);
        let empty = FolderStatus {
            global_files: 0,
            ..status()
        };
        assert_eq!(level(Some(&empty), None), Level::Empty);
    }
}
