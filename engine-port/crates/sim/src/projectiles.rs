//! Weapon-owned presentation data shared by the two clients. Server damage stays authoritative.
use serde::Deserialize;
use std::sync::LazyLock;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
pub struct ProjectileLook {
    pub item: u16,
    pub flight_us: u64,
    pub units_per_tick: f32,
    pub delay_us: u64,
    pub after_us: u64,
    pub tail_fraction: f32,
    pub tail_glyph: u8,
    pub head_glyph: u8,
    pub tail_color: u8,
    pub head_color: u8,
    pub dim_head_color: u8,
    pub background: u8,
    pub interpolate_glyphs: bool,
}
pub static LOOKS: LazyLock<Vec<ProjectileLook>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../assets/equipment/projectiles.json"))
        .expect("projectile source data")
});
pub fn look(item: u16) -> Option<ProjectileLook> {
    LOOKS.iter().find(|l| l.item == item).copied()
}
impl ProjectileLook {
    pub fn flight(self, from: [f32; 3], to: [f32; 3]) -> u64 {
        if self.units_per_tick <= 0.0 {
            return self.flight_us;
        }
        let distance = (to[0] - from[0]).hypot(to[1] - from[1]);
        ((distance / self.units_per_tick).ceil().clamp(2.0, 18.0) as u64) * 1_000_000 / 30
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_projectile_weapon_has_one_source_look() {
        for item in crate::catalog::ITEMS
            .iter()
            .filter(|i| i.projectile_units_per_tick > 0.0)
        {
            assert_eq!(
                LOOKS.iter().filter(|l| l.item == item.id).count(),
                1,
                "{}",
                item.slug
            );
        }
        let bolt = look(417).unwrap();
        assert_eq!(
            (
                bolt.flight_us,
                bolt.head_glyph,
                bolt.tail_glyph,
                bolt.background
            ),
            (300000, 45, 61, 16)
        );
        let spell = look(441).unwrap();
        assert_eq!(spell.flight([0.0; 3], [14.0, 0.0, 0.0]), 400000);
    }
}
