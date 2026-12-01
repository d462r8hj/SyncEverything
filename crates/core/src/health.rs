//! The three-state health status, modelled after the iCloud check mark.

use serde::Serialize;

/// Ordered from best to worst, so the overall status is the maximum.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Health {
    #[default]
    Synced,
    Syncing,
    ActionRequired,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueCode {
    Syncing,
    Conflicts,
    DeviceOffline,
    DevicePaused,
    FolderPaused,
    FolderError,
    FailedItems,
    FolderNotAccepted,
    RemoteFolderPaused,
    StatusUnknown,
    ConflictScanUnavailable,
}

impl IssueCode {
    pub fn health(self) -> Health {
        match self {
            IssueCode::Syncing => Health::Syncing,
            _ => Health::ActionRequired,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Issue {
    pub code: IssueCode,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count: Option<u64>,
}

impl Issue {
    pub fn new(code: IssueCode) -> Self {
        Issue {
            code,
            folder_id: None,
            count: None,
        }
    }

    pub fn folder(mut self, id: &str) -> Self {
        self.folder_id = Some(id.to_string());
        self
    }

    pub fn count(mut self, count: u64) -> Self {
        self.count = Some(count);
        self
    }
}

pub fn worst(issues: &[Issue]) -> Health {
    issues
        .iter()
        .map(|i| i.code.health())
        .max()
        .unwrap_or_default()
}
