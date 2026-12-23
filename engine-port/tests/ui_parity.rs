//! Compares the interface, cell by cell, with the C++ "Classic CP437" runtime.

#[path = "common/ui_recording.rs"]
mod ui_recording;

use asciicker_engine::render::types::AnsiCell;
use asciicker_engine::ui::{Blit, Clip, Font1, FontSkin, FontStyle, Rect, UiSprites, color};
use ui_recording::compare;

#[test]
fn sprites_are_clipped_and_dithered_like_in_cpp() {
    let UiSprites { inventory, buttons } = UiSprites::default();
    let rect = |[x0, y0, x1, y1]: [i32; 4]| Rect { x0, y0, x1, y1 };
    let source = |edges| Clip::Source(rect(edges));
    let target = Clip::Target(rect([10, 8, 30, 20]));
    let brown = Some(AnsiCell {
        fg: color::BLACK,
        bk: color::BROWN,
        gl: 249,
        spare: 0,
    });
    compare("blit", |name, cells| {
        let (sprite, frame, x, y, clip, background, dither) = match name {
            "plain" => (&inventory, 0, 3, 1, Clip::None, None, 0),
            "lower_left" => (&inventory, 0, -7, -5, Clip::None, None, 0),
            "upper_right" => (&inventory, 0, 30, 20, Clip::None, None, 0),
            "outside" => (&inventory, 0, 45, 36, Clip::None, None, 0),
            "source" => (&inventory, 0, 11, 9, source([5, 3, 20, 12]), None, 0),
            "source_beyond" => (&inventory, 0, 4, 2, source([-3, -2, 60, 50]), None, 0),
            "source_empty" => (&inventory, 0, 4, 2, source([9, 9, 9, 12]), None, 0),
            "target" => (&inventory, 0, 3, 1, target, None, 0),
            "target_edge" => (&inventory, 0, 15, 12, target, brown, 0),
            "button_0" => (&buttons, 0, 2, 3, Clip::None, None, 0),
            "button_1" => (&buttons, 1, 2, 3, Clip::None, brown, 0),
            _ => {
                let level = name.strip_prefix("dither_").expect(name);
                let level = level.parse().unwrap();
                (&inventory, 0, 3, 1, Clip::None, brown, level)
            }
        };
        let how = Blit {
            clip,
            background,
            dither,
        };
        cells.blit(sprite, frame, x, y, how);
    });
}

#[test]
fn the_menu_font_is_that_of_cpp() {
    let font = Font1::default();
    let mut all = Vec::new();
    for c in 1..128 {
        all.push(c);
        if c % 32 == 31 {
            all.push(b'\n');
        }
    }
    let texts: [&[u8]; 3] = [
        b"ABCDEFGHIJKLM\nNOPQRSTUVWXYZ\n0123456789 .?\n\x01\x02\x03\x04\x05",
        &all,
        b"NEW GAME",
    ];
    compare("font", |name, cells| {
        let case: Vec<i32> = name.split('_').map(|v| v.parse().unwrap()).collect();
        let [skin, text, width, height] = case[..] else {
            panic!("{name}")
        };
        assert_eq!(Font1::size(texts[text as usize]), [width, height], "{name}");
        let mut style = FontStyle {
            skin: [FontSkin::Grey, FontSkin::Gold, FontSkin::Pink][skin as usize],
            underline: text == 2,
            dither: if text == 1 { 4 } else { 0 },
        };
        let y = cells.height() - 15;
        font.paint(cells, 2 - 5 * skin, y, texts[text as usize], style);
        style.underline = false;
        font.underline(cells, 3, 4, 7 + 9 * skin, style);
    });
}
