//! Renders the real interface, without a window, from a real Syncthing.
//! Set `SYNC_EVERYTHING_SCREENSHOTS=<dir>` to also save PNG images.

#[path = "../../core/tests/support/mod.rs"]
mod support;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use sync_everything_core::Collector;
use sync_everything_core::platform::HostPlatform;
use sync_everything_core::syncthing::{Client, Connection};

use crate::i18n::{Language, Texts};
use crate::ui::{self, State, Tab};

fn render(
    state: &State,
    language: Language,
    tab: Tab,
    name: &str,
    visible: &[&str],
    absent: &[&str],
) {
    let texts = Texts::new(language);
    let mut current = tab;
    let mut styled = false;
    let mut harness = Harness::builder()
        .with_size(eframe::egui::vec2(900.0, 1100.0))
        .build_ui(|ui| {
            if !styled {
                ui::setup_style(ui.ctx());
                styled = true;
            }
            ui::draw(ui, &texts, state, &mut current);
        });
    harness.run();
    for text in visible {
        assert!(
            harness.query_all_by_label_contains(text).next().is_some(),
            "{name}: missing {text:?}"
        );
    }
    for text in absent {
        assert!(
            harness.query_all_by_label_contains(text).next().is_none(),
            "{name}: unexpected {text:?}"
        );
    }
    if let Ok(dir) = std::env::var("SYNC_EVERYTHING_SCREENSHOTS") {
        harness
            .render()
            .unwrap()
            .save(format!("{dir}/{name}.png"))
            .unwrap();
    }
}

#[test]
fn single_copy_folder_is_shown_as_at_risk() {
    let a = support::Instance::start();
    let nas = support::Instance::start();
    let files = tempfile::tempdir().unwrap();
    a.add_device(&nas, "NAS");
    nas.add_device(&a, "Desktop");
    a.add_folder("pictures", "Bilder", &files.path().join("a/pictures"), &[]);
    a.add_folder("docs", "Dokumente", &files.path().join("a/docs"), &[&nas]);
    nas.add_folder("docs", "Dokumente", &files.path().join("nas/docs"), &[&a]);
    for (folder, file) in [
        ("pictures", "photo.jpg"),
        ("pictures", "keys.kdbx"),
        (
            "pictures",
            "keys.sync-conflict-20260101-101500-ABCDEFG.kdbx",
        ),
        ("docs", "letter.txt"),
    ] {
        std::fs::write(files.path().join("a").join(folder).join(file), "test data").unwrap();
    }
    a.scan("pictures");
    a.scan("docs");

    let connection = Connection::from_config_file(&a.config_xml()).unwrap();
    let mut collector = Collector::new(Client::new(connection), &HostPlatform);
    let data = support::eventually("synchronised documents", || {
        let (s, d) = collector.collect().unwrap();
        let folder = |id: &str| s.folders.iter().find(|f| f.id == id).unwrap();
        (folder("docs").redundancy.confirmed.len() == 2
            && folder("pictures").global_files == Some(3))
        .then_some((s, d))
    });
    let mut state = State {
        data: Some(data),
        error: None,
    };

    render(
        &state,
        Language::German,
        Tab::Overview,
        "overview_de",
        &[
            "Handlungsbedarf",
            "„Bilder“ liegt nur auf diesem Gerät",
            "Passwort-Datenbank",
            "kein Backup",
            "Konfliktkopien: 1",
        ],
        &["„Dokumente“ liegt nur"],
    );
    render(
        &state,
        Language::English,
        Tab::Overview,
        "overview_en",
        &[
            "Action required",
            "“Bilder” exists only on this device",
            "Sync is not a backup",
        ],
        &["Handlungsbedarf"],
    );
    render(
        &state,
        Language::German,
        Tab::Devices,
        "devices_de",
        &["NAS", "Verbunden", "Dieses Gerät"],
        &[],
    );
    render(
        &state,
        Language::German,
        Tab::Folders,
        "folders_de",
        &[
            "Bilder",
            "Dokumente",
            "Versionierung ist ausgeschaltet",
            "Konfliktkopien (1)",
            "Geteilt mit: NAS",
        ],
        &[],
    );

    // Outdated data must never be presented as healthy.
    state.error = Some("unreachable");
    render(
        &state,
        Language::German,
        Tab::Devices,
        "stale_de",
        &["Status unbekannt", "nicht erreichbar", "veraltet"],
        &["Alles synchron"],
    );
}
