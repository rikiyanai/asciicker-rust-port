//! Bolts in flight and blood on the ground.

use asciicker_sim::catalog;
use bevy::prelude::*;

use crate::render::effects::{Bolt, Effects};
use crate::terrain::RuntimeTerrain;

/// The bolts in flight, with the time of `Time::elapsed` at which each was shot.
#[derive(Resource, Default)]
pub struct Shots(Vec<(u64, u16, [f32; 3], [f32; 3])>);

impl Shots {
    /// Call for every swing the server reports. The weapon catalog owns whether it shoots.
    pub fn swing(&mut self, weapon: u16, from: [f32; 3], to: [f32; 3], now_us: u64) {
        let shoots = |item: &catalog::Item| item.projectile_units_per_tick > 0.0;
        if catalog::item(weapon).is_some_and(shoots) {
            self.0.push((now_us, weapon, from, to));
        }
    }
}

pub fn show_shots(mut shots: ResMut<Shots>, time: Res<Time>, mut effects: ResMut<Effects>) {
    let now = time.elapsed().as_micros() as u64;
    let age = |shot: u64| now.saturating_sub(shot);
    shots.0.retain(|&(shot, weapon, from, to)| {
        asciicker_sim::projectiles::look(weapon)
            .is_some_and(|look| age(shot) < look.flight(from, to) + look.after_us)
    });
    effects.bolts.clear();
    effects
        .bolts
        .extend(shots.0.iter().map(|&(shot, weapon, from, to)| {
            Bolt {
                look: asciicker_sim::projectiles::look(weapon)
                    .expect("a projectile weapon needs presentation data"),
                from,
                to,
                elapsed_us: age(shot),
            }
        }));
}

/// Splashes to paint on the terrain, in the order in which the server sent them. They wait
/// here until the map is there.
#[derive(Resource, Default)]
pub struct Decals(pub Vec<Decal>);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Decal {
    pub pos: [f32; 2],
    pub radius: f32,
    /// Index of the terrain material; 5 is blood.
    pub material: u8,
}

pub fn paint_decals(mut decals: ResMut<Decals>, terrain: Option<ResMut<RuntimeTerrain>>) {
    let Some(mut terrain) = terrain else {
        return;
    };
    if decals.0.is_empty() || terrain.root.is_none() {
        return;
    }
    for decal in decals.0.drain(..) {
        if decal.radius > 0.0 && decal.material != 255 {
            terrain.paint(decal.pos, decal.radius, decal.material);
        }
    }
}
