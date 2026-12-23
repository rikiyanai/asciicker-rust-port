//! The extended glyphs that ASCIIID knows by name and its presets of them, from the tables in
//! `asciiid.cpp`.

/// Id of the first one in [`LABELS`].
pub const FIRST: u32 = 512;

pub struct Label {
    pub name: &'static str,
    pub unicode: char,
    /// The glyph of code page 437 that stands for it where only those can be shown.
    pub fallback: u8,
}

const fn label(name: &'static str, unicode: char, fallback: u8) -> Label {
    Label {
        name,
        unicode,
        fallback,
    }
}

pub fn find(glyph: u32) -> Option<&'static Label> {
    LABELS.get(glyph.checked_sub(FIRST)? as usize)
}

/// The glyph of code page 437 for any glyph.
pub fn fallback(glyph: u32) -> u8 {
    match u8::try_from(glyph) {
        Ok(glyph) => glyph,
        Err(_) => find(glyph).map_or(b'?', |label| label.fallback),
    }
}

pub struct Preset {
    /// The kind of material it is meant for.
    pub material: &'static str,
    pub name: &'static str,
    pub glyphs: &'static [u32],
    pub note: &'static str,
}

impl Preset {
    /// Describes it, or the glyph that is `missing` to use it.
    pub fn tooltip(&self, missing: Option<u32>) -> String {
        let first = match missing {
            None => format!(
                "Apply {} admitted extended GlyphIds to the active material ramp.",
                self.glyphs.len()
            ),
            Some(glyph) => {
                format!("Unavailable: GlyphId {glyph} is not admitted by the active manifest.")
            }
        };
        let glyphs = self.glyphs.iter();
        let glyphs = glyphs.map(|&glyph| format!("{glyph}/0x{:02X}", fallback(glyph)));
        let glyphs = glyphs.collect::<Vec<_>>().join(", ");
        format!("{first}\n{}\nGlyphIds/fallbacks: {glyphs}", self.note)
    }
}

