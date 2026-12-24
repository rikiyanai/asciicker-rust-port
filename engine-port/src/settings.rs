//! What the player has chosen and the game remembers: a readable file in the folder of
//! the user. The settings of the C++ game are taken over the first time.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::{fs, io};

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::audio::Mute;
use crate::input::{Gamepad, InputSettings};
use crate::render::camera::{GameCamera, camera_update_system};

pub const MAX_NAME: usize = 30;
const FILE: &str = "asciicker.json";
/// Of the C++ game: four phrases of 256 bytes and a length, then four switches.
const CPP_FILE: &str = "asciicker.cfg";
const CPP_PHRASE: usize = 256;

/// Change it, and it takes effect and is saved.
#[derive(Resource, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub name: String,
    /// What to ask the server for. Empty for the default.
    pub skin: String,
    pub perspective: bool,
    pub blood: bool,
    pub mute: bool,
    pub auto_attack: bool,
    pub auto_pickup: bool,
    /// Weapons break blocks in games of this computer.
    pub break_blocks: bool,
    /// Texts of F5 to F8.
    pub phrases: [String; 4],
    /// Address of the last server.
    pub server: String,
    /// For hosting a game.
    pub port: u16,
    pub max_players: u8,
    /// Mappings that differ from the default, by [`gamepad_key`].
    pub gamepads: BTreeMap<String, Vec<u8>>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            name: "player".into(),
            skin: String::new(),
            perspective: true,
            blood: true,
            mute: false,
            auto_attack: true,
            auto_pickup: true,
            break_blocks: false,
            phrases: Default::default(),
            server: String::new(),
            port: 8080,
            max_players: 5,
            gamepads: BTreeMap::new(),
        }
    }
}

impl Settings {
    /// Remember the mapping of a gamepad if it is not the default.
    pub fn keep_gamepad(&mut self, pad: &Gamepad) {
        let key = gamepad_key(pad);
        if pad.mapping() == pad.default_mapping() {
            self.gamepads.remove(&key);
        } else {
            self.gamepads.insert(key, pad.mapping().to_vec());
        }
    }

    fn load(dir: &Path) -> Self {
        let path = dir.join(FILE);
        match fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_else(|error| {
                warn!(
                    "{} cannot be read, it is kept as .old: {error}",
                    path.display()
                );
                if let Err(error) = fs::rename(&path, path.with_extension("old")) {
                    warn!("{}: {error}", path.display());
                }
                Self::default()
            }),
            Err(_) => fs::read(dir.join(CPP_FILE))
                .ok()
                .and_then(|bytes| Self::from_cpp(&bytes))
                .unwrap_or_default(),
        }
    }

    fn from_cpp(bytes: &[u8]) -> Option<Self> {
        let (phrases, switches) = bytes.split_at_checked(4 * (CPP_PHRASE + 4))?;
        let phrase = |i: usize| {
            let (text, length) = phrases[i * (CPP_PHRASE + 4)..].split_at(CPP_PHRASE);
            let length = u32::from_le_bytes(*length.first_chunk().unwrap()) as usize;
            let text = &text[..length.min(CPP_PHRASE)];
            text.iter()
                .filter(|c| c.is_ascii())
                .map(|&c| c as char)
                .collect()
        };
        let &[perspective, blood, mute, _mobile_controls] = switches else {
            return None;
        };
        Some(Self {
            phrases: std::array::from_fn(phrase),
            perspective: perspective != 0,
            blood: blood != 0,
            mute: mute != 0,
            ..default()
        })
    }

    fn save(&self, dir: &Path) -> io::Result<()> {
        // A crash must not leave half a file.
        let new = dir.join(FILE).with_extension("new");
        fs::write(&new, serde_json::to_string_pretty(self)?)?;
        fs::rename(new, dir.join(FILE))
    }
}

/// The same kind of gamepad gets the same mapping.
pub fn gamepad_key(pad: &Gamepad) -> String {
    format!("{} A{} B{}", pad.name(), pad.axes(), pad.buttons())
}

/// File in which the C++ game has the mapping of a gamepad.
fn cpp_gamepad_file(pad: &Gamepad) -> String {
    let (axes, buttons) = (pad.axes(), pad.buttons());
    let name = format!("asciicker_({})_A{axes}_B{buttons}.cfg", pad.name());
    let allowed = name.bytes().map(|c| match c {
        0..=32 | 127.. => '_',
        b'<' => '[',
        b'>' => ']',
        b'/' | b'\\' | b'|' | b'?' | b'*' => '.',
        b'"' => '\'',
        b':' => ';',
        _ => c as char,
    });
    allowed.collect()
}

