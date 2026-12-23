//! Recoloring all materials with a theme, and going back.

use crate::document::Document;
use crate::materials::{Material, PaletteColors, THEMES};

#[derive(Debug, Clone)]
struct Colors {
    materials: Vec<Material>,
    palette: PaletteColors,
}

impl Colors {
    fn of(document: &Document, palette: usize) -> Self {
        Self {
            materials: document.materials.clone(),
            palette: document.palettes[palette].colors,
        }
    }

    fn put_back(&self, document: &mut Document, palette: usize) {
        for (index, old) in self.materials.iter().enumerate() {
            document.edit_material(index, |material| *material = *old);
        }
        document.edit_palette(palette, |colors| *colors = self.palette);
    }
}

#[derive(Debug, Default)]
pub struct Themes {
    active: Option<usize>,
    /// The palette that has the colors of the theme.
    palette: usize,
    /// As it was before the first theme.
    before: Option<Colors>,
}

impl Themes {
    pub fn active(&self) -> Option<usize> {
        self.active
    }

    /// Whether the colors of the palette have changed since the theme was chosen.
    pub fn is_modified(&self, document: &Document) -> bool {
        self.active
            .is_some_and(|theme| document.palettes[self.palette].colors != THEMES[theme].palette())
    }

    /// Use a theme for the materials and a palette. The active one is taken off instead.
    pub fn toggle(&mut self, document: &mut Document, theme: usize, palette: usize) {
        if self.active == Some(theme) {
            return self.take_off(document);
        }
        if self.active.is_none() {
            self.before = Some(Colors::of(document, palette));
            self.palette = palette;
        }
        let Some(before) = &self.before else {
            return;
        };
        let colors = THEMES[theme].palette();
        document.grouped(|document| {
            for (index, old) in before.materials.iter().enumerate() {
                document.edit_material(index, |material| {
                    *material = *old;
                    material.recolor(&THEMES[theme], &colors);
                });
            }
            document.edit_palette(self.palette, |palette| *palette = colors);
        });
        self.active = Some(theme);
    }

    pub fn take_off(&mut self, document: &mut Document) {
        if let Some(before) = self.before.take() {
            document.grouped(|document| before.put_back(document, self.palette));
        }
        self.active = None;
    }
}
