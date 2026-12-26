//! Tame animals that roam and carry riders, as `creatures.json` describes them. The file is part
//! of the program, as that of the [structures](crate::structures).
//!
//! An animal without a rider is an NPC that carries the item by which players mount it. Some are
//! wild at first and hunt players. Whoever beats one can ride it.

use std::sync::LazyLock;

use serde::Deserialize;

use crate::catalog::{self, Item, ItemUse, slot};
use crate::movement::Gait;

/// They roam this far around the place where they were left.
pub const ROAM_RADIUS: f32 = 31.0;
/// They stand still while somebody who could mount them is this close.
pub const WAIT_RADIUS: f32 = 12.5;

/// In the order of the file.
pub static CREATURES: LazyLock<Vec<Creature>> = LazyLock::new(|| {
    let entries: Vec<Entry> =
        serde_json::from_str(include_str!("../creatures.json")).expect("creatures.json");
    entries.into_iter().map(Entry::creature).collect()
});

#[derive(Debug)]
pub struct Creature {
    pub name: &'static str,
    /// What players pick up to ride it, and have as long as they do.
    pub item: Item,
    /// Its looks without a rider.
    pub skin: u16,
    pub profile: u16,
    pub ridden: Gait,
    /// Without it, it waits where it is.
    pub roaming: Option<Gait>,
    /// Whether riders can use their weapons.
    pub rider_fights: bool,
    /// What it is like until somebody beats it.
    pub wild: Option<Wild>,
    /// Names of the maps on which there is one without anybody placing it.
    pub lives_on: Vec<String>,
    /// Where it is looked for a place, counted from where players start.
    pub from_start: [f32; 2],
    pub figure: Figure,
}

impl Creature {
    /// The wild one, if it looks like this.
    pub fn wild_with_skin(&self, skin: u16) -> Option<&Wild> {
        self.wild.as_ref().filter(|wild| wild.skin == skin)
    }
}

/// A creature that hunts players on foot.
#[derive(Debug)]
pub struct Wild {
    pub skin: u16,
    pub profile: u16,
    pub eye: Color,
    pub health: i16,
    pub gait: Gait,
    /// From how far away it sees players, in world units.
    pub sight: f32,
    pub damage: i16,
    /// Ticks from the end of one attack to the next.
    pub rest: u32,
    /// From how far away every weapon hits it at least. It is larger than a person.
    pub hit_from: f32,
    /// Its weapon, with the reach. Its id is 0, as that of bare hands.
    pub bite: Item,
}

/// Ticks of an attack: it draws back, strikes and recovers.
pub const STRIKE_TICKS: [u32; 3] = [4, 1, 4];

/// How far forward and up the front feet reach this many ticks into an attack.
pub fn lunge(ticks: u32) -> [f32; 2] {
    let [draw_back, strike, recover] = STRIKE_TICKS;
    match ticks {
        _ if ticks < draw_back => [-0.28, 0.0],
        _ if ticks < draw_back + strike => [0.62, 0.26],
        _ if ticks < draw_back + strike + recover => [0.14, 0.0],
        _ => [0.0; 2],
    }
}

/// What a creature looks like. Lengths are in a measure of its own, see [`Figure::size`].
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Figure {
    /// World units for each unit of the lengths.
    pub size: f32,
    pub body: BodyPlan,
    pub segments: usize,
    /// Between the middles of two segments.
    pub spacing: f32,
    /// The segment on which the rider sits. Those behind it are dragged.
    pub seat: usize,
    /// Of the middle of the body above the ground.
    pub body_height: f32,
    /// Across, up and along.
    pub radii: [f32; 3],
    /// Height of the rider above the middle of the segment.
    pub saddle: f32,
    /// How far behind that the rider sits.
    #[serde(default)]
    pub saddle_behind: f32,
    /// How far the feet of a segment are from its middle.
    pub reach: f32,
    pub upper_leg: f32,
    pub lower_leg: f32,
    pub knee_out: f32,
    #[serde(default)]
    pub knee_ahead: f32,
    /// Of slow and of fast walks.
    pub stride: [f32; 2],
    pub step_height: f32,
    /// Side, place of the hip along the body, place of the foot across and along, and the group
    /// that steps together. Without this every segment but the head has a pair.
    #[serde(default)]
    pub legs: Vec<(f32, f32, f32, f32, usize)>,
    pub inks: Inks,
    pub papers: Papers,
}