/// Where the files of the user are: as in C++, beside the program if there is no other
/// place.
fn user_dir() -> PathBuf {
    let variables: &[&str] = match cfg!(windows) {
        true => &["APPDATA"],
        false => &["SNAP_USER_DATA", "HOME"],
    };
    let mut dirs = variables.iter().filter_map(std::env::var_os);
    if let Some(dir) = dirs.find(|dir| !dir.is_empty()) {
        return dir.into();
    }
    let program = std::env::current_exe().ok();
    let beside = program.and_then(|path| Some(path.parent()?.to_path_buf()));
    beside.unwrap_or_default()
}

#[derive(Resource)]
struct SettingsDir(PathBuf);

/// Makes the settings work.
pub struct SettingsPlugin {
    /// Whether to read and write the file of the user. Otherwise all is as in the
    /// beginning.
    pub is_saved: bool,
}

impl Plugin for SettingsPlugin {
    fn build(&self, app: &mut App) {
        let is_new = resource_added::<Settings>;
        if self.is_saved {
            let dir = user_dir();
            app.insert_resource(Settings::load(&dir))
                .insert_resource(SettingsDir(dir))
                .add_systems(
                    Last,
                    save.run_if(resource_changed::<Settings>.and(not(is_new))),
                )
                .add_systems(
                    PreUpdate,
                    load_gamepad.run_if(resource_exists_and_changed::<Gamepad>),
                );
        }
        app.init_resource::<Settings>().add_systems(
            Update,
            apply
                .run_if(resource_changed::<Settings>)
                .before(camera_update_system),
        );
    }
}

fn save(settings: Res<Settings>, dir: Res<SettingsDir>) {
    if let Err(error) = settings.save(&dir.0) {
        warn!("the settings are not saved: {error}");
    }
}

fn apply(
    settings: Res<Settings>,
    camera: Option<ResMut<GameCamera>>,
    mute: Option<ResMut<Mute>>,
    input: Option<ResMut<InputSettings>>,
) {
    if let Some(mut camera) = camera {
        camera.perspective = settings.perspective;
    }
    if let Some(mut mute) = mute {
        mute.0 = settings.mute;
    }
    if let Some(mut input) = input {
        input.auto_attack = settings.auto_attack;
        input.auto_pickup = settings.auto_pickup;
    }
}

/// Give a gamepad its mapping when it is connected.
fn load_gamepad(
    mut pad: ResMut<Gamepad>,
    settings: Res<Settings>,
    dir: Res<SettingsDir>,
    mut known: Local<Option<String>>,
) {
    let key = pad.connected().then(|| gamepad_key(&pad));
    if *known == key {
        return;
    }
    if let Some(key) = &key {
        let saved = settings.gamepads.get(key).cloned();
        let mapping = saved.or_else(|| fs::read(dir.0.join(cpp_gamepad_file(&pad))).ok());
        if let Some(mapping) = mapping {
            pad.set_mapping(&mapping);
        }
    }
    *known = key;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("asciicker-{name}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn cpp_file() -> Vec<u8> {
        let mut bytes = Vec::new();
        for text in ["hello", "", "two\nlines", "x"] {
            let mut phrase = [0; CPP_PHRASE];
            phrase[..text.len()].copy_from_slice(text.as_bytes());
            bytes.extend(phrase);
            bytes.extend((text.len() as u32).to_le_bytes());
        }
        bytes.extend([1, 0, 1, 1]);
        bytes
    }

    #[test]
    fn the_file_of_the_cpp_game_is_taken_over_once() {
        let dir = temp_dir("cpp-settings");
        assert_eq!(cpp_file().len(), 1044);
        fs::write(dir.join(CPP_FILE), cpp_file()).unwrap();
        let mut settings = Settings::load(&dir);
        let phrases = ["hello", "", "two\nlines", "x"].map(String::from);
        let expected = Settings {
            phrases,
            perspective: true,
            blood: false,
            mute: true,
            ..default()
        };
        assert_eq!(settings, expected);

        settings.blood = true;
        settings.gamepads.insert("pad A6 B21".into(), vec![1, 2]);
        settings.save(&dir).unwrap();
        assert_eq!(Settings::load(&dir), settings);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_broken_file_is_kept_aside() {
        let dir = temp_dir("broken-settings");
        fs::write(dir.join(FILE), "{ \"name\": ").unwrap();
        assert_eq!(Settings::load(&dir), Settings::default());
        assert!(dir.join("asciicker.old").exists());
        // What a file does not mention keeps its default.
        fs::write(dir.join(FILE), "{ \"port\": 9000 }").unwrap();
        let settings = Settings::load(&dir);
        assert_eq!((settings.port, settings.blood), (9000, true));
        fs::remove_dir_all(dir).unwrap();
    }
}
