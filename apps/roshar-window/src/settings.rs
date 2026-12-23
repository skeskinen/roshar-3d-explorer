//! What the explorer remembers from one start to the next, in the user's folder for settings.

use std::{env, fs, path::PathBuf};

use roshar_pack::WorldPack;
use roshar_ui::Explorer;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The welcome was seen.
    pub welcomed: bool,
    /// Ids of the tags whose events are hidden.
    pub hidden: Vec<String>,
}

fn path() -> Option<PathBuf> {
    let var = |name| env::var_os(name).filter(|v| !v.is_empty());
    let dir = if cfg!(target_os = "windows") {
        PathBuf::from(var("APPDATA")?)
    } else if cfg!(target_os = "macos") {
        PathBuf::from(var("HOME")?).join("Library/Application Support")
    } else {
        (var("XDG_CONFIG_HOME").map(PathBuf::from))
            .or_else(|| Some(PathBuf::from(var("HOME")?).join(".config")))?
    };
    Some(dir.join("roshar-3d-explorer").join("settings.toml"))
}

impl Settings {
    /// Settings that can't be read are as good as none.
    pub fn load() -> Self {
        let text = path().and_then(|p| fs::read_to_string(p).ok());
        text.and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let Some(path) = path() else {
            return;
        };
        let text = toml::to_string(self).unwrap_or_default();
        let dir = path.parent().map_or(Ok(()), fs::create_dir_all);
        if let Err(err) = dir.and_then(|()| fs::write(&path, text)) {
            eprintln!("Could not save the settings to {}: {err}", path.display());
        }
    }

    /// The settings as they are now in the explorer.
    pub fn of(explorer: &Explorer) -> Self {
        let tags = &explorer.world.lore.tags;
        let hidden = explorer.hud.filter.hidden.iter();
        Self {
            welcomed: !explorer.hud.welcome_open(),
            hidden: hidden.map(|&t| tags[t as usize].id.clone()).collect(),
        }
    }

    /// Indices of the hidden tags, without those that no longer exist.
    pub fn hidden_tags(&self, world: &WorldPack) -> Vec<u16> {
        let find = |id: &String| world.lore.tags.iter().position(|t| t.id == *id);
        (self.hidden.iter().filter_map(find))
            .map(|i| i as u16)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_come_back_as_they_were_saved() {
        let settings = Settings {
            welcomed: true,
            hidden: vec!["row".into(), "history".into()],
        };
        let text = toml::to_string(&settings).unwrap();
        assert_eq!(toml::from_str::<Settings>(&text).unwrap(), settings);
        // Older and newer files are read as far as they are known.
        let old: Settings = toml::from_str("welcomed = true\nlanguage = \"fi\"").unwrap();
        assert!(old.welcomed && old.hidden.is_empty());
    }
}