/// How the parts of the body are drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BodyPlan {
    /// A hull with wing cases, and a head with a horn.
    Beetle,
    /// Plates over each other, and a head with claws.
    Centipede,
    /// Lines without paper: legs, a head with two eyes and an abdomen.
    Spider,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Inks {
    pub shell: Color,
    pub mark: Color,
    pub leg: Color,
    pub far_leg: Color,
    pub head: Color,
    pub horn: Color,
    pub eye: Color,
    pub feeler: Color,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Papers {
    pub shell: Color,
    pub mark: Color,
    pub head: Color,
    pub horn: Color,
}

/// Written as six digits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct Color(pub [u8; 3]);

impl TryFrom<String> for Color {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        let number = u32::from_str_radix(&text, 16);
        match number {
            Ok(number) if text.len() == 6 => {
                let [_, r, g, b] = number.to_be_bytes();
                Ok(Self([r, g, b]))
            }
            _ => Err(format!("{text:?} is no color")),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    name: String,
    item: u16,
    mount: u16,
    skin: u16,
    profile: u16,
    ridden: Gait,
    roaming: Option<Gait>,
    rider_fights: bool,
    wild: Option<WildEntry>,
    #[serde(default)]
    lives_on: Vec<String>,
    from_start: [f32; 2],
    figure: Figure,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WildEntry {
    skin: u16,
    profile: u16,
    eye: Color,
    health: i16,
    pace: f32,
    sight: f32,
    reach: f32,
    damage: i16,
    rest: u32,
    hit_from: f32,
}

impl WildEntry {
    fn wild(self) -> Wild {
        Wild {
            skin: self.skin,
            profile: self.profile,
            eye: self.eye,
            health: self.health,
            // It looks at whom it hunts.
            gait: Gait {
                pace: self.pace,
                turn: 180.0,
            },
            sight: self.sight,
            damage: self.damage,
            rest: self.rest,
            hit_from: self.hit_from,
            bite: Item {
                swing_range: self.reach,
                ..catalog::wearable(0, 0, "", "")
            },
        }
    }
}

impl Entry {
    fn creature(self) -> Creature {
        // These live as long as the program.
        let name: &str = self.name.leak();
        let slug: &str = format!("{name}_mountable").leak();
        Creature {
            name,
            item: Item {
                usage: ItemUse::Mount,
                mount: self.mount,
                ..catalog::wearable(self.item, slot::MOUNT, slug, slug)
            },
            skin: self.skin,
            profile: self.profile,
            ridden: self.ridden,
            roaming: self.roaming,
            rider_fights: self.rider_fights,
            wild: self.wild.map(WildEntry::wild),
            lives_on: self.lives_on,
            from_start: self.from_start,
            figure: self.figure,
        }
    }
}

/// The creature that one rides with this mount.
pub fn mounted(mount: u16) -> Option<&'static Creature> {
    CREATURES
        .iter()
        .find(|c| mount != 0 && c.item.mount == mount)
}

/// The creature with this item.
pub fn of_item(item: u16) -> Option<&'static Creature> {
    CREATURES.iter().find(|c| c.item.id == item)
}

/// The creature that looks like this without a rider, tame or wild.
pub fn with_skin(skin: u16) -> Option<&'static Creature> {
    let looks_so = |c: &&Creature| c.skin == skin || c.wild_with_skin(skin).is_some();
    CREATURES.iter().find(looks_so)
}

/// Those that live on a map, which is named by its file without folder and extension.
pub fn of_map(name: &str) -> Vec<&'static Creature> {
    let lives_there = |c: &&Creature| c.lives_on.iter().any(|map| map == name);
    CREATURES.iter().filter(lives_there).collect()
}

/// What a creature without a rider is up to.
#[derive(Debug, Clone)]
pub struct Roaming {
    home: [f32; 2],
    /// Degrees, as those of characters.
    pub heading: f32,
    pub is_walking: bool,
    ticks_left: u32,
    leg: u32,
}

impl Roaming {
    pub fn around(home: [f32; 2], heading: f32) -> Self {
        Self {
            home,
            heading,
            is_walking: false,
            ticks_left: 30,
            leg: 0,
        }
    }

    /// To be called in every tick in which it does not wait for somebody.
    pub fn go_on(&mut self, name: &str, pos: [f32; 2]) {
        self.ticks_left = self.ticks_left.saturating_sub(1);
        if self.ticks_left == 0 {
            self.next_leg(name, pos, false);
        }
    }

    /// Something is in the way.
    pub fn turn_away(&mut self, name: &str, pos: [f32; 2]) {
        self.next_leg(name, pos, true);
    }

