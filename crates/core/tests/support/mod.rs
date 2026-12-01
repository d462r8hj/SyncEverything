//! Starts real, isolated Syncthing instances for tests: temporary home, random
//! ports, loopback only, discovery, relays, NAT and reporting switched off.
//! The user's own Syncthing is never touched. This helper is the only code in
//! the repository that writes to a Syncthing API.

#![allow(dead_code)]

use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn binary() -> String {
    std::env::var("SYNCTHING_BIN").unwrap_or_else(|_| "syncthing".into())
}

pub fn eventually<T>(what: &str, mut check: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(90);
    loop {
        if let Some(value) = check() {
            return value;
        }
        assert!(Instant::now() < deadline, "timed out waiting for: {what}");
        std::thread::sleep(Duration::from_millis(250));
    }
}

pub struct Instance {
    pub home: tempfile::TempDir,
    pub gui_port: u16,
    pub sync_port: u16,
    pub api_key: String,
    pub id: String,
    process: Option<Child>,
}

impl Instance {
    pub fn start() -> Self {
        let home = tempfile::tempdir().unwrap();
        let generated = Command::new(binary())
            .arg("generate")
            .arg(format!("--home={}", home.path().display()))
            .arg("--no-port-probing")
            .output()
            .expect(
                "Syncthing is required for these tests (set SYNCTHING_BIN if it is not on PATH)",
            );
        assert!(generated.status.success(), "syncthing generate failed");

        let sync_port = free_port();
        let config_path = home.path().join("config.xml");
        let mut config = std::fs::read_to_string(&config_path).unwrap();
        for (tag, value) in [
            ("listenAddress", format!("tcp://127.0.0.1:{sync_port}")),
            ("globalAnnounceEnabled", "false".into()),
            ("localAnnounceEnabled", "false".into()),
            ("relaysEnabled", "false".into()),
            ("natEnabled", "false".into()),
            ("urAccepted", "-1".into()),
            ("crashReportingEnabled", "false".into()),
            ("autoUpgradeIntervalH", "0".into()),
            ("startBrowser", "false".into()),
        ] {
            let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
            let start = config.find(&open).unwrap_or_else(|| panic!("no {tag}")) + open.len();
            let end = start + config[start..].find(&close).unwrap();
            config.replace_range(start..end, &value);
        }
        let gui_port = free_port();
        // The application reads the address from config.xml, so write it there.
        let gui = config.find("<gui ").unwrap();
        let start = gui + config[gui..].find("<address>").unwrap() + "<address>".len();
        let end = start + config[start..].find("</address>").unwrap();
        config.replace_range(start..end, &format!("127.0.0.1:{gui_port}"));
        std::fs::write(&config_path, &config).unwrap();
        let api_key = config
            .split("<apikey>")
            .nth(1)
            .unwrap()
            .split('<')
            .next()
            .unwrap()
            .to_string();

        let mut instance = Instance {
            home,
            gui_port,
            sync_port,
            api_key,
            id: String::new(),
            process: None,
        };
        instance.launch();
        instance
    }

    pub fn launch(&mut self) {
        let child = Command::new(binary())
            .arg("serve")
            // Without this Syncthing runs as a supervisor plus a child, and
            // killing the supervisor would leave the child running.
            .env("STMONITORED", "yes")
            .arg(format!("--home={}", self.home.path().display()))
            .args([
                "--no-browser",
                "--no-restart",
                "--no-upgrade",
                "--no-port-probing",
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        self.process = Some(child);
        self.id = eventually("Syncthing API", || {
            self.try_request("GET", "/rest/system/status", None)
                .ok()
                .and_then(|v| v["myID"].as_str().map(String::from))
        });
    }

    pub fn stop(&mut self) {
        if let Some(mut child) = self.process.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    pub fn config_xml(&self) -> PathBuf {
        self.home.path().join("config.xml")
    }

    pub fn try_request(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> Result<Value, String> {
        let agent: ureq::Agent = ureq::Agent::config_builder().proxy(None).build().into();
        let request = ureq::http::Request::builder()
            .method(method)
            .uri(format!("http://127.0.0.1:{}{path}", self.gui_port))
            .header("X-API-Key", &self.api_key)
            .body(body.map(|b| b.to_string()).unwrap_or_default())
            .unwrap();
        let mut response = agent.run(request).map_err(|e| e.to_string())?;
        let text = response
            .body_mut()
            .read_to_string()
            .map_err(|e| e.to_string())?;
        Ok(serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    pub fn request(&self, method: &str, path: &str, body: Option<Value>) -> Value {
        self.try_request(method, path, body)
            .unwrap_or_else(|e| panic!("{method} {path}: {e}"))
    }

    pub fn add_device(&self, other: &Instance, name: &str) {
        self.request(
            "POST",
            "/rest/config/devices",
            Some(json!({
                "deviceID": other.id, "name": name,
                "addresses": [format!("tcp://127.0.0.1:{}", other.sync_port)],
            })),
        );
    }

    pub fn add_folder(&self, id: &str, label: &str, path: &Path, peers: &[&Instance]) {
        std::fs::create_dir_all(path).unwrap();
        let devices: Vec<Value> = peers.iter().map(|p| json!({"deviceID": p.id})).collect();
        self.request(
            "POST",
            "/rest/config/folders",
            Some(json!({
                "id": id, "label": label, "path": path, "devices": devices,
                "fsWatcherDelayS": 1,
            })),
        );
    }

    pub fn scan(&self, folder: &str) {
        self.request("POST", &format!("/rest/db/scan?folder={folder}"), None);
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Forwards to a Syncthing GUI port and records every HTTP request line.
pub struct RecordingProxy {
    pub address: String,
    seen: Arc<Mutex<Vec<u8>>>,
}

impl RecordingProxy {
    pub fn start(target_port: u16) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            for client in listener.incoming().flatten() {
                let server = TcpStream::connect(("127.0.0.1", target_port)).unwrap();
                let (mut from_client, mut to_server) =
                    (client.try_clone().unwrap(), server.try_clone().unwrap());
                let log = log.clone();
                std::thread::spawn(move || {
                    let mut buffer = [0u8; 8192];
                    while let Ok(n @ 1..) = from_client.read(&mut buffer) {
                        log.lock().unwrap().extend_from_slice(&buffer[..n]);
                        if to_server.write_all(&buffer[..n]).is_err() {
                            break;
                        }
                    }
                    let _ = to_server.shutdown(Shutdown::Write);
                });
                let (mut from_server, mut to_client) = (server, client);
                std::thread::spawn(move || {
                    let _ = std::io::copy(&mut from_server, &mut to_client);
                });
            }
        });
        RecordingProxy { address, seen }
    }

    /// Request lines such as `GET /rest/system/status HTTP/1.1`.
    pub fn request_lines(&self) -> Vec<String> {
        String::from_utf8_lossy(&self.seen.lock().unwrap())
            .split("\r\n")
            .filter(|l| l.ends_with(" HTTP/1.1"))
            .map(String::from)
            .collect()
    }
}