#[rustfmt::skip]
pub const LABELS: [Label; 120] = [
    label("integral", '\u{222b}', b'|'),
    label("delta", '\u{2206}', b'^'),
    label("nabla", '\u{2207}', b'v'),
    label("angle", '\u{2220}', b'<'),
    label("perpendicular", '\u{27c2}', b'+'),
    label("parallel", '\u{2225}', b'|'),
    label("slash", '\u{2215}', b'/'),
    label("backslash", '\u{2216}', b'\\'),
    label("wave", '\u{2301}', b'~'),
    label("dashed", '\u{2307}', b'-'),
    label("corner tl", '\u{231c}', b'.'),
    label("corner tr", '\u{231d}', b'.'),
    label("corner bl", '\u{231e}', b'\''),
    label("corner br", '\u{231f}', b'\''),
    label("bottom", '\u{22a5}', b'T'),
    label("top", '\u{22a4}', b'T'),
    label("dot", '\u{b7}', b'.'),
    label("bullet", '\u{2219}', b'.'),
    label("ring", '\u{2218}', b'o'),
    label("small ring", '\u{25e6}', b'o'),
    label("therefore", '\u{2234}', b':'),
    label("because", '\u{2235}', b':'),
    label("diag down", '\u{22f1}', b'.'),
    label("diag up", '\u{22f0}', b'.'),
    label("diamond", '\u{25c7}', b'o'),
    label("solid diamond", '\u{25c6}', b'@'),
    label("square", '\u{25a1}', b'o'),
    label("solid square", '\u{25a0}', b'#'),
    label("circle", '\u{25cb}', b'o'),
    label("target", '\u{25ce}', b'O'),
    label("triple wave", '\u{224b}', b'~'),
    label("approx", '\u{2248}', b'='),
    label("sine wave", '\u{223f}', b'~'),
    label("reversed sine wave", '\u{223d}', b'~'),
    label("arc", '\u{2312}', b'~'),
    label("dot operator", '\u{22c5}', b'.'),
    label("ring above", '\u{2da}', b'\''),
    label("grass quote left", '\u{2018}', b'\''),
    label("grass quote right", '\u{2019}', b'\''),
    label("ditto", '\u{3003}', b'"'),
    label("acute stroke", '\u{b4}', b'\''),
    label("grave stroke", '\u{60}', b'`'),
    label("low stroke left", '\u{201a}', b'`'),
    label("low stroke right", '\u{201b}', b'\''),
    label("katakana no", '\u{30ce}', b'/'),
    label("katakana ha", '\u{30cf}', b'v'),
    label("katakana he", '\u{30d8}', b'^'),
    label("katakana to", '\u{30c8}', b'7'),
    label("katakana i", '\u{30a4}', b'i'),
    label("katakana ri", '\u{30ea}', b'|'),
    label("katakana so", '\u{30bd}', b'v'),
    label("katakana tsu", '\u{30c4}', b'w'),
    label("word separator dot", '\u{30fb}', b'.'),
    label("dot above", '\u{2d9}', b'\''),
    label("right tack", '\u{22a2}', b'l'),
    label("left tack", '\u{22a3}', b'l'),
    label("smile arc", '\u{2323}', b'u'),
    label("frown arc", '\u{2322}', b'n'),
    label("breve", '\u{2d8}', b'v'),
    label("snow star bright", '\u{2744}', b'*'),
    label("snow star light", '\u{2745}', b'*'),
    label("six spoke star", '\u{2731}', b'*'),
    label("eight spoke star", '\u{2734}', b'*'),
    label("asterisk star", '\u{2733}', b'*'),
    label("open center star", '\u{2732}', b'*'),
    label("asterisk operator", '\u{2217}', b'*'),
    label("star operator", '\u{22c6}', b'*'),
    label("white square round", '\u{25a2}', b'o'),
    label("square target", '\u{25a3}', b'#'),
    label("diamond target", '\u{25c8}', b'@'),
    label("diamond fill", '\u{25c6}', b'@'),
    label("dotted circle", '\u{25cc}', b'o'),
    label("circle fill", '\u{25cf}', b'@'),
    label("left half circle", '\u{25d0}', b'O'),
    label("right half circle", '\u{25d1}', b'O'),
    label("lower half circle", '\u{25d2}', b'O'),
    label("upper half circle", '\u{25d3}', b'O'),
    label("small up triangle", '\u{25b4}', b'^'),
    label("small down triangle", '\u{25be}', b'v'),
    label("small left triangle", '\u{25c2}', b'<'),
    label("small right triangle", '\u{25b8}', b'>'),
    label("white left triangle", '\u{25c1}', b'<'),
    label("white right triangle", '\u{25b7}', b'>'),
    label("black left triangle", '\u{25c0}', b'<'),
    label("black right triangle", '\u{25b6}', b'>'),
    label("white up triangle", '\u{25b3}', b'^'),
    label("white down triangle", '\u{25bd}', b'v'),
    label("lozenge", '\u{25ca}', b'o'),
    label("katakana a", '\u{30a2}', b'?'),
    label("katakana u", '\u{30a6}', b'?'),
    label("katakana e", '\u{30a8}', b'?'),
    label("katakana o", '\u{30aa}', b'?'),
    label("katakana ka", '\u{30ab}', b'?'),
    label("katakana ki", '\u{30ad}', b'?'),
    label("katakana ku", '\u{30af}', b'?'),
    label("katakana ke", '\u{30b1}', b'?'),
    label("katakana ko", '\u{30b3}', b'?'),
    label("katakana sa", '\u{30b5}', b'?'),
    label("katakana shi", '\u{30b7}', b'?'),
    label("katakana su", '\u{30b9}', b'?'),
    label("katakana se", '\u{30bb}', b'?'),
    label("katakana ta", '\u{30bf}', b'?'),
    label("katakana chi", '\u{30c1}', b'?'),
    label("katakana te", '\u{30c6}', b'?'),
    label("arabic alef", '\u{627}', b'|'),
    label("arabic beh", '\u{628}', b'?'),
    label("arabic teh", '\u{62a}', b'?'),
    label("arabic theh", '\u{62b}', b'?'),
    label("arabic jeem", '\u{62c}', b'?'),
    label("arabic hah", '\u{62d}', b'?'),
    label("arabic khah", '\u{62e}', b'?'),
    label("arabic dal", '\u{62f}', b'?'),
    label("arabic reh", '\u{631}', b'?'),
    label("arabic zain", '\u{632}', b'?'),
    label("arabic seen", '\u{633}', b'~'),
    label("arabic sheen", '\u{634}', b'~'),
    label("arabic sad", '\u{635}', b'o'),
    label("arabic dad", '\u{636}', b'o'),
    label("arabic tah", '\u{637}', b'o'),
    label("arabic zah", '\u{638}', b'o'),
];

