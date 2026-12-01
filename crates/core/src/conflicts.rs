//! Finds Syncthing conflict copies by file name. No file is ever opened.

use std::path::{Path, PathBuf};

/// Upper bound of directory entries visited per folder.
pub const DEFAULT_ENTRY_LIMIT: usize = 500_000;

const MARKER: &str = ".sync-conflict-";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictFile {
    /// Path relative to the folder root.
    pub path: PathBuf,
    /// `YYYY-MM-DDTHH:MM:SS` as encoded in the name (local time).
    pub created: String,
    pub password_database: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ScanState {
    Complete,
    /// The entry limit was hit or some directories could not be listed.
    Partial,
    /// The folder is not accessible from this process.
    Unavailable,
}

#[derive(Debug, Clone)]
pub struct ScanResult {
    pub state: ScanState,
    pub conflicts: Vec<ConflictFile>,
    pub contains_password_database: bool,
}

/// Parses `name.sync-conflict-20240131-235959-ABCDEFG.ext`.
pub fn conflict_timestamp(name: &str) -> Option<String> {
    let rest = &name[name.rfind(MARKER)? + MARKER.len()..];
    let stamp = rest.get(..15)?;
    let valid = stamp.bytes().enumerate().all(|(i, b)| {
        if i == 8 {
            b == b'-'
        } else {
            b.is_ascii_digit()
        }
    });
    valid.then(|| {
        format!(
            "{}-{}-{}T{}:{}:{}",
            &stamp[..4],
            &stamp[4..6],
            &stamp[6..8],
            &stamp[9..11],
            &stamp[11..13],
            &stamp[13..15]
        )
    })
}

fn is_password_database(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(".kdbx")
}

pub fn scan(root: &Path, limit: usize) -> ScanResult {
    let mut result = ScanResult {
        state: ScanState::Complete,
        conflicts: Vec::new(),
        contains_password_database: false,
    };
    let mut pending = vec![PathBuf::new()];
    let mut visited = 0usize;
    while let Some(relative) = pending.pop() {
        let entries = match std::fs::read_dir(root.join(&relative)) {
            Ok(entries) => entries,
            Err(_) => {
                result.state = if relative.as_os_str().is_empty() {
                    ScanState::Unavailable
                } else {
                    ScanState::Partial
                };
                continue;
            }
        };
        for entry in entries {
            visited += 1;
            if visited > limit {
                result.state = ScanState::Partial;
                pending.clear();
                break;
            }
            // `file_type` does not follow symlinks.
            let Ok((entry, kind)) = entry.and_then(|e| e.file_type().map(|k| (e, k))) else {
                result.state = ScanState::Partial;
                continue;
            };
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if kind.is_dir() {
                if name != ".stversions" && name != ".stfolder" {
                    pending.push(relative.join(entry.file_name()));
                }
            } else if kind.is_file() {
                let password_database = is_password_database(&name);
                result.contains_password_database |= password_database;
                if let Some(created) = conflict_timestamp(&name) {
                    result.conflicts.push(ConflictFile {
                        path: relative.join(entry.file_name()),
                        created,
                        password_database,
                    });
                }
            }
        }
    }
    result
        .conflicts
        .sort_by(|a, b| b.created.cmp(&a.created).then_with(|| a.path.cmp(&b.path)));
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_conflict_names() {
        assert_eq!(
            conflict_timestamp("db.sync-conflict-20240131-235959-ABCDEFG.kdbx").unwrap(),
            "2024-01-31T23:59:59"
        );
        assert!(conflict_timestamp("a.sync-conflict-20240131-235959.txt").is_some());
        assert!(conflict_timestamp("sync-conflict-notes.txt").is_none());
        assert!(conflict_timestamp("a.sync-conflict-today.txt").is_none());
        assert!(conflict_timestamp("a.sync-conflict-2024013ü-235959.txt").is_none());
    }

    #[test]
    fn walks_nested_folders_and_skips_versions() {
        let dir = tempfile::tempdir().unwrap();
        let write = |p: &str| {
            let p = dir.path().join(p);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "").unwrap();
        };
        write("sub/keys.sync-conflict-20240101-000000-AAAAAAA.kdbx");
        write(".stversions/old.sync-conflict-20240101-000000-AAAAAAA.txt");
        write("normal.txt");
        let result = scan(dir.path(), DEFAULT_ENTRY_LIMIT);
        assert_eq!(result.state, ScanState::Complete);
        assert_eq!(result.conflicts.len(), 1);
        assert!(result.conflicts[0].password_database);
        assert!(result.contains_password_database);
        assert_eq!(scan(dir.path(), 1).state, ScanState::Partial);
        assert_eq!(
            scan(&dir.path().join("nope"), 10).state,
            ScanState::Unavailable
        );
    }
}
