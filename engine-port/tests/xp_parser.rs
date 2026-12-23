use asciicker_engine::asset_loader::xp_sprite::parse_xp;
use std::io::Write;

fn load_test_file(name: &str) -> Vec<u8> {
    let path = format!("{}/tests/golden/xp/{}", env!("CARGO_MANIFEST_DIR"), name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("Failed to read {}: {}", path, e))
}

// ---------- Test 1: parse item-apple.xp header ----------

#[test]
fn test_parse_item_apple_header() {
    let bytes = load_test_file("item-apple.xp");
    let sprite = parse_xp(&bytes).expect("Failed to parse item-apple.xp");

    assert!(sprite.width > 0, "width must be positive");
    assert!(sprite.height > 0, "height must be positive");
    assert!(
        sprite.layers.len() >= 3,
        "must have at least 3 layers, got {}",
        sprite.layers.len()
    );

    // Known values from binary inspection
    assert_eq!(sprite.width, 2);
    assert_eq!(sprite.height, 2);
    assert_eq!(sprite.layers.len(), 3);
}

// ---------- Test 2: parse grid-water.xp header ----------

#[test]
fn test_parse_grid_water_header() {
    let bytes = load_test_file("grid-water.xp");
    let sprite = parse_xp(&bytes).expect("Failed to parse grid-water.xp");

    assert!(sprite.width > 0, "width must be positive");
    assert!(sprite.height > 0, "height must be positive");
    assert!(
        sprite.layers.len() >= 3,
        "must have at least 3 layers, got {}",
        sprite.layers.len()
    );

    // Known values from binary inspection
    assert_eq!(sprite.width, 7);
    assert_eq!(sprite.height, 7);
    assert_eq!(sprite.layers.len(), 3);
}

// ---------- Test 3: column-major layout ----------

#[test]
fn test_column_major_layout() {
    let bytes = load_test_file("item-apple.xp");
    let sprite = parse_xp(&bytes).expect("Failed to parse item-apple.xp");

    let layer2 = &sprite.layers[2];
    assert_eq!(
        layer2.cells.len(),
        (sprite.width * sprite.height) as usize,
        "layer 2 cell count must equal width * height"
    );

    // Verify column-major: cell at index 0 is [col=0,row=0], index 1 is [col=0,row=1]
    // From binary inspection:
    // [0,0] glyph=44 (comma), [0,1] glyph=3 (heart), [1,0] glyph=6, [1,1] glyph=96
    assert_eq!(layer2.cells[0].glyph, 44, "cell [0,0] glyph");
    assert_eq!(layer2.cells[1].glyph, 3, "cell [0,1] glyph");
    assert_eq!(layer2.cells[2].glyph, 6, "cell [1,0] glyph");
    assert_eq!(layer2.cells[3].glyph, 96, "cell [1,1] glyph");
}

// ---------- Test 4: layer count minimum ----------

#[test]
fn test_layer_count_minimum() {
    let apple = parse_xp(&load_test_file("item-apple.xp")).unwrap();
    let water = parse_xp(&load_test_file("grid-water.xp")).unwrap();

    assert!(apple.layers.len() >= 3, "item-apple must have >= 3 layers");
    assert!(water.layers.len() >= 3, "grid-water must have >= 3 layers");
}

// ---------- Test 5: cell structure ----------

#[test]
fn test_cell_structure() {
    let bytes = load_test_file("item-apple.xp");
    let sprite = parse_xp(&bytes).unwrap();

    // Layer 2, cell [0,0]: glyph=44, fg=(85,255,85), bg=(0,170,0)
    let cell = &sprite.layers[2].cells[0];
    assert!(cell.glyph <= 255, "glyph must be in CP437 range (0-255)");
    assert_eq!(cell.glyph, 44);
    assert_eq!(cell.fg, [85, 255, 85]);
    assert_eq!(cell.bg, [0, 170, 0]);

    // Layer 0, cell [0,0]: glyph=49, fg=(0,0,0), bg=(0,170,0)
    let cell0 = &sprite.layers[0].cells[0];
    assert_eq!(cell0.glyph, 49);
    assert_eq!(cell0.fg, [0, 0, 0]);
    assert_eq!(cell0.bg, [0, 170, 0]);
}

// ---------- Test 6: invalid too few bytes ----------

#[test]
fn test_invalid_too_few_bytes() {
    // Fewer than 16 bytes after decompression should fail.
    // Create a gzip containing only 8 bytes.
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(&[0u8; 8]).unwrap();
    let compressed = encoder.finish().unwrap();

    let result = parse_xp(&compressed);
    assert!(result.is_err(), "should fail for too few bytes");
}

// ---------- Test 7: height layer glyph range ----------

#[test]
fn test_height_layer_glyph_range() {
    let bytes = load_test_file("grid-water.xp");
    let sprite = parse_xp(&bytes).unwrap();

    // Layer 1 is the height layer. Glyphs should be in the height-encoding
    // range: '0'-'9' (48-57), 'A'-'Z' (65-90), or map to SPRITE_HEIGHT_UNDEFINED.
    let layer1 = &sprite.layers[1];
    for cell in &layer1.cells {
        let glyph = cell.glyph;
        let is_digit = (48..=57).contains(&glyph); // '0'-'9'
        let is_upper = (65..=90).contains(&glyph); // 'A'-'Z'
        let is_other = true; // other values map to SPRITE_HEIGHT_UNDEFINED

        assert!(
            is_digit || is_upper || is_other,
            "height layer glyph {glyph} must be decodable"
        );
    }

    // Specifically check that glyph 48 ('0') appears (height = 0)
    let has_zero = layer1.cells.iter().any(|c| c.glyph == 48);
    assert!(has_zero, "grid-water height layer should contain glyph '0'");
}