#[rustfmt::skip]
pub const PRESETS: [Preset; 26] = [
    Preset { material: "WATER", name: "Contour Flow", glyphs: &[512, 544, 542, 543, 545, 520, 521, 546], note: "admitted extended material preset" },
    Preset { material: "WATER", name: "Surface Sparkle", glyphs: &[530, 531, 529, 547, 528, 548, 532, 533], note: "admitted extended material preset" },
    Preset { material: "WATER", name: "Surface Sparkle Core", glyphs: &[530, 531, 529, 528, 532, 533], note: "admitted Phase 2 core subset" },
    Preset { material: "GRASS", name: "Blade Texture", glyphs: &[549, 550, 551, 552, 553, 554, 555, 520], note: "admitted extended material preset" },
    Preset { material: "GRASS", name: "Katakana Grass", glyphs: &[556, 557, 558, 559, 560, 561, 562, 563], note: "admitted extended material preset" },
    Preset { material: "DIRT", name: "Pebble Noise", glyphs: &[532, 533, 534, 535, 564, 528, 565, 529], note: "admitted extended material preset" },
    Preset { material: "DIRT", name: "Slope Dust", glyphs: &[518, 519, 513, 514, 520, 521, 524, 525], note: "admitted Phase 2 core" },
    Preset { material: "STONE", name: "Edge / Ridge Math", glyphs: &[513, 514, 515, 516, 517, 518, 519, 520], note: "admitted Phase 2 core" },
    Preset { material: "STONE", name: "Hard Fracture", glyphs: &[522, 523, 524, 525, 526, 566, 567, 527], note: "admitted extended material preset" },
    Preset { material: "SAND", name: "Soft Dune", glyphs: &[544, 545, 543, 546, 568, 569, 570, 565], note: "admitted extended material preset" },
    Preset { material: "SAND", name: "Fine Grain", glyphs: &[528, 529, 530, 531, 547, 548, 532, 533], note: "admitted extended material preset" },
    Preset { material: "SNOW", name: "Crystal", glyphs: &[571, 572, 573, 574, 575, 576, 577, 578], note: "admitted extended material preset" },
    Preset { material: "SNOW", name: "Drift", glyphs: &[520, 546, 568, 548, 528, 530, 531, 529], note: "admitted extended material preset" },
    Preset { material: "MUD", name: "Wet Smear", glyphs: &[542, 543, 545, 544, 520, 521, 524, 525], note: "admitted extended material preset" },
    Preset { material: "MUD", name: "Ruts", glyphs: &[518, 519, 516, 517, 526, 566, 567, 527], note: "admitted extended material preset" },
    Preset { material: "COBBLE", name: "Stone Cell", glyphs: &[536, 537, 538, 539, 579, 580, 581, 582], note: "admitted extended material preset" },
    Preset { material: "COBBLE", name: "Round / Joint", glyphs: &[540, 583, 541, 584, 585, 586, 587, 588], note: "admitted extended material preset" },
    Preset { material: "GRAVEL", name: "Mixed Grain", glyphs: &[528, 529, 530, 531, 547, 565, 532, 533], note: "admitted extended material preset" },
    Preset { material: "GRAVEL", name: "Sharp Grain", glyphs: &[589, 590, 591, 592, 593, 594, 534, 535], note: "admitted extended material preset" },
    Preset { material: "KATAKANA", name: "Grass", glyphs: &[556, 557, 558, 561, 562, 563], note: "admitted extended material preset" },
    Preset { material: "KATAKANA", name: "Stone", glyphs: &[560, 606, 607, 559, 604, 605], note: "admitted extended material preset" },
    Preset { material: "KATAKANA", name: "Gravel", glyphs: &[610, 611, 612, 562, 614, 563], note: "admitted extended material preset" },
    Preset { material: "KATAKANA", name: "Dirt", glyphs: &[556, 560, 561, 559, 558], note: "admitted extended material preset" },
    Preset { material: "KATAKANA", name: "Full A-Te", glyphs: &[600, 601, 602, 603, 604, 605, 606, 607, 608, 609, 610, 611, 612, 613, 614, 615], note: "admitted extended material preset" },
    Preset { material: "ARABIC", name: "Curves A-Zah", glyphs: &[616, 617, 618, 619, 620, 621, 622, 623, 624, 625, 626, 627, 628, 629, 630, 631], note: "admitted extended material preset" },
    Preset { material: "ARABIC", name: "Wave Bowl", glyphs: &[626, 627, 628, 629, 617, 618, 619, 620], note: "admitted extended material preset" },
];

