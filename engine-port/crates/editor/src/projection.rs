//! Where on earth a place of a map is, for maps made of OpenStreetMap data.

use std::path::Path;

use serde::Deserialize;

const EARTH_RADIUS: f64 = 6378137.0;

#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize)]
pub struct Projection {
    pub scene_lat: f64,
    pub scene_lon: f64,
    /// Units of the map for a meter.
    pub content_scale: f64,
    #[serde(default)]
    pub terrain_shift: Shift,
    #[serde(default)]
    pub calibration_offset_x: f64,
    #[serde(default)]
    pub calibration_offset_y: f64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize)]
pub struct Shift {
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub y: f64,
}

impl Projection {
    /// That of the metadata in the same folder as a map.
    pub fn beside(map: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(map.with_file_name("terrain_metadata.json")).ok()?;
        let projection: Self = serde_json::from_str(&text).ok()?;
        let is_good = projection.content_scale > 0.0 && projection.scene_lat != 0.0;
        is_good.then_some(projection)
    }

    /// Latitude and longitude in degrees.
    pub fn on_earth(&self, x: f64, y: f64) -> [f64; 2] {
        let meters = self.content_scale * EARTH_RADIUS;
        let x = (x - self.calibration_offset_x - self.terrain_shift.x) / meters;
        let y = (y - self.calibration_offset_y - self.terrain_shift.y) / meters;
        let d = y + self.scene_lat.to_radians();
        [
            (d.sin() / x.cosh()).asin().to_degrees(),
            self.scene_lon + (x.sinh() / d.cos()).atan().to_degrees(),
        ]
    }
}
