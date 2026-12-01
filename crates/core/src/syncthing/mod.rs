//! Read-only client for the local Syncthing REST API.

mod connection;
mod types;

pub use connection::{ApiKey, Connection};
pub use types::*;

use std::time::Duration;

use serde::de::DeserializeOwned;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("no Syncthing configuration or API key found")]
    NotConfigured,
    #[error("cannot read Syncthing configuration {path}: {reason}")]
    BadConfig { path: String, reason: String },
    #[error("only a local (loopback) Syncthing address is allowed")]
    NotLoopback,
    #[error("Syncthing is not reachable: {0}")]
    Unreachable(String),
    #[error("Syncthing rejected the API key")]
    Unauthorized,
    #[error("Syncthing answered {path} with HTTP status {status}")]
    Status { path: &'static str, status: u16 },
    #[error("unexpected answer from {path}: {reason}")]
    Decode { path: &'static str, reason: String },
}

impl Error {
    /// Stable machine readable identifier.
    pub fn code(&self) -> &'static str {
        match self {
            Error::NotConfigured => "not_configured",
            Error::BadConfig { .. } => "bad_config",
            Error::NotLoopback => "not_loopback",
            Error::Unreachable(_) => "unreachable",
            Error::Unauthorized => "unauthorized",
            Error::Status { .. } => "api_status",
            Error::Decode { .. } => "api_decode",
        }
    }

    /// Whether the error only concerns one request, so that the rest of a
    /// snapshot is still meaningful.
    pub fn is_local_to_request(&self) -> bool {
        matches!(self, Error::Status { .. })
    }
}

/// Talks to one Syncthing instance.
///
/// There is deliberately no method for any HTTP verb other than `GET`, and the
/// set of reachable endpoints is fixed by the methods below.
pub struct Client {
    connection: Connection,
    agent: ureq::Agent,
}

impl Client {
    pub fn new(connection: Connection) -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(15)))
            // The API key must never leave this machine.
            .proxy(None)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .http_status_as_error(false)
            // Syncthing uses a self signed certificate; the address is
            // guaranteed to be loopback by `Connection`.
            .tls_config(
                ureq::tls::TlsConfig::builder()
                    .disable_verification(true)
                    .build(),
            )
            .build();
        Client {
            connection,
            agent: config.into(),
        }
    }

    fn get<T: DeserializeOwned>(
        &self,
        path: &'static str,
        query: &[(&str, &str)],
    ) -> Result<T, Error> {
        let mut request = self
            .agent
            .get(format!("{}{path}", self.connection.base_url()))
            .header("X-API-Key", self.connection.api_key().expose());
        for (name, value) in query {
            request = request.query(name, value);
        }
        let mut response = request
            .call()
            .map_err(|e| Error::Unreachable(e.to_string()))?;
        match response.status().as_u16() {
            200 => response
                .body_mut()
                .with_config()
                .limit(32 * 1024 * 1024)
                .read_json()
                .map_err(|e| Error::Decode {
                    path,
                    reason: e.to_string(),
                }),
            401 | 403 => Err(Error::Unauthorized),
            status => Err(Error::Status { path, status }),
        }
    }

    pub fn system_status(&self) -> Result<SystemStatus, Error> {
        self.get("/rest/system/status", &[])
    }

    pub fn version(&self) -> Result<Version, Error> {
        self.get("/rest/system/version", &[])
    }

    pub fn devices(&self) -> Result<Vec<DeviceConfig>, Error> {
        self.get("/rest/config/devices", &[])
    }

    pub fn folders(&self) -> Result<Vec<FolderConfig>, Error> {
        self.get("/rest/config/folders", &[])
    }

    pub fn connections(&self) -> Result<Connections, Error> {
        self.get("/rest/system/connections", &[])
    }

    pub fn device_stats(&self) -> Result<DeviceStats, Error> {
        self.get("/rest/stats/device", &[])
    }

    pub fn folder_status(&self, folder: &str) -> Result<FolderStatus, Error> {
        self.get("/rest/db/status", &[("folder", folder)])
    }

    pub fn completion(&self, folder: &str, device: &str) -> Result<Completion, Error> {
        self.get(
            "/rest/db/completion",
            &[("folder", folder), ("device", device)],
        )
    }
}
