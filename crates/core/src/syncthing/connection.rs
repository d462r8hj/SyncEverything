//! Where Syncthing listens and which key opens it.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::Path;

use super::Error;
use crate::platform::Platform;

pub const ENV_URL: &str = "SYNC_EVERYTHING_URL";
pub const ENV_API_KEY: &str = "SYNC_EVERYTHING_API_KEY";
pub const ENV_CONFIG: &str = "SYNC_EVERYTHING_SYNCTHING_CONFIG";

const DEFAULT_ADDRESS: &str = "127.0.0.1:8384";

/// The Syncthing API key. It cannot be printed, formatted or serialized.
#[derive(Clone)]
pub struct ApiKey(String);

impl ApiKey {
    pub fn new(key: impl Into<String>) -> Self {
        ApiKey(key.into())
    }

    pub(super) fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ApiKey(redacted)")
    }
}

#[derive(Debug, Clone)]
pub struct Connection {
    base_url: String,
    api_key: ApiKey,
}

impl Connection {
    /// Accepts `host:port`, optionally prefixed by `http://` or `https://`.
    /// Anything that is not a loopback address is refused.
    pub fn new(address: &str, api_key: ApiKey) -> Result<Self, Error> {
        let (scheme, rest) = match address.split_once("://") {
            Some((s @ ("http" | "https"), rest)) => (s, rest),
            Some(_) => return Err(Error::NotLoopback),
            None => ("http", address),
        };
        let rest = rest.strip_suffix('/').unwrap_or(rest);
        let socket = parse_loopback(rest).ok_or(Error::NotLoopback)?;
        Ok(Connection {
            base_url: format!("{scheme}://{socket}"),
            api_key,
        })
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub(super) fn api_key(&self) -> &ApiKey {
        &self.api_key
    }

    /// Reads only the GUI address, the TLS flag and the API key from a
    /// Syncthing `config.xml`. Nothing else in the file is looked at.
    pub fn from_config_file(path: &Path) -> Result<Self, Error> {
        let bad = |reason: String| Error::BadConfig {
            path: path.display().to_string(),
            reason,
        };
        let text = std::fs::read_to_string(path).map_err(|e| bad(e.to_string()))?;
        // The parser error may quote the document, so it is not forwarded.
        let document = roxmltree::Document::parse(&text).map_err(|_| bad("invalid XML".into()))?;
        let gui = document
            .root_element()
            .children()
            .find(|n| n.has_tag_name("gui"))
            .ok_or_else(|| bad("no <gui> section".into()))?;
        let child = |name: &str| {
            gui.children()
                .find(|n| n.has_tag_name(name))
                .and_then(|n| n.text())
                .map(str::trim)
                .filter(|t| !t.is_empty())
        };
        let key = child("apikey").ok_or_else(|| bad("no API key".into()))?;
        let address = child("address").unwrap_or(DEFAULT_ADDRESS);
        let address = if gui.attribute("tls") == Some("true") {
            format!("https://{address}")
        } else {
            address.to_string()
        };
        Connection::new(&address, ApiKey::new(key))
    }

    /// Environment variables win, otherwise the first `config.xml` found.
    pub fn discover(platform: &dyn Platform) -> Result<Self, Error> {
        let var = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
        let url = var(ENV_URL);
        if let Some(key) = var(ENV_API_KEY) {
            let address = url.as_deref().unwrap_or(DEFAULT_ADDRESS);
            return Connection::new(address, ApiKey::new(key));
        }
        let found = match var(ENV_CONFIG) {
            Some(path) => Connection::from_config_file(Path::new(&path))?,
            None => {
                let path = platform
                    .syncthing_config_candidates()
                    .into_iter()
                    .find(|p| p.is_file())
                    .ok_or(Error::NotConfigured)?;
                Connection::from_config_file(&path)?
            }
        };
        match url {
            Some(url) => Connection::new(&url, found.api_key),
            None => Ok(found),
        }
    }
}

/// A wildcard listen address is reachable through loopback, so it is mapped.
fn parse_loopback(address: &str) -> Option<SocketAddr> {
    let address = match address.strip_prefix("localhost:") {
        Some(port) => format!("127.0.0.1:{port}"),
        None if address.starts_with(':') => format!("127.0.0.1{address}"),
        None => address.to_string(),
    };
    let mut socket: SocketAddr = address.parse().ok()?;
    if socket.ip().is_unspecified() {
        socket.set_ip(match socket.ip() {
            IpAddr::V4(_) => Ipv4Addr::LOCALHOST.into(),
            IpAddr::V6(_) => Ipv6Addr::LOCALHOST.into(),
        });
    }
    socket.ip().is_loopback().then_some(socket)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(address: &str) -> Option<String> {
        Connection::new(address, ApiKey::new("k"))
            .ok()
            .map(|c| c.base_url().to_string())
    }

    #[test]
    fn accepts_only_loopback() {
        assert_eq!(url("127.0.0.1:8384").unwrap(), "http://127.0.0.1:8384");
        assert_eq!(url("https://localhost:1/").unwrap(), "https://127.0.0.1:1");
        assert_eq!(url("0.0.0.0:8384").unwrap(), "http://127.0.0.1:8384");
        assert_eq!(url(":8384").unwrap(), "http://127.0.0.1:8384");
        assert_eq!(url("[::]:8384").unwrap(), "http://[::1]:8384");
        for bad in [
            "192.168.1.5:8384",
            "example.com:8384",
            "localhost.example.com:80",
            "http://127.0.0.1:80@example.com:80",
            "http://127.0.0.1:80/path",
            "ftp://127.0.0.1:21",
            "unix:///run/st.sock",
        ] {
            assert_eq!(url(bad), None, "{bad}");
        }
    }

    #[test]
    fn api_key_is_never_formatted() {
        let c = Connection::new("127.0.0.1:1", ApiKey::new("TOPSECRET")).unwrap();
        assert!(!format!("{c:?}").contains("TOPSECRET"));
    }

    #[test]
    fn reads_config_xml() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.xml");
        std::fs::write(
            &path,
            r#"<configuration><gui tls="true"><address>127.0.0.1:9000</address>
               <password>hash</password><apikey>abc</apikey></gui></configuration>"#,
        )
        .unwrap();
        let c = Connection::from_config_file(&path).unwrap();
        assert_eq!(c.base_url(), "https://127.0.0.1:9000");
        assert_eq!(c.api_key().expose(), "abc");
    }
}
