//! Edits a copy of the Numabe town with command line tools of the map editor and reads
//! the result. `scripts/fetch_numabe.sh --editor` gets both.

use std::collections::HashMap;
use std::path::Path;
use std::process::Command;

use asciicker_sim::a3d::{Instance, Map};

const TOOLS: &str = "artifacts/experiments/fl4876_manual_world";

fn name(instance: &Instance) -> &str {
    match instance {
        Instance::Mesh { inst_name, .. } => inst_name,
        _ => "",
    }
}

fn mesh(instance: &Instance) -> (&str, &[f64; 16]) {
    match instance {
        Instance::Mesh { mesh_id, tm, .. } => (mesh_id, tm),
        _ => panic!("{instance:?} is no mesh"),
    }
}

#[test]
fn edits_of_the_command_line_tools_can_be_read() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let town = root.join("assets/a3d/numabe_town");
    let tools = town.join(TOOLS);
    if !tools.is_dir() {
        eprintln!("NOT RUN: no {TOOLS}, see scripts/fetch_numabe.sh --editor");
        return;
    }
    // The tools keep a journal beside them and a copy of the map beside the map.
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("map_editor");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("folder");
    let at = |name: &str| folder.join(name);
    for tool in [
        "a3d_edit.py",
        "a3d_terrain_extend.py",
        "a3d_terrain_paint.py",
    ] {
        std::fs::copy(tools.join(tool), at(tool)).expect(tool);
    }
    for file in ["output.a3d", "terrain_metadata.json"] {
        std::fs::copy(town.join(file), at(file)).expect(file);
    }

    let before = Map::read(&std::fs::read(at("output.a3d")).expect("file")).expect("map");
    let mut uses = HashMap::new();
    for instance in &before.instances {
        *uses.entry(name(instance)).or_insert(0) += 1;
    }
    let mut alone = before.instances.iter().filter(|i| uses[name(i)] == 1);
    let [deleted, moved] = [(); 2].map(|()| alone.next().expect("mesh"));
    let added = mesh(moved).0;
    std::fs::create_dir(at("meshes")).expect("folder");
    std::fs::write(at("meshes").join(added), "").expect("mesh");
    let common = r#""by": "test", "basis": "test""#;
    let edits = format!(
        r#"[{{"inst": "{}", "op": "delete", {common}}},
            {{"inst": "{}", "op": "move", "dE_m": 2, {common}}},
            {{"inst": "new", "op": "add", "mesh": "{added}", "E": 380000, "N": 3938700,
              "z_world": 1500, {common}}}]"#,
        name(deleted),
        name(moved),
    );
    std::fs::write(at("edits.json"), edits).expect("edits");

    let run = |tool: &str, arguments: &[&str]| {
        Command::new("python")
            .args(["-X", "utf8", tool])
            .args(arguments)
            .current_dir(&folder)
            .env("PYTHONPATH", root.join("scripts/windows"))
            .output()
            .expect("python")
    };
    let output = run("a3d_edit.py", &["apply", "output.a3d", "edits.json"]);
    assert!(output.status.success(), "{output:?}");

    let after = Map::read(&std::fs::read(at("output.a3d")).expect("file")).expect("map");
    assert_eq!(after.instances.len(), before.instances.len());
    let find = |name_: &str| after.instances.iter().find(|i| name(i) == name_);
    assert!(find(name(deleted)).is_none());
    let (_, tm) = mesh(find(name(moved)).expect("moved"));
    assert!((tm[12] - mesh(moved).1[12] - 2.0 * 5.132_002_392_796_672_5).abs() < 1e-9);
    let (mesh_id, tm) = mesh(find("new").expect("added"));
    assert_eq!((mesh_id, tm[14]), (added, 1500.0));

    let is_edited = |i: &&Instance| [name(deleted), name(moved), "new"].contains(&name(i));
    let rest = |map: &'_ Map| -> Vec<Instance> {
        let rest = map.instances.iter().filter(|i| !is_edited(i));
        rest.cloned().collect()
    };
    assert!(rest(&before) == rest(&after), "other instances changed");
    assert!(before.patches == after.patches && before.markers == after.markers);
    assert_eq!(before.start, after.start);

    let numbers: Vec<_> = (0..256).map(|material| material.to_string()).collect();
    let square = "380030,3938700;380050,3938700;380050,3938720;380030,3938720";
    let mut arguments = vec!["paint", "output.a3d", "--polygon", square, "--from"];
    arguments.extend(numbers.iter().map(String::as_str));
    arguments.extend(["--material", "5", "--by", "test", "--basis", "test"]);
    let output = run("a3d_terrain_paint.py", &arguments);
    if String::from_utf8_lossy(&output.stderr).contains("No module named 'numpy'") {
        eprintln!("NOT RUN: a3d_terrain_paint.py, python has no numpy");
    } else {
        assert!(output.status.success(), "{output:?}");
        let painted = Map::read(&std::fs::read(at("output.a3d")).expect("file")).expect("map");
        let cells = |map: &Map| -> Vec<u16> {
            let patches = map.patches.iter();
            patches.flat_map(|p| p.visual).flatten().collect()
        };
        let (old, new) = (cells(&after), cells(&painted));
        let changed: Vec<_> = old.iter().zip(&new).filter(|(a, b)| a != b).collect();
        assert!(changed.iter().all(|(_, new)| *new & 0xFF == 5));
        // 20 m by 20 m, and 5.132 cells to a metre.
        assert!(
            (10_000..11_000).contains(&changed.len()),
            "{}",
            changed.len()
        );
        assert!(painted.instances == after.instances);
    }
    let _ = std::fs::remove_dir_all(&folder);
}
