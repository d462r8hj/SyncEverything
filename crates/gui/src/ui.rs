//! Drawing only. All data comes from the core.

use eframe::egui::{self, Color32, RichText, Ui};
use sync_everything_core::conflicts::ScanState;
use sync_everything_core::redundancy::Level;
use sync_everything_core::snapshot::{Device, Folder};
use sync_everything_core::{Health, Issue, LocalDetails, Snapshot};

use crate::i18n::Texts;

/// Minimum height of anything clickable, sized for touch on a Steam Deck.
const TOUCH_TARGET: f32 = 48.0;
const SHOWN_CONFLICTS: usize = 50;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Overview,
    Devices,
    Folders,
}

#[derive(Default)]
pub struct State {
    /// The most recent successful snapshot.
    pub data: Option<(Snapshot, LocalDetails)>,
    /// Error code of the most recent attempt, if it failed.
    pub error: Option<&'static str>,
}

pub fn setup_style(ctx: &egui::Context) {
    ctx.all_styles_mut(|style| {
        use egui::{FontFamily::Proportional, FontId, TextStyle};
        // The default body text is too faint for small handheld screens.
        style.visuals.widgets.noninteractive.fg_stroke.color = if style.visuals.dark_mode {
            Color32::from_gray(215)
        } else {
            Color32::from_gray(35)
        };
        style.spacing.interact_size.y = TOUCH_TARGET;
        style.spacing.button_padding = egui::vec2(18.0, 12.0);
        style.spacing.item_spacing = egui::vec2(10.0, 10.0);
        for (text_style, size) in [
            (TextStyle::Heading, 24.0),
            (TextStyle::Body, 17.0),
            (TextStyle::Button, 18.0),
            (TextStyle::Small, 14.0),
        ] {
            style
                .text_styles
                .insert(text_style, FontId::new(size, Proportional));
        }
    });
}

/// Enum values are named exactly like in the JSON output.
fn key(value: impl serde::Serialize) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(String::from))
        .unwrap_or_default()
}

fn color(ui: &Ui, health: Option<Health>) -> Color32 {
    let dark = ui.visuals().dark_mode;
    match health {
        Some(Health::Synced) if dark => Color32::from_rgb(90, 200, 120),
        Some(Health::Synced) => Color32::from_rgb(25, 125, 60),
        Some(Health::Syncing) if dark => Color32::from_rgb(100, 170, 250),
        Some(Health::Syncing) => Color32::from_rgb(25, 95, 190),
        Some(Health::ActionRequired) if dark => Color32::from_rgb(250, 170, 70),
        Some(Health::ActionRequired) => Color32::from_rgb(165, 85, 0),
        None => ui.visuals().weak_text_color(),
    }
}

fn health_text(texts: &Texts, health: Option<Health>) -> String {
    texts.get(match health {
        Some(Health::Synced) => "health.synced",
        Some(Health::Syncing) => "health.syncing",
        Some(Health::ActionRequired) => "health.action_required",
        None => "health.unknown",
    })
}

/// The status symbol is painted, because the bundled fonts lack such glyphs.
fn icon(ui: &mut Ui, health: Option<Health>, size: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(size), egui::Sense::hover());
    let painter = ui.painter();
    let center = rect.center();
    painter.circle_filled(center, size / 2.0, color(ui, health));
    let ink = ui.visuals().extreme_bg_color;
    let stroke = egui::Stroke::new(size * 0.11, ink);
    let at = |x: f32, y: f32| center + egui::vec2(x, y) * size;
    match health {
        // Check mark.
        Some(Health::Synced) => {
            painter.line_segment([at(-0.24, 0.02), at(-0.07, 0.2)], stroke);
            painter.line_segment([at(-0.07, 0.2), at(0.26, -0.17)], stroke);
        }
        // Three dots: in progress.
        Some(Health::Syncing) => {
            for x in [-0.23, 0.0, 0.23] {
                painter.circle_filled(at(x, 0.0), size * 0.075, ink);
            }
        }
        // Exclamation mark.
        Some(Health::ActionRequired) => {
            painter.line_segment([at(0.0, -0.27), at(0.0, 0.07)], stroke);
            painter.circle_filled(at(0.0, 0.24), size * 0.065, ink);
        }
        // Dash.
        None => {
            painter.line_segment([at(-0.2, 0.0), at(0.2, 0.0)], stroke);
        }
    }
}

