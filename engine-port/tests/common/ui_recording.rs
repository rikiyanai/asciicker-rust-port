//! Reads what `scripts/cp437_reference/record_ui.cpp` recorded and compares with it.

use std::io::Read;
use std::path::Path;

use asciicker_engine::render::types::AnsiCell;
use asciicker_engine::ui::UiCells;
use flate2::read::GzDecoder;

/// The cells below everything that is recorded.
fn pattern(x: usize, y: usize) -> AnsiCell {
    AnsiCell {
        fg: (16 + (x * 7 + y * 13) % 216) as u8,
        bk: (16 + (x * 5 + y * 11 + 100) % 216) as u8,
        gl: (x * 3 + y * 17) as u8,
        spare: 0,
    }
}

pub fn pattern_cells(width: usize, height: usize) -> UiCells {
    let cells = (0..width * height).map(|i| pattern(i % width, i / width));
    UiCells::from_cells(width as u32, cells.collect())
}

/// Draw every case of a recording with `draw`, which gets the name of the case and the
/// pattern, and compare the cells.
pub fn compare(recording: &str, mut draw: impl FnMut(&str, &mut UiCells)) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden/cp437_ui")
        .join(format!("{recording}.cells.gz"));
    let mut bytes = Vec::new();
    GzDecoder::new(std::fs::File::open(path).unwrap())
        .read_to_end(&mut bytes)
        .unwrap();
    let mut rest = &bytes[..];
    let mut count = 0;
    while !rest.is_empty() {
        let end = rest.iter().position(|&b| b == b'\n').unwrap();
        let header = std::str::from_utf8(&rest[..end]).unwrap();
        let mut fields = header.rsplitn(4, ' ');
        let mut number = || fields.next().unwrap().parse::<usize>().unwrap();
        let [changes, height, width] = [number(), number(), number()];
        let name = fields.next().unwrap();
        let (changed, after) = rest[end + 1..].split_at(changes * 8);
        rest = after;

        let mut expected = pattern_cells(width, height).cells().to_vec();
        for change in changed.as_chunks::<8>().0 {
            let at = |i: usize| u16::from_le_bytes([change[i], change[i + 1]]) as usize;
            expected[at(2) * width + at(0)] = AnsiCell {
                fg: change[4],
                bk: change[5],
                gl: change[6],
                spare: change[7],
            };
        }
        let mut drawn = pattern_cells(width, height);
        draw(name, &mut drawn);
        let wrong: Vec<_> = (0..expected.len())
            .filter(|&i| drawn.cells()[i] != expected[i])
            .collect();
        if let Some(&i) = wrong.first() {
            panic!(
                "{recording} {name} {width}x{height}: {} cells differ, the first at {}, {}: \
                 {:?} instead of {:?}",
                wrong.len(),
                i % width,
                i / width,
                drawn.cells()[i],
                expected[i],
            );
        }
        count += 1;
    }
    assert!(count > 0, "{recording} is empty");
}
