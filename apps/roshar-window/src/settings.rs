//! What the explorer remembers from one start to the next.

use roshar_pack::WorldPack;
use roshar_ui::{Explorer, Volume};
use serde::{Deserialize, Serialize};

use crate::platform;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The welcome was seen.
    pub welcomed: bool,
    /// Ids of the tags whose events are hidden.
    pub hidden: Vec<String>,
    /// The sound: `low` or `off`, or on.
    pub sound: String,
}

impl Settings {
    /// Settings that can't be read are as good as none.
    pub fn load() -> Self {
        let text = platform::load_settings();
        text.and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        platform::save_settings(&toml::to_string(self).unwrap_or_default());
    }

    /// The settings as they are now in the explorer.
    pub fn of(explorer: &Explorer) -> Self {
        let tags = &explorer.world.lore.tags;
        let hidden = explorer.hud.filter.hidden.iter();
        Self {
            welcomed: !explorer.hud.welcome_open(),
            hidden: hidden.map(|&t| tags[t as usize].id.clone()).collect(),
            sound: match explorer.volume {
                Volume::Full => "",
                Volume::Low => "low",
                Volume::Off => "off",
            }
            .into(),
        }
    }

    pub fn volume(&self) -> Volume {
        match self.sound.as_str() {
            "low" => Volume::Low,
            "off" => Volume::Off,
            _ => Volume::Full,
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
            sound: "low".into(),
        };
        let text = toml::to_string(&settings).unwrap();
        assert_eq!(toml::from_str::<Settings>(&text).unwrap(), settings);
        // Older and newer files are read as far as they are known.
        let old: Settings = toml::from_str("welcomed = true\nlanguage = \"fi\"").unwrap();
        assert!(old.welcomed && old.hidden.is_empty() && old.volume() == Volume::Full);
    }
}