/// Code page 437 as Unicode.
const CP437: &str = concat!(
    "\0☺☻♥♦♣♠•◘○◙♂♀♪♫☼►◄↕‼¶§▬↨↑↓→←∟↔▲▼",
    " !\"#$%&'()*+,-./0123456789:;<=>?",
    "@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_",
    "`abcdefghijklmnopqrstuvwxyz{|}~⌂",
    "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒ",
    "áíóúñÑªº¿⌐¬½¼¡«»░▒▓│┤╡╢╖╕╣║╗╝╜╛┐",
    "└┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀",
    "αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■\u{a0}",
);

/// The glyph of code page 437 for a letter.
pub fn from_unicode(letter: char) -> Option<u8> {
    let glyph = CP437.chars().position(|other| other == letter)?;
    u8::try_from(glyph).ok()
}

/// The number of a glyph and what it is.
pub fn describe(glyph: u32) -> String {
    let Ok(byte) = u8::try_from(glyph) else {
        let name = find(glyph).map_or("extended", |label| label.name);
        return format!("GlyphId {glyph} {name} fallback 0x{:02X}", fallback(glyph));
    };
    let unicode = CP437.chars().nth(byte.into()).unwrap_or('\0') as u32;
    if (0x20..0x7f).contains(&byte) {
        format!("0x{byte:02X} '{}' U+{unicode:04X}", char::from(byte))
    } else {
        format!("0x{byte:02X} U+{unicode:04X}")
    }
}

/// The groups in which one can look for an extended glyph.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    Math,
    Box,
    Blocks,
    Shapes,
    Arrows,
    Punctuation,
    Hiragana,
    Katakana,
    Cjk,
    Arabic,
    Other,
}

impl Category {
    pub const ALL: [(Self, &str); 11] = [
        (Self::Math, "Math"),
        (Self::Box, "Box"),
        (Self::Blocks, "Blocks"),
        (Self::Shapes, "Shapes"),
        (Self::Arrows, "Arrows"),
        (Self::Punctuation, "Punct"),
        (Self::Hiragana, "Hiragana"),
        (Self::Katakana, "Katakana"),
        (Self::Cjk, "CJK"),
        (Self::Arabic, "Arabic"),
        (Self::Other, "Other"),
    ];

    pub fn of(glyph: u32) -> Self {
        let Some(label) = find(glyph) else {
            return Self::Other;
        };
        match label.unicode as u32 {
            0x2200..=0x23ff => Self::Math,
            0x2500..=0x257f => Self::Box,
            0x2580..=0x259f => Self::Blocks,
            0x25a0..=0x27bf => Self::Shapes,
            0x2190..=0x21ff | 0x27f0..=0x27ff | 0x2900..=0x297f => Self::Arrows,
            0x00a0..=0x024f | 0x02b0..=0x036f | 0x2000..=0x206f => Self::Punctuation,
            0x3040..=0x309f => Self::Hiragana,
            0x30a0..=0x30ff => Self::Katakana,
            0x3000..=0x303f => Self::Cjk,
            0x0600..=0x06ff => Self::Arabic,
            _ => Self::Other,
        }
    }
}
