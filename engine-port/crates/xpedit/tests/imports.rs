//! What the PNG import of the original made of generated images, see
//! `scripts/record_imports.py`, compared with the import of this one.

use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

use asciicker_viewer::sheet::{Layer, Sheet};
use asciicker_xpedit::frames::Metadata;
use asciicker_xpedit::import::{Method, doubt, import};
use base64::prelude::{BASE64_STANDARD, Engine as _};
use flate2::read::GzDecoder;
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

#[derive(Deserialize)]
struct Run {
    png: String,
    #[serde(default)]
    layers: Vec<LayerDigest>,
    metadata: Option<Value>,
    error: Option<String>,
    doubt: Option<String>,
    half_blocks: (usize, LayerDigest),
}

type LayerDigest = (usize, usize, String);

fn digest(layer: &Layer) -> LayerDigest {
    let mut hash = Sha256::new();
    for y in 0..layer.height {
        for x in 0..layer.width {
            let cell = layer.cell(x, y);
            hash.update([cell.glyph.try_into().expect("a glyph of the font")]);
            hash.update(cell.fg);
            hash.update(cell.bg);
        }
    }
    let hash = format!("{:x}", hash.finalize())[..12].into();
    (layer.width, layer.height, hash)
}

fn metadata(sheet: &Sheet) -> Value {
    serde_json::to_value(sheet.atlas().map(Metadata::from)).expect("JSON")
}

#[test]
fn makes_the_same_sheets_as_the_original() {
    let golden = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/imports.jsonl.gz");
    let lines = BufReader::new(GzDecoder::new(File::open(golden).expect("the reference"))).lines();
    let mut same = 0;
    for (i, line) in lines.enumerate() {
        let run: Run = serde_json::from_str(&line.expect("a line")).expect("a run");
        let png = BASE64_STANDARD.decode(&run.png).expect("base64");
        let image = image::load_from_memory(&png).expect("a picture");

        if !image.color().has_alpha() {
            let sheet = import(&image, Method::HalfBlocks(run.half_blocks.0)).expect("a sheet");
            assert_eq!(digest(&sheet.layers[2]), run.half_blocks.1, "image {i}");
        }

        let result = import(&image, Method::Sprite);
        match &run.error {
            Some(error) if error.starts_with("All pixels are transparent") => {
                assert!(result.is_err(), "image {i}");
            }
            // The original gives up when the sprites are in irregular rows. The port makes one
            // frame of the image then, as the original does when it finds nothing.
            Some(_) => {
                let sheet = result.expect("a sheet");
                assert_eq!(
                    metadata(&sheet)["anims"],
                    serde_json::json!([1]),
                    "image {i}"
                );
            }
            None => {
                let sheet = result.expect("a sheet");
                assert_eq!(Some(metadata(&sheet)), run.metadata, "image {i}");
                let layers: Vec<LayerDigest> = sheet.layers.iter().map(digest).collect();
                assert_eq!(layers, run.layers, "image {i}");
                assert_eq!(doubt(&sheet).is_some(), run.doubt.is_some(), "image {i}");
                same += 1;
            }
        }
    }
    assert!(
        same > 30,
        "only {same} images were imported by the original"
    );
}
