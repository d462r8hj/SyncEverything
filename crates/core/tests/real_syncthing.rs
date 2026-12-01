//! End to end tests against real Syncthing instances.

mod support;

use support::{Instance, eventually};
use sync_everything_core::platform::HostPlatform;
use sync_everything_core::redundancy::Level;
use sync_everything_core::snapshot::{Folder, FolderState};
use sync_everything_core::syncthing::{ApiKey, Client, Connection, Error};
use sync_everything_core::{Collector, Health, IssueCode, LocalDetails, Snapshot};

fn collect(instance: &Instance) -> (Snapshot, LocalDetails) {
    let connection = Connection::from_config_file(&instance.config_xml()).unwrap();
    Collector::new(Client::new(connection), &HostPlatform)
        .collect()
        .unwrap()
}

fn folder<'a>(snapshot: &'a Snapshot, id: &str) -> &'a Folder {
    snapshot.folders.iter().find(|f| f.id == id).unwrap()
}

fn wait_for(a: &Instance, what: &str, check: impl Fn(&Snapshot) -> bool) -> Snapshot {
    eventually(what, || Some(collect(a).0).filter(|s| check(s)))
}

fn has(folder: &Folder, code: IssueCode) -> bool {
    folder.issues.iter().any(|i| i.code == code)
}

#[test]
fn life_of_a_shared_folder() {
    let a = Instance::start();
    let mut b = Instance::start();
    let files = tempfile::tempdir().unwrap();
    let (photos_a, photos_b) = (files.path().join("a/photos"), files.path().join("b/photos"));

    // Only on this device.
    a.add_folder("photos", "Pictures", &photos_a, &[]);
    std::fs::write(photos_a.join("cat.jpg"), "not really a cat").unwrap();
    std::fs::write(photos_a.join("vault.kdbx"), "opaque").unwrap();
    a.scan("photos");
    let s = wait_for(&a, "single copy", |s| {
        folder(s, "photos").global_files == Some(2)
            && folder(s, "photos").state == FolderState::Idle
    });
    let f = folder(&s, "photos");
    assert_eq!(f.redundancy.level, Level::AtRisk);
    assert_eq!(f.redundancy.confirmed, vec![a.id.clone()]);
    assert!(f.contains_password_database);
    assert!(!f.versioning.enabled);
    assert_eq!(s.devices.len(), 1);
    assert!(s.devices[0].this_device);
    assert_eq!(s.health, Health::Synced);

    // Shared with a device that has never been online.
    a.add_device(&b, "Handheld");
    a.request(
        "PATCH",
        "/rest/config/folders/photos",
        Some(serde_json::json!({
            "devices": [{"deviceID": b.id}],
            "versioning": {"type": "simple", "params": {"keep": "5"}},
        })),
    );
    // While dialling a peer that does not know us yet, Syncthing may briefly
    // report it as connected, so wait for the settled state.
    let s = wait_for(&a, "offline peer", |s| {
        s.devices.len() == 2 && !s.devices[1].connected
    });
    assert_eq!(folder(&s, "photos").redundancy.level, Level::AtRisk);
    assert_eq!(folder(&s, "photos").versioning.kind, "simple");
    assert_eq!(folder(&s, "photos").versioning.settings["keep"], "5");
    assert_eq!(s.devices[1].name, "Handheld");
    assert_eq!(s.devices[1].health, Health::ActionRequired);
    assert!(
        s.devices[1]
            .issues
            .iter()
            .any(|i| i.code == IssueCode::DeviceOffline)
    );

    // Connected, but the folder has not been accepted there.
    b.add_device(&a, "Desktop");
    let s = wait_for(&a, "not accepted", |s| {
        has(folder(s, "photos"), IssueCode::FolderNotAccepted)
    });
    assert_eq!(folder(&s, "photos").redundancy.level, Level::AtRisk);

    // Accepted and fully synchronised.
    b.add_folder("photos", "Pictures", &photos_b, &[&a]);
    let s = wait_for(&a, "two copies", |s| {
        folder(s, "photos").redundancy.level == Level::Redundant && s.health == Health::Synced
    });
    assert_eq!(folder(&s, "photos").redundancy.confirmed.len(), 2);
    assert!(photos_b.join("cat.jpg").is_file());

    // A conflict copy appears.
    let conflict = "vault.sync-conflict-20260101-101500-ABCDEFG.kdbx";
    std::fs::write(photos_a.join(conflict), "opaque too").unwrap();
    let (s, details) = collect(&a);
    let f = folder(&s, "photos");
    assert_eq!(f.conflicts.count, 1);
    assert_eq!(f.conflicts.newest.as_deref(), Some("2026-01-01T10:15:00"));
    assert!(f.conflicts.affects_password_database);
    assert_eq!(s.health, Health::ActionRequired);
    assert_eq!(
        details.conflict_files["photos"][0].path.to_str(),
        Some(conflict)
    );
    let serialized = serde_json::to_string(&s).unwrap();
    for secret in [conflict, "cat.jpg", &a.api_key, photos_a.to_str().unwrap()] {
        assert!(!serialized.contains(secret), "snapshot leaks {secret}");
    }
    std::fs::remove_file(photos_a.join(conflict)).unwrap();
    a.scan("photos");
    wait_for(&a, "synchronised again", |s| {
        folder(s, "photos").redundancy.level == Level::Redundant && s.health == Health::Synced
    });

    // The second copy goes offline: remembered, but not confirmed.
    b.stop();
    let s = wait_for(&a, "peer offline", |s| !s.devices[1].connected);
    assert_eq!(folder(&s, "photos").redundancy.level, Level::Unconfirmed);
    assert!(s.devices[1].last_seen.is_some());
    assert_eq!(s.health, Health::ActionRequired);

    // New data while the peer is away exists only here.
    std::fs::write(photos_a.join("dog.jpg"), "new picture").unwrap();
    a.scan("photos");
    wait_for(&a, "new file only here", |s| {
        folder(s, "photos").redundancy.level == Level::AtRisk
    });

    // A paused folder must never look fine.
    a.request(
        "PATCH",
        "/rest/config/folders/photos",
        Some(serde_json::json!({"paused": true})),
    );
    let s = wait_for(&a, "paused", |s| {
        folder(s, "photos").state == FolderState::Paused
    });
    assert_eq!(folder(&s, "photos").redundancy.level, Level::Unknown);
    assert_eq!(folder(&s, "photos").health, Health::ActionRequired);
}

