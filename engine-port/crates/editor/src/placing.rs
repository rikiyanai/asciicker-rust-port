//! Putting meshes, sprites, items and generators of enemies on the map.

use std::f64::consts::PI;

use asciicker_sim::a3d::{DEFAULT_MATERIAL_KEY, Instance, ItemId};
use asciicker_sim::map_data::EnemyGenerator;

use crate::assets::Sprite;
use crate::math::{FastRand, HEIGHT_SCALE, Matrix, Ray, cross, dot, product, rotation, transform};
use crate::world::{USE_TREE, VISIBLE};

/// How a kind of mesh is put on the map.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MeshPlacing {
    /// Powers of two, in the directions of the mesh, and how much they vary.
    pub scale: [f32; 3],
    pub scale_random: [f32; 3],
    /// Turning around the axis of the mesh in degrees, and the part of a full turn it varies.
    pub turn: f32,
    pub turn_random: f32,
    /// Leaning to the sides in degrees, and the part of a full turn it varies.
    pub lean: [f32; 2],
    pub lean_random: [f32; 2],
    /// From 0 to 1, how much it follows the slope of the terrain.
    pub align: f32,
    /// Above the ground.
    pub height: f32,
}

fn spread(random: &mut FastRand) -> f64 {
    f64::from(random.draw()) / f64::from(FastRand::MAX) - 0.5
}

impl MeshPlacing {
    /// Where and how to put a mesh. `normal` is that of the ground, with a length of 1.
    pub fn matrix(&self, at: [f64; 3], normal: [f64; 3], random: &mut FastRand) -> Matrix {
        let mut size = [0.0; 16];
        size[15] = 1.0;
        for i in 0..3 {
            let power =
                f64::from(self.scale[i]) + f64::from(2.0 * self.scale_random[i]) * spread(random);
            size[i * 5] = 2f64.powf(power);
        }
        let turn = f64::from(self.turn) + f64::from(360.0 * self.turn_random) * spread(random);
        let turn = rotation([0.0, 0.0, 1.0], turn * PI / 180.0);

        let mut lean = |i: usize| {
            f64::from(self.lean[i]) / 180.0 + f64::from(2.0 * self.lean_random[i]) * spread(random)
        };
        let mut axis = [lean(0), lean(1), 0.0];
        let half_turns = (axis[0] * axis[0] + axis[1] * axis[1]).sqrt();
        if half_turns != 0.0 {
            axis = axis.map(|v| v / half_turns);
        }
        let lean = rotation(axis, half_turns.min(1.0) * PI);

        let up = transform(&lean, [0.0, 0.0, 1.0]);
        let mut axis = cross(up, normal);
        let sin = dot(axis, axis).sqrt();
        if sin > 0.0 {
            axis = axis.map(|v| v / sin);
        }
        let align = rotation(axis, sin.min(1.0).asin() * f64::from(self.align));

        let mut place = [0.0; 16];
        (place[0], place[5], place[15]) = (1.0, 1.0, 1.0);
        place[10] = HEIGHT_SCALE.into();
        place[12..15].copy_from_slice(&[at[0], at[1], at[2] + f64::from(self.height)]);
        product(
            &product(&place, &product(&align, &lean)),
            &product(&turn, &size),
        )
    }
}

/// The normal of terrain that a ray hit.
pub fn ground_normal(ray: &Ray) -> [f64; 3] {
    let scale = f64::from(HEIGHT_SCALE);
    let normal = [ray.normal[0] / scale, ray.normal[1] / scale, ray.normal[2]];
    let length = dot(normal, normal).sqrt();
    normal.map(|v| v / length)
}

pub fn mesh(name: &str, inst_name: &str, tm: Matrix, story_id: i32) -> Instance {
    Instance::Mesh {
        mesh_id: name.into(),
        inst_name: inst_name.into(),
        tm,
        flags: USE_TREE | VISIBLE,
        story_id,
        material_key: DEFAULT_MATERIAL_KEY,
        uid: 0,
    }
}

