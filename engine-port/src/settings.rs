//! What the player has chosen and the game remembers: a readable file in the folder of
//! the user. The settings of the C++ game are taken over the first time.

use std::collections::BTreeMap;
use std::io;
#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::audio::Mute;
use crate::input::{Gamepad, InputSettings};
use crate::render::camera::{GameCamera, camera_update_system};
#[cfg(target_arch = "wasm32")]
use crate::web::Storage;

pub const MAX_NAME: usize = 30;
const FILE: &str = "asciicker.json";
/// What was in it when it could not be read.
const OLD_FILE: &str = "asciicker.old";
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
    /// Weapons break blocks in games of this computer. (It had another name when it was off at
    /// first, so that files from then do not switch it off.)
    pub breakable_blocks: bool,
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
            breakable_blocks: true,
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

    fn load(storage: &Storage) -> Self {
        match storage.read(FILE) {
            Some(text) => serde_json::from_slice(&text).unwrap_or_else(|error| {
                warn!("{FILE} cannot be read, it is kept as .old: {error}");
                if let Err(error) = storage.write(OLD_FILE, &text) {
                    warn!("{OLD_FILE}: {error}");
                }
                Self::default()
            }),
            None => storage
                .read(CPP_FILE)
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

    fn save(&self, storage: &Storage) -> io::Result<()> {
        storage.write(FILE, &serde_json::to_vec_pretty(self)?)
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

/// The folder with the files of the user.
#[cfg(not(target_arch = "wasm32"))]
struct Storage(PathBuf);

#[cfg(not(target_arch = "wasm32"))]
impl Storage {
    fn of_user() -> Self {
        Self(user_dir())
    }

    fn read(&self, name: &str) -> Option<Vec<u8>> {
        std::fs::read(self.0.join(name)).ok()
    }

    fn write(&self, name: &str, content: &[u8]) -> io::Result<()> {
        // A crash must not leave half a file.
        let new = self.0.join(name).with_extension("new");
        std::fs::write(&new, content)?;
        std::fs::rename(new, self.0.join(name))
    }
}

/// As in C++, beside the program if there is no other place.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn user_dir() -> PathBuf {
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
struct SettingsStorage(Storage);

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
            let storage = Storage::of_user();
            app.insert_resource(Settings::load(&storage))
                .insert_resource(SettingsStorage(storage))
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

fn save(settings: Res<Settings>, storage: Res<SettingsStorage>) {
    if let Err(error) = settings.save(&storage.0) {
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
    storage: Res<SettingsStorage>,
    mut known: Local<Option<String>>,
) {
    let key = pad.connected().then(|| gamepad_key(&pad));
    if *known == key {
        return;
    }
    if let Some(key) = &key {
        let saved = settings.gamepads.get(key).cloned();
        let mapping = saved.or_else(|| storage.0.read(&cpp_gamepad_file(&pad)));
        if let Some(mapping) = mapping {
            pad.set_mapping(&mapping);
        }
    }
    *known = key;
}

#[cfg(test)]
mod tests {
    use std::fs;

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
        let mut settings = Settings::load(&Storage(dir.clone()));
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
        settings.save(&Storage(dir.clone())).unwrap();
        assert_eq!(Settings::load(&Storage(dir.clone())), settings);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_broken_file_is_kept_aside() {
        let dir = temp_dir("broken-settings");
        fs::write(dir.join(FILE), "{ \"name\": ").unwrap();
        assert_eq!(Settings::load(&Storage(dir.clone())), Settings::default());
        assert!(dir.join("asciicker.old").exists());
        // What a file does not mention keeps its default.
        fs::write(dir.join(FILE), "{ \"port\": 9000 }").unwrap();
        let settings = Settings::load(&Storage(dir.clone()));
        assert_eq!((settings.port, settings.blood), (9000, true));
        fs::remove_dir_all(dir).unwrap();
    }
}
