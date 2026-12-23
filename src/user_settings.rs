//! Settings the user changes in the editor, kept between sessions in a JSON
//! file beside the caches. The file belongs to one machine and is not checked
//! in.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::world::GridMark;

/// The settings kept between sessions. A setting missing from the file, as
/// one added since the file was written is, takes its default.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UserSettings {
    /// Gamma the blocks are drawn with; 1 leaves their colours as they are.
    pub gamma: f32,
    /// Whether the reference grid lines are drawn, as View > Show Grid
    /// toggles.
    pub show_grid: bool,
    /// Whether the world axes are drawn, as View > Show Axes toggles.
    pub show_axes: bool,
    /// Whether the marked ground is drawn, as View > Show Marked Ground
    /// toggles.
    pub show_marked_ground: bool,
    /// The marked ground, as View > Mark Ground sets it. Kept while it is
    /// not shown.
    pub grid_mark: GridMark,
    /// The Minecraft client jar File > Set Minecraft Jar last imported: the
    /// first jar of the load order. `None` until a jar is set.
    pub minecraft_jar: Option<PathBuf>,
    /// The mod jars File > Import Mod imported, in load order: each one's
    /// assets replace those of the same id in the jars before it.
    pub mods: Vec<PathBuf>,
}

impl Default for UserSettings {
    fn default() -> Self {
        Self {
            gamma: Config::DEFAULT_GAMMA,
            show_grid: true,
            show_axes: true,
            show_marked_ground: false,
            grid_mark: GridMark::default(),
            minecraft_jar: None,
            mods: Vec::new(),
        }
    }
}

impl UserSettings {
    /// Reads the settings file. The defaults stand in for a file that is
    /// missing, as on first run, or that cannot be read.
    pub fn load() -> Self {
        Self::load_from(&Config::user_settings_path())
    }

    /// Writes the settings file. A failure is logged and the settings stay
    /// in effect for this session.
    pub fn save(&self) {
        self.save_to(&Config::user_settings_path());
    }

    fn load_from(path: &Path) -> Self {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Self::default(),
            Err(err) => {
                log::error!(
                    "failed to read {}: {err}; using default settings",
                    path.display()
                );
                return Self::default();
            }
        };
        match serde_json::from_str::<Self>(&text) {
            Ok(settings) => settings.sanitized(),
            Err(err) => {
                log::error!(
                    "failed to parse {}: {err}; using default settings",
                    path.display()
                );
                Self::default()
            }
        }
    }

    fn save_to(&self, path: &Path) {
        let text = serde_json::to_string_pretty(self).expect("settings serialize to JSON");
        if let Err(err) = std::fs::write(path, text) {
            log::error!("failed to write {}: {err}", path.display());
        }
    }

    /// The settings with every value brought into the range the editor
    /// offers, for a file edited by hand.
    fn sanitized(mut self) -> Self {
        self.gamma = if self.gamma.is_finite() {
            self.gamma.clamp(Config::MIN_GAMMA, Config::MAX_GAMMA)
        } else {
            Config::DEFAULT_GAMMA
        };
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file path of this test's own in the system's temporary directory.
    fn temp_file(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("nbt_editor_{}_{name}.json", std::process::id()))
    }

    #[test]
    fn saved_settings_load_again() {
        let path = temp_file("round_trip");
        let settings = UserSettings {
            gamma: 1.75,
            show_grid: false,
            show_axes: true,
            show_marked_ground: true,
            grid_mark: GridMark {
                start: [-3, 4],
                end: [5, 12],
            },
            minecraft_jar: Some("client.jar".into()),
            mods: vec!["vinery.jar".into(), "create.jar".into()],
        };
        settings.save_to(&path);
        let loaded = UserSettings::load_from(&path);
        let _ = std::fs::remove_file(&path);
        assert_eq!(loaded, settings);
    }

    #[test]
    fn missing_file_gives_defaults() {
        let loaded = UserSettings::load_from(&temp_file("missing"));
        assert_eq!(loaded, UserSettings::default());
    }

    #[test]
    fn unreadable_or_partial_file_falls_back() {
        let path = temp_file("partial");
        std::fs::write(&path, "{}").unwrap();
        assert_eq!(UserSettings::load_from(&path), UserSettings::default());
        std::fs::write(&path, "not json").unwrap();
        assert_eq!(UserSettings::load_from(&path), UserSettings::default());
        std::fs::write(&path, r#"{"gamma": 50.0}"#).unwrap();
        assert_eq!(UserSettings::load_from(&path).gamma, Config::MAX_GAMMA);
        let _ = std::fs::remove_file(&path);
    }
}
