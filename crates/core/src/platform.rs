//! Platform specific knowledge (paths today; package management and autostart
//! later) lives behind this interface so other platforms can bring their own.

use std::path::{Path, PathBuf};

pub trait Platform: Send + Sync {
    /// Stable lowercase name such as `linux` or `macos`.
    fn name(&self) -> &'static str;
    fn home_dir(&self) -> Option<PathBuf>;
    /// Places where Syncthing may keep its `config.xml`, best match first.
    fn syncthing_config_candidates(&self) -> Vec<PathBuf>;

    /// Expands the leading `~` Syncthing allows in folder paths.
    fn expand_home(&self, path: &str) -> PathBuf {
        match (path.strip_prefix('~'), self.home_dir()) {
            (Some(rest), Some(home)) if rest.is_empty() || rest.starts_with('/') => {
                home.join(rest.trim_start_matches('/'))
            }
            _ => PathBuf::from(path),
        }
    }
}

/// The platform this binary runs on. Linux is the target; macOS paths are
/// included for development.
pub struct HostPlatform;

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

impl Platform for HostPlatform {
    fn name(&self) -> &'static str {
        std::env::consts::OS
    }

    fn home_dir(&self) -> Option<PathBuf> {
        env_path("HOME")
    }

    fn syncthing_config_candidates(&self) -> Vec<PathBuf> {
        let mut dirs: Vec<PathBuf> = ["STCONFDIR", "STHOMEDIR"]
            .iter()
            .filter_map(|n| env_path(n))
            .collect();
        if let Some(home) = self.home_dir() {
            if cfg!(target_os = "macos") {
                dirs.push(home.join("Library/Application Support/Syncthing"));
            } else {
                let under = |var: &str, fallback: &str| {
                    env_path(var).unwrap_or_else(|| home.join(Path::new(fallback)))
                };
                dirs.push(under("XDG_STATE_HOME", ".local/state").join("syncthing"));
                dirs.push(under("XDG_CONFIG_HOME", ".config").join("syncthing"));
                // Syncthing bundled inside common Flatpak wrappers.
                for app in ["me.kozec.syncthingtk", "com.github.zocker_160.SyncThingy"] {
                    let base = home.join(".var/app").join(app);
                    dirs.push(base.join(".local/state/syncthing"));
                    dirs.push(base.join("config/syncthing"));
                }
            }
        }
        dirs.into_iter().map(|d| d.join("config.xml")).collect()
    }
}