/// How a kind of sprite is put on the map.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpritePlacing {
    /// In degrees.
    pub yaw: f32,
    pub anim: i32,
    pub frame: i32,
    /// How long the animation stays at the first frame, at each one forwards, at the last one
    /// and at each one backwards.
    pub reps: [i32; 4],
    pub height: f32,
    pub random_anim: bool,
    pub random_frame: bool,
    pub random_yaw: bool,
}

impl SpritePlacing {
    /// Sprites with several animations run through the second one, others go to and fro.
    pub fn of(sprite: &Sprite) -> Self {
        let moves = sprite.anims.len() > 1;
        Self {
            yaw: 0.0,
            anim: moves.into(),
            frame: 0,
            reps: if moves { [0, 4, 0, 0] } else { [20, 2, 10, 4] },
            height: 0.0,
            random_anim: false,
            random_frame: false,
            random_yaw: false,
        }
    }

    pub fn instance(
        &self,
        name: &str,
        sprite: &Sprite,
        at: [f64; 3],
        random: &mut FastRand,
    ) -> Instance {
        let anims = sprite.anims.len() as i32;
        let anim = if self.random_anim {
            random.draw() % anims
        } else {
            self.anim.clamp(0, anims - 1)
        };
        let frames = sprite.anims[anim as usize] as i32;
        let frame = if self.random_frame {
            random.draw() % frames
        } else {
            self.frame.rem_euclid(frames)
        };
        let yaw = if self.random_yaw {
            (random.draw() % 360) as f32
        } else {
            self.yaw
        };
        let [x, y, z] = at.map(|v| v as f32);
        Instance::Sprite {
            sprite_name: name.into(),
            pos: [x, y, z + self.height],
            yaw,
            anim,
            frame,
            reps: self.reps,
            flags: USE_TREE | VISIBLE,
            story_id: -1,
        }
    }
}

/// An item that one can put on the map.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemChoice {
    pub label: &'static str,
    pub id: i32,
    pub style: i32,
}

pub const ITEMS: [ItemChoice; 15] = {
    const fn item(label: &'static str, id: i32, style: i32) -> ItemChoice {
        ItemChoice { label, id, style }
    }
    [
        item("Gold Hat / Default", 400, 500),
        item("Gold Hat / Gold", 400, 501),
        item("Gold Hat / Dark", 400, 502),
        item("Cyan Suit / Default", 401, 500),
        item("Cyan Suit / Gold", 401, 501),
        item("Cyan Suit / Dark", 401, 502),
        item("Shield / Default", 402, 500),
        item("Shield / Gold", 402, 501),
        item("Shield / Dark", 402, 502),
        item("Sword", 403, 500),
        item("Heavy Weapon", 404, 500),
        item("Heal", 405, 500),
        item("Big Heal", 406, 500),
        item("Bone Loot", 407, 500),
        item("Gem Loot", 408, 500),
    ]
};

impl ItemChoice {
    /// The way in which items lie in the world.
    const KIND: i32 = 603;

    pub fn instance(&self, at: [f64; 3]) -> Instance {
        Instance::Item {
            item: ItemId::Definition {
                id: self.id,
                style: self.style,
                kind: Self::KIND,
            },
            count: 1,
            pos: at.map(|v| v as f32),
            yaw: 0.0,
            flags: USE_TREE | VISIBLE,
            story_id: -1,
        }
    }
}

/// A generator with its numbers in their ranges.
pub fn generator(from: EnemyGenerator) -> EnemyGenerator {
    let part = |v: i32| v.clamp(0, 10);
    let revive_min = part(from.revive_min);
    EnemyGenerator {
        pos: from.pos,
        alive_max: from.alive_max.clamp(1, 7),
        revive_min,
        revive_max: from.revive_max.clamp(revive_min, 10),
        armor: part(from.armor),
        helmet: part(from.helmet),
        shield: part(from.shield),
        sword: part(from.sword),
        crossbow: part(from.crossbow),
    }
}
