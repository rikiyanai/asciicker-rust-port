//! Templates: the layouts of common sheets, one JSON file each.

use std::path::{Path, PathBuf};

use asciicker_viewer::sheet::Rgb;
use serde::Deserialize;

use crate::picture::Picture;
use crate::{Error, Result, at, fail, glyphs};

/// Width and height of a frame in the picture that a template expects.
pub const FRAME: usize = glyphs::SIZE;

#[derive(Debug, Clone, Deserialize)]
pub struct Template {
    pub name: String,
    pub angles: usize,
    /// Frames of each animation.
    pub frames: Vec<usize>,
    #[serde(default)]
    pub animations: Vec<Animation>,
    #[serde(default)]
    pub debug: Debug,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Animation {
    pub name: String,
}

/// What to draw to check the layout.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Debug {
    pub labels: bool,
    pub label_format: Option<String>,
    /// File for the sheet of labels, in the staging folder.
    pub label_sheet: String,
    pub save_intermediate: bool,
}

/// The folder of the template files: beside the program, or in the source tree.
pub fn folder() -> PathBuf {
    let program = std::env::current_exe().ok();
    match program.as_deref().and_then(Path::parent) {
        Some(folder) if folder.join("data/templates").is_dir() => folder.join("data/templates"),
        _ => Path::new(env!("CARGO_MANIFEST_DIR")).join("templates"),
    }
}

/// All templates of a folder, by name.
pub fn load(folder: &Path) -> Result<Vec<Template>> {
    let mut templates = Vec::new();
    for entry in std::fs::read_dir(folder).map_err(at(folder))? {
        let path = entry?.path();
        if path
            .extension()
            .is_some_and(|extension| extension == "json")
        {
            let text = std::fs::read_to_string(&path).map_err(at(&path))?;
            templates.push(parse(&text).map_err(at(&path))?);
        }
    }
    templates.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(templates)
}

fn parse(text: &str) -> Result<Template> {
    let template: Template =
        serde_json::from_str(text).map_err(|error| Error(error.to_string()))?;
    if !matches!(template.angles, 1 | 4 | 8) {
        fail!("angles must be 1, 4 or 8, not {}", template.angles);
    }
    if template.frames.is_empty() || template.frames.contains(&0) {
        fail!(
            "each animation needs at least one frame: {:?}",
            template.frames
        );
    }
    Ok(template)
}

impl Template {
    pub fn columns(&self) -> usize {
        self.frames.iter().sum()
    }

    /// The size of the picture in pixels.
    pub fn size(&self) -> (usize, usize) {
        (self.columns() * FRAME, self.angles * FRAME)
    }

    /// Fails if the picture is smaller than the template. A larger one is reduced to its size,
    /// with black borders, if `reduce` is set.
    pub fn fit(&self, picture: Picture, reduce: bool) -> Result<Picture> {
        let (width, height) = self.size();
        if picture.width < width || picture.height < height {
            fail!(
                "Grid validation failed for template '{}':\n  \
                 Expected: {width}x{height}px ({FRAME}px/cell, {} rows × {} cols)\n  \
                 Actual: {}x{}px\n  \
                 Layout: angles={}, frames={:?}\n  \
                 Fix: Resize image to match template dimensions",
                self.name,
                self.angles,
                self.columns(),
                picture.width,
                picture.height,
                self.angles,
                self.frames
            );
        }
        if !reduce || (picture.width, picture.height) == (width, height) {
            return Ok(picture);
        }
        let ratio =
            (width as f64 / picture.width as f64).min(height as f64 / picture.height as f64);
        let scaled = |side: usize| (side as f64 * ratio) as usize;
        let small = picture.resize_nearest(scaled(picture.width), scaled(picture.height));
        let mut fitted = Picture::new(width, height, [0; 3]);
        fitted.alpha = picture.alpha.map(|_| vec![255; width * height]);
        let border = ((width - small.width) / 2, (height - small.height) / 2);
        fitted.paste(&small, border.0, border.1);
        Ok(fitted)
    }