/// A symbol plus words, so the status never depends on colour alone.
fn status_line(ui: &mut Ui, health: Option<Health>, text: String, size: f32) {
    ui.horizontal(|ui| {
        icon(ui, health, size);
        ui.add(
            egui::Label::new(
                RichText::new(text)
                    .color(color(ui, health))
                    .size(size)
                    .strong(),
            )
            .wrap(),
        );
    });
}

fn badge(ui: &mut Ui, texts: &Texts, health: Option<Health>, size: f32) {
    status_line(ui, health, health_text(texts, health), size);
}

fn card(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    egui::Frame::group(ui.style())
        .inner_margin(14)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
}

fn bytes(n: u64) -> String {
    let mut value = n as f64;
    let mut unit = "B";
    for next in ["KiB", "MiB", "GiB", "TiB"] {
        if value < 1024.0 {
            break;
        }
        value /= 1024.0;
        unit = next;
    }
    if unit == "B" {
        format!("{n} B")
    } else {
        format!("{value:.1} {unit}")
    }
}

fn device_name(snapshot: &Snapshot, id: &str) -> String {
    snapshot
        .devices
        .iter()
        .find(|d| d.id == id)
        .map(|d| {
            if d.name.is_empty() {
                id.chars().take(7).collect()
            } else {
                d.name.clone()
            }
        })
        .unwrap_or_else(|| id.chars().take(7).collect())
}

fn folder_name(snapshot: &Snapshot, id: &str) -> String {
    snapshot
        .folders
        .iter()
        .find(|f| f.id == id)
        .map_or_else(|| id.to_string(), |f| f.label.clone())
}

fn issue_text(texts: &Texts, snapshot: &Snapshot, issue: &Issue) -> String {
    let count = issue.count.unwrap_or(0).to_string();
    let text = texts.fill(&format!("issue.{}", key(issue.code)), &[("count", &count)]);
    match &issue.folder_id {
        Some(id) => format!("{}: {text}", folder_name(snapshot, id)),
        None => text,
    }
}

/// The concrete sentence about what is missing, or `None` if nothing is.
pub fn redundancy_hint(texts: &Texts, snapshot: &Snapshot, folder: &Folder) -> Option<String> {
    let r = &folder.redundancy;
    let name = [("folder", folder.label.as_str())];
    Some(match r.level {
        Level::Redundant | Level::Empty => return None,
        Level::Unconfirmed => texts.fill("redundancy.unconfirmed", &name),
        Level::Unknown if r.local_ignore_patterns => {
            texts.fill("redundancy.unknown_ignores", &name)
        }
        Level::Unknown => texts.fill("redundancy.unknown", &name),
        Level::AtRisk => {
            let copies: Vec<&String> = r.confirmed.iter().chain(&r.last_known).collect();
            let mut text = match copies.first() {
                Some(id) if **id == snapshot.profile.device_id => {
                    texts.fill("redundancy.only_here", &name)
                }
                Some(id) => texts.fill(
                    "redundancy.single_remote",
                    &[name[0], ("device", &device_name(snapshot, id))],
                ),
                None => texts.fill("redundancy.no_complete", &name),
            };
            if !folder.shared_with.is_empty() {
                text = format!("{text} {}", texts.get("redundancy.suggest_wait"));
            }
            text
        }
    })
}