    /// Walks of 3 to 6 seconds take turns with rests of 1 to 3 seconds. Those who are far out turn
    /// home.
    fn next_leg(&mut self, name: &str, [x, y]: [f32; 2], is_blocked: bool) {
        self.leg += 1;
        let roll = noise(name, self.leg, 1);
        self.is_walking = is_blocked || !self.is_walking;
        self.ticks_left = if self.is_walking {
            90 + (roll * 90.0) as u32
        } else {
            30 + (roll * 60.0) as u32
        };
        if !self.is_walking {
            return;
        }
        let [dx, dy] = [self.home[0] - x, self.home[1] - y];
        let roll = noise(name, self.leg, 2) as f32;
        let heading = if is_blocked {
            self.heading + 180.0 * (0.6 + 0.8 * roll)
        } else if dx.hypot(dy) > ROAM_RADIUS * 0.6 {
            crate::movement::facing_towards(dx, dy) + (roll - 0.5).to_degrees()
        } else {
            self.heading + ((roll - 0.5) * 3.6).to_degrees()
        };
        self.heading = heading.rem_euclid(360.0);
    }
}

/// From 0 to 1, always the same for the same leg, so that a world can be played again.
fn noise(name: &str, leg: u32, salt: u32) -> f64 {
    let mut hash = 2_166_136_261 ^ salt;
    for byte in format!("{name}:{leg}").bytes() {
        hash = (hash ^ u32::from(byte)).wrapping_mul(16_777_619);
    }
    hash = (hash ^ (hash >> 15)).wrapping_mul(2_246_822_507);
    f64::from(hash ^ (hash >> 13)) / 4_294_967_296.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skins::Skins;

    #[test]
    fn every_creature_is_sound() {
        for creature in CREATURES.iter() {
            let (name, figure) = (creature.name, &creature.figure);
            assert!(figure.seat < figure.segments, "{name}");
            assert!(
                figure.size > 0.0 && creature.item.slug.len() <= 32,
                "{name}"
            );
            // Those that ride go faster than on foot, and faster than an animal that is alone.
            assert!(creature.ridden.pace > 1.0, "{name}");
            if let Some(roaming) = creature.roaming {
                assert!(roaming.pace < creature.ridden.pace, "{name}");
                assert!(roaming.turn < creature.ridden.turn, "{name}");
            }
            let wild = creature.wild.as_ref();
            let looks = [
                Some((creature.skin, creature.profile)),
                wild.map(|w| (w.skin, w.profile)),
            ];
            for (skin, profile) in looks.into_iter().flatten() {
                let is_taken = Skins::built_in().profile(profile).is_some();
                assert!(!is_taken, "{name} has the profile of a skin");
                let same = with_skin(skin).unwrap();
                assert!(
                    std::ptr::eq(same, creature),
                    "{name} has the skin of {}",
                    same.name
                );
            }
            // Players on foot get away from it, and see it come.
            assert!(wild.is_none_or(|w| w.gait.pace < 1.0 && w.sight > w.bite.swing_range));
            assert!(wild.is_none_or(|w| w.hit_from > w.bite.swing_range));
        }
    }

    #[test]
    fn a_leg_is_a_walk_or_a_rest() {
        let mut roaming = Roaming::around([0.0; 2], 0.0);
        let mut again = roaming.clone();
        let mut lengths = [Vec::new(), Vec::new()];
        let mut length = 0;
        for _ in 0..10_000 {
            let was_walking = roaming.is_walking;
            roaming.go_on("beetle", [0.0; 2]);
            again.go_on("beetle", [0.0; 2]);
            length += 1;
            if roaming.is_walking != was_walking {
                lengths[usize::from(was_walking)].push(length);
                length = 0;
            }
        }
        assert_eq!(roaming.heading, again.heading, "it is the same every time");
        let [rests, walks] = lengths;
        assert!(walks.len() > 40 && walks.iter().all(|t| (90..=180).contains(t)));
        assert!(rests.iter().all(|t| (30..=90).contains(t)), "{rests:?}");
        assert!(walks.iter().any(|t| t != &walks[0]));
    }

    #[test]
    fn those_far_out_turn_home_and_those_blocked_turn_away() {
        for name in ["beetle", "centipede"] {
            let mut roaming = Roaming::around([0.0; 2], 0.0);
            while !roaming.is_walking {
                roaming.go_on(name, [30.0, 0.0]);
            }
            let off = (roaming.heading - 270.0).abs();
            assert!(off <= 29.0, "home is in the west: {}", roaming.heading);
            let before = roaming.heading;
            roaming.turn_away(name, [30.0, 0.0]);
            let turn = (roaming.heading - before).rem_euclid(360.0);
            assert!(
                roaming.is_walking && (107.0..=253.0).contains(&turn),
                "{turn}"
            );
        }
    }
}
