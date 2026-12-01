//! Runs the real binary against a real Syncthing and proves that it changes
//! nothing.

#[path = "../../core/tests/support/mod.rs"]
mod support;

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

use serde_json::Value;
use support::{Instance, RecordingProxy, eventually};

fn run(instance: &Instance, url: &str, args: &[&str]) -> (i32, Value, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_sync-everything"))
        .args(args)
        .arg("--json")
        .env_remove("SYNC_EVERYTHING_API_KEY")
        .env("SYNC_EVERYTHING_SYNCTHING_CONFIG", instance.config_xml())
        .env("SYNC_EVERYTHING_URL", url)
        .output()
        .unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    let all = stdout.clone() + &String::from_utf8_lossy(&output.stderr);
    (
        output.status.code().unwrap(),
        serde_json::from_str(&stdout).unwrap(),
        all,
    )
}

fn files(root: &Path) -> BTreeMap<String, (u64, std::time::SystemTime)> {
    let mut out = BTreeMap::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(dir).unwrap().map(Result::unwrap) {
            let meta = entry.metadata().unwrap();
            if meta.is_dir() {
                pending.push(entry.path());
            }
            out.insert(
                entry.path().display().to_string(),
                (meta.len(), meta.modified().unwrap()),
            );
        }
    }
    out
}

#[test]
fn every_command_only_reads() {
    let a = Instance::start();
    let data = tempfile::tempdir().unwrap();
    a.add_folder("solo", "Only here", &data.path().join("solo"), &[]);
    std::fs::write(data.path().join("solo/note.txt"), "hello").unwrap();
    a.scan("solo");
    let direct = format!("127.0.0.1:{}", a.gui_port);
    eventually("scan", || {
        let (_, v, _) = run(&a, &direct, &["folder", "solo"]);
        (v["data"]["global_files"] == 1 && v["data"]["state"] == "idle").then_some(())
    });

    let proxy = RecordingProxy::start(a.gui_port);
    let config_before = a.request("GET", "/rest/config", None);
    let xml_before = std::fs::read(a.config_xml()).unwrap();
    let files_before = files(data.path());

    for args in [
        &["status"][..],
        &["devices"],
        &["folders"],
        &["folder", "solo"],
        &["conflicts"],
        &["redundancy"],
    ] {
        let (code, value, output) = run(&a, &proxy.address, args);
        assert_eq!(code, 0, "{args:?}: {output}");
        assert_eq!(value["ok"], true);
        assert_eq!(value["schema_version"], 1);
        assert!(!output.contains(&a.api_key), "API key printed");
        assert!(!output.contains("note.txt"), "file name printed");
    }

    // A folder with a single copy is reported as at risk.
    let (_, value, _) = run(&a, &proxy.address, &["redundancy"]);
    assert_eq!(value["data"][0]["folder_id"], "solo");
    assert_eq!(value["data"][0]["redundancy"]["level"], "at_risk");

    let lines = proxy.request_lines();
    assert!(
        lines.len() >= 7 * 7,
        "only {} requests recorded",
        lines.len()
    );
    for line in &lines {
        assert!(line.starts_with("GET /rest/"), "not a read: {line}");
    }
    assert_eq!(a.request("GET", "/rest/config", None), config_before);
    assert_eq!(std::fs::read(a.config_xml()).unwrap(), xml_before);
    assert_eq!(files(data.path()), files_before);
}

#[test]
fn stable_errors_and_exit_codes() {
    let mut a = Instance::start();
    let url = format!("127.0.0.1:{}", a.gui_port);

    let (code, v, _) = run(&a, &url, &["folder", "missing"]);
    assert_eq!((code, v["error"]["code"].as_str()), (7, Some("not_found")));
    let (code, v, _) = run(&a, &url, &["delete-everything"]);
    assert_eq!((code, v["error"]["code"].as_str()), (2, Some("usage")));
    let (code, v, _) = run(&a, "192.0.2.1:8384", &["status"]);
    assert_eq!(
        (code, v["error"]["code"].as_str()),
        (3, Some("not_loopback"))
    );
    a.stop();
    let (code, v, _) = run(&a, &url, &["status"]);
    assert_eq!(
        (code, v["error"]["code"].as_str()),
        (4, Some("unreachable"))
    );
}