fn overview(ui: &mut Ui, texts: &Texts, snapshot: &Snapshot) {
    ui.heading(texts.get("overview.redundancy"));
    if snapshot.folders.is_empty() {
        ui.label(texts.get("overview.no_folders"));
    }
    // Password databases first, then by severity.
    let mut hints: Vec<(&Folder, String)> = snapshot
        .folders
        .iter()
        .filter_map(|f| redundancy_hint(texts, snapshot, f).map(|h| (f, h)))
        .collect();
    hints.sort_by_key(|(f, _)| {
        (
            f.redundancy.level != Level::AtRisk,
            !f.contains_password_database,
        )
    });
    if hints.is_empty() && !snapshot.folders.is_empty() {
        ui.label(texts.get("overview.redundancy_ok"));
    }
    for (folder, hint) in hints {
        card(ui, |ui| {
            let level = texts.get(&format!(
                "redundancy.level.{}",
                key(folder.redundancy.level)
            ));
            status_line(ui, Some(Health::ActionRequired), level, 18.0);
            ui.label(hint);
            if folder.contains_password_database {
                ui.label(RichText::new(texts.get("redundancy.password_db")).strong());
            }
        });
    }
    ui.label(texts.get("overview.not_backup"));
    ui.small(texts.get("overview.limit_ignores"));
    ui.small(texts.get("overview.coverage"));

    // Folder problems are listed once through the device they were seen on.
    let issues: Vec<(&Device, &Issue)> = snapshot
        .devices
        .iter()
        .flat_map(|d| d.issues.iter().map(move |i| (d, i)))
        .collect();
    if !issues.is_empty() {
        ui.add_space(12.0);
        ui.heading(texts.get("overview.issues"));
        for (device, issue) in issues {
            ui.label(format!(
                "•  {} – {}",
                device_name(snapshot, &device.id),
                issue_text(texts, snapshot, issue)
            ));
        }
    }
}

fn devices(ui: &mut Ui, texts: &Texts, snapshot: &Snapshot, stale: bool) {
    for device in &snapshot.devices {
        card(ui, |ui| {
            ui.heading(device_name(snapshot, &device.id));
            badge(ui, texts, (!stale).then_some(device.health), 18.0);
            ui.label(texts.get(if device.this_device {
                "device.this"
            } else if device.paused {
                "device.paused"
            } else if device.connected {
                "device.online"
            } else {
                "device.offline"
            }));
            if !device.this_device && !device.connected {
                ui.label(match &device.last_seen {
                    Some(time) => texts.fill("device.last_seen", &[("time", time)]),
                    None => texts.get("device.never_seen"),
                });
            }
            if device.untrusted {
                ui.label(texts.get("device.untrusted"));
            }
            if !device.folder_ids.is_empty() {
                let names: Vec<String> = device
                    .folder_ids
                    .iter()
                    .map(|id| folder_name(snapshot, id))
                    .collect();
                ui.label(texts.fill("device.folders", &[("names", &names.join(", "))]));
            }
            for issue in &device.issues {
                ui.label(format!("•  {}", issue_text(texts, snapshot, issue)));
            }
        });
    }
}

fn versioning(ui: &mut Ui, texts: &Texts, folder: &Folder) {
    let v = &folder.versioning;
    if !v.enabled {
        ui.label(
            RichText::new(texts.get("folder.versioning_off"))
                .color(color(ui, Some(Health::ActionRequired))),
        );
        return;
    }
    let mut kind = match v.kind.as_str() {
        "simple" => texts.get("versioning.simple"),
        "staggered" => texts.get("versioning.staggered"),
        "trashcan" => texts.get("versioning.trashcan"),
        "external" => texts.get("versioning.external"),
        other => other.to_string(),
    };
    for (setting, value) in &v.settings {
        let text = texts.fill(
            &format!("versioning.setting.{setting}"),
            &[("value", value)],
        );
        kind = format!("{kind}, {text}");
    }
    ui.label(texts.fill("folder.versioning", &[("kind", &kind)]));
}

