//! Puts the profiles of the skins into the program, with the names of all sheets there are, so
//! that adding a skin is adding files.

use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::{env, fs};

fn main() {
    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("set by Cargo"));
    let sprites = manifest.join("../../assets/sprites");
    let mut files = Vec::new();
    find(&sprites, "", &mut files);
    files.sort();

    let text = |file: &str| format!("include_str!({:?})", sprites.join(file));
    let mut code = format!(
        "static GEAR: &str = {};\nstatic PROFILES: &[(&str, &str)] = &[\n",
        text("gear/gear.json")
    );
    for file in &files {
        let name = file.strip_prefix("skins/");
        if let Some(name) = name.and_then(|name| name.strip_suffix("/profile.json")) {
            _ = writeln!(code, "    ({name:?}, {}),", text(file));
            println!("cargo:rerun-if-changed={}", sprites.join(file).display());
        }
    }
    code += "];\nstatic SHEETS: &[&str] = &[\n";
    for sheet in files.iter().filter_map(|file| file.strip_suffix(".xp")) {
        _ = writeln!(code, "    {sheet:?},");
    }
    code += "];\n";
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("set by Cargo"));
    fs::write(out.join("skins.rs"), code).expect("the output folder can be written");
    println!("cargo:rerun-if-changed=build.rs");
    let gear = sprites.join("gear/gear.json");
    println!("cargo:rerun-if-changed={}", gear.display());
}

/// The files in `folder` and the folders in it, with `/` between the parts of their names.
fn find(folder: &Path, prefix: &str, files: &mut Vec<String>) {
    println!("cargo:rerun-if-changed={}", folder.display());
    let entries = fs::read_dir(folder);
    let entries = entries.unwrap_or_else(|error| panic!("{}: {error}", folder.display()));
    for entry in entries {
        let entry = entry.expect("the folder can be read");
        let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
        if entry.path().is_dir() {
            find(&entry.path(), &format!("{name}/"), files);
        } else {
            files.push(name);
        }
    }
}