    /// The sheet of labels that the template asks for: its file and the picture.
    pub fn labels(&self, name: &str) -> Option<(PathBuf, Picture)> {
        let file = &self.debug.label_sheet;
        if file.is_empty() && !self.debug.labels {
            return None;
        }
        let path = if file.is_empty() {
            format!("debug/{name}_debug.png")
        } else {
            file.clone()
        };
        Some((path.into(), self.draw_labels(name)))
    }

    fn draw_labels(&self, name: &str) -> Picture {
        const WHITE: Rgb = [255; 3];
        let (width, height) = self.size();
        let mut picture = Picture::new(width, height, WHITE);
        let mut alpha = vec![0; width * height];
        for y in 0..height {
            for x in 0..width {
                // Dots of two pixels, then four empty ones, along the grid.
                if (x % FRAME < 2 && y % 6 <= 2) || (y % FRAME < 2 && x % 6 <= 2) {
                    alpha[y * width + x] = 128;
                }
            }
        }
        picture.alpha = Some(alpha);
        for angle in 0..self.angles {
            let mut column = 0;
            for (animation, &frames) in self.frames.iter().enumerate() {
                let animation = self
                    .animations
                    .get(animation)
                    .map(|known| known.name.as_str());
                for frame in 0..frames {
                    let (x, y) = (column * FRAME, angle * FRAME);
                    let label = self.label(angle, animation, frame);
                    let source = format!("{name}_{angle}_{frame}.png");
                    let lines = [
                        (1, label, 255),
                        (9, format!("({x},{y})"), 200),
                        (17, source, 180),
                    ];
                    for (line, text, alpha) in lines {
                        for (i, glyph) in text.bytes().enumerate() {
                            let x = x + 1 + i * FRAME;
                            glyphs::write(&mut picture, x, y + line, glyph, WHITE, alpha);
                        }
                    }
                    column += 1;
                }
            }
        }
        picture
    }

    fn label(&self, angle: usize, animation: Option<&str>, frame: usize) -> String {
        match (&self.debug.label_format, animation) {
            (Some(format), _) if animation.is_some() || !format.contains("{anim}") => format
                .replace("{angle}", &angle.to_string())
                .replace("{frame}", &frame.to_string())
                .replace("{anim}", animation.unwrap_or_default()),
            (_, Some(animation)) => format!("A{angle:02}-{animation}:{frame:02}"),
            _ => format!("A{angle:02}-F{frame:02}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_templates_load() {
        let templates = load(&folder()).unwrap();
        let names: Vec<&str> = templates
            .iter()
            .map(|template| template.name.as_str())
            .collect();
        let expected = [
            "item_potion",
            "item_sword",
            "player_attack",
            "player_fall",
            "player_idle_walk",
            "ui_button",
        ];
        assert_eq!(names, expected);
        let walk = &templates[4];
        assert_eq!(
            (walk.angles, walk.columns(), walk.size()),
            (8, 9, (108, 96))
        );
        assert_eq!(walk.label(2, Some("walk"), 3), "A2-walk:3");
        assert_eq!(walk.label(2, None, 3), "A02-F03");
    }

    #[test]
    fn a_picture_must_fill_the_template() {
        let template = parse(r#"{"name": "a", "angles": 1, "frames": [2]}"#).unwrap();
        let picture = |width, height| Picture::new(width, height, [9; 3]);
        assert!(template.fit(picture(23, 12), true).is_err());
        let kept = template.fit(picture(48, 48), false).unwrap();
        assert_eq!((kept.width, kept.height), (48, 48));
        let fitted = template.fit(picture(48, 48), true).unwrap();
        assert_eq!((fitted.width, fitted.height), (24, 12));
        // 48x48 becomes 12x12, with a border of six pixels on both sides.
        let row: Vec<u8> = fitted.rgb[..24].iter().map(|color| color[0]).collect();
        assert_eq!(row, [[0; 6], [9; 6], [9; 6], [0; 6]].concat());
    }

    #[test]
    fn a_wrong_template_is_refused() {
        assert!(parse(r#"{"name": "a", "angles": 2, "frames": [1]}"#).is_err());
        assert!(parse(r#"{"name": "a", "angles": 1, "frames": []}"#).is_err());
        assert!(parse(r#"{"name": "a", "angles": 1}"#).is_err());
    }
}