fn folders(ui: &mut Ui, texts: &Texts, snapshot: &Snapshot, details: &LocalDetails, stale: bool) {
    if snapshot.folders.is_empty() {
        ui.label(texts.get("overview.no_folders"));
    }
    for folder in &snapshot.folders {
        card(ui, |ui| {
            ui.heading(&folder.label);
            badge(ui, texts, (!stale).then_some(folder.health), 18.0);
            if let Some(path) = details.folder_paths.get(&folder.id) {
                ui.label(texts.fill("folder.path", &[("path", &path.display().to_string())]));
            }
            let state = texts.get(&format!("folder.state.{}", key(folder.state)));
            ui.label(texts.fill("folder.state", &[("state", &state)]));
            if let (Some(files), Some(size)) = (folder.global_files, folder.global_bytes) {
                let files = files.to_string();
                ui.label(texts.fill("folder.files", &[("files", &files), ("size", &bytes(size))]));
            }
            if folder.shared_with.is_empty() {
                ui.label(texts.get("folder.not_shared"));
            } else {
                let names: Vec<String> = folder
                    .shared_with
                    .iter()
                    .map(|id| device_name(snapshot, id))
                    .collect();
                ui.label(texts.fill("folder.shared_with", &[("names", &names.join(", "))]));
            }
            let r = &folder.redundancy;
            ui.label(texts.fill(
                "folder.copies",
                &[
                    (
                        "level",
                        &texts.get(&format!("redundancy.level.{}", key(r.level))),
                    ),
                    ("confirmed", &r.confirmed.len().to_string()),
                    ("last_known", &r.last_known.len().to_string()),
                ],
            ));
            versioning(ui, texts, folder);
            for issue in &folder.issues {
                ui.label(format!("•  {}", issue_text(texts, snapshot, issue)));
            }
            if folder.conflicts.scan == Some(ScanState::Partial) {
                ui.label(texts.get("conflicts.partial"));
            }
            let Some(files) = details
                .conflict_files
                .get(&folder.id)
                .filter(|f| !f.is_empty())
            else {
                return;
            };
            let title = texts.fill("conflicts.title", &[("count", &files.len().to_string())]);
            egui::CollapsingHeader::new(title)
                .id_salt(&folder.id)
                .show(ui, |ui| {
                    if folder.conflicts.affects_password_database {
                        ui.label(texts.get("conflicts.keepass"));
                    }
                    for file in files.iter().take(SHOWN_CONFLICTS) {
                        ui.label(file.path.display().to_string());
                    }
                    if files.len() > SHOWN_CONFLICTS {
                        let more = (files.len() - SHOWN_CONFLICTS).to_string();
                        ui.label(texts.fill("conflicts.more", &[("count", &more)]));
                    }
                });
        });
    }
}

/// Draws the whole window. Returns `true` if a refresh was requested.
pub fn draw(ui: &mut Ui, texts: &Texts, state: &State, tab: &mut Tab) -> bool {
    let mut refresh = false;
    let stale = state.error.is_some();
    egui::Panel::top("header").show(ui, |ui| {
        ui.add_space(8.0);
        // An outdated snapshot must never show a green check mark.
        let health = state
            .data
            .as_ref()
            .filter(|_| !stale)
            .map(|(s, _)| s.health);
        badge(ui, texts, health, 26.0);
        ui.horizontal_wrapped(|ui| {
            for (value, label) in [
                (Tab::Overview, "tab.overview"),
                (Tab::Devices, "tab.devices"),
                (Tab::Folders, "tab.folders"),
            ] {
                ui.selectable_value(tab, value, texts.get(label));
            }
            refresh = ui.button(texts.get("action.refresh")).clicked();
        });
        ui.add_space(4.0);
    });
    egui::CentralPanel::default().show(ui, |ui| {
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                if let Some(code) = state.error {
                    card(ui, |ui| {
                        ui.heading(texts.get("error.title"));
                        ui.label(texts.get(&format!("error.{code}")));
                        if state.data.is_some() {
                            ui.label(texts.get("error.stale"));
                        }
                    });
                }
                match &state.data {
                    None if state.error.is_none() => {
                        ui.label(texts.get("loading"));
                    }
                    None => {}
                    Some((snapshot, details)) => match tab {
                        Tab::Overview => overview(ui, texts, snapshot),
                        Tab::Devices => devices(ui, texts, snapshot, stale),
                        Tab::Folders => folders(ui, texts, snapshot, details, stale),
                    },
                }
            });
    });
    refresh
}