#[test]
fn missing_folder_directory_needs_action() {
    let a = Instance::start();
    let files = tempfile::tempdir().unwrap();
    let path = files.path().join("books");
    a.add_folder("books", "Books", &path, &[]);
    std::fs::write(path.join("x.epub"), "x").unwrap();
    a.scan("books");
    wait_for(&a, "scanned", |s| {
        folder(s, "books").global_files == Some(1)
    });
    std::fs::remove_dir_all(&path).unwrap();
    // Syncthing notices on its next scan; the request itself reports an error.
    let _ = a.try_request("POST", "/rest/db/scan?folder=books", None);
    let s = wait_for(&a, "folder error", |s| {
        folder(s, "books").state == FolderState::Error
    });
    let f = folder(&s, "books");
    assert_eq!(f.health, Health::ActionRequired);
    assert_ne!(f.redundancy.level, Level::Redundant);
    assert!(has(f, IssueCode::ConflictScanUnavailable));
}

#[test]
fn wrong_key_and_stopped_instance_are_reported() {
    let mut a = Instance::start();
    let address = format!("127.0.0.1:{}", a.gui_port);
    let wrong = Connection::new(&address, ApiKey::new("wrong")).unwrap();
    assert!(matches!(
        Client::new(wrong).system_status(),
        Err(Error::Unauthorized)
    ));
    a.stop();
    let gone = Connection::new(&address, ApiKey::new("any")).unwrap();
    assert!(matches!(
        Client::new(gone).system_status(),
        Err(Error::Unreachable(_))
    ));
}
