//! What the client knows of the world besides the map: players, NPCs, items, shots and
//! blood. The client session fills the components and resources; the systems here turn them
//! into sprites, meshes and effects for the renderer and point the camera.
//!
//! Positions are world units with raw heights.

pub mod compose;
pub mod items;
pub mod rig;
pub mod sheets;
pub mod shots;

use asciicker_sim::appearance::{Appearance, Life, Presentation};
use asciicker_sim::catalog::kind;
use asciicker_sim::creatures::{self, Creature};
use asciicker_sim::movement::HEIGHT_SCALE;
use asciicker_sim::rapture::timeline;
use bevy::prelude::*;

use self::rig::{Land, Mood, Rig};
use crate::game::state::GameState;
use crate::render::WaterConfig;
use crate::render::camera::{GameCamera, camera_update_system};
use crate::render::effects::{Effects, Rapture};
use crate::render::pipeline::PlacedMeshes;
use crate::render::sprite_atlas::SpriteRegistry;
use crate::render::sprite_blit::{SpriteQueue, SpriteRenderEntry};
use crate::session::SessionSet;
use crate::system_sets::{CharacterSet, RenderSet};
use crate::terrain::RuntimeTerrain;
use crate::ui::UiState;

/// The newest tick the server has told us about, 30 per second. All animations of actors
/// follow from it.
#[derive(Resource, Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct GameTick(pub u32);

/// The actor this client plays. The camera follows it.
#[derive(Component)]
pub struct LocalPlayer;

/// A player or an NPC. Despawn the entity when it leaves.
#[derive(Component, Clone, Debug, Default)]
#[require(Rig)]
pub struct Actor {
    pub appearance: Appearance,
    pub presentation: Presentation,
    pub life: Life,
    /// The saucer comes for players only.
    pub is_player: bool,
    /// Where it is drawn.
    pub pos: [f32; 3],
    /// Facing in degrees: 0 = south, 90 = east.
    pub yaw: f32,
    pub hp: i32,
    /// 0 for actors without a health bar.
    pub max_hp: i32,
    /// The newest position from the server, which may be ahead of `pos`.
    pub sample: Sample,
}

/// A position and the tick at which it was true.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sample {
    pub pos: [f32; 3],
    pub tick: u32,
}

impl Actor {
    /// The creature that this is or rides.
    fn creature(&self) -> Option<&'static Creature> {
        let Appearance { mount, skin, .. } = self.appearance;
        if self.is_player {
            creatures::mounted(mount)
        } else {
            creatures::with_skin(skin)
        }
    }

    /// What it shows as a creature.
    fn mood(&self, now: GameTick) -> Mood {
        let wild = self.creature().filter(|_| !self.is_player);
        let is_wild = wild.is_some_and(|c| c.wild_with_skin(self.appearance.skin).is_some());
        let is_biting = is_wild && self.presentation.kind == kind::ATTACK;
        Mood {
            is_wild,
            lunge: if is_biting {
                creatures::lunge(self.presentation.elapsed(now.0))
            } else {
                [0.0; 2]
            },
        }
    }

    /// Ticks since death if a saucer comes for this actor.
    fn ticks_since_death(&self, now: GameTick) -> Option<u32> {
        let is_taken = self.is_player && self.life == Life::Dead;
        (is_taken && self.presentation.started_tick != 0).then(|| self.presentation.elapsed(now.0))
    }

    /// Where the actor died. The server lifts the body, so the ground is computed from the
    /// sample and its own tick.
    fn place_of_death(&self) -> [f32; 3] {
        let [x, y, z] = self.sample.pos;
        let ticks = self.presentation.elapsed(self.sample.tick);
        [x, y, timeline::ground_z(z, ticks)]
    }
}

/// Moves the bodies and legs of the creatures to where the actors are.
pub fn move_creatures(
    mut actors: Query<(&Actor, &mut Rig)>,
    terrain: Option<Res<RuntimeTerrain>>,
    water: Option<Res<WaterConfig>>,
    time: Res<Time>,
    tick: Res<GameTick>,
) {
    let land = Land {
        ground: &|[x, y]| {
            let height = terrain.as_ref()?.interpolate_height(x.into(), y.into())?;
            Some(height as f32 * HEIGHT_SCALE)
        },
        water: water.map_or(f32::MIN, |water| water.water_z),
    };
    for (actor, mut rig) in &mut actors {
        match actor.creature() {
            Some(creature) => {
                rig.mood = actor.mood(*tick);
                rig.follow(creature, actor.pos, actor.yaw, time.delta_secs(), &land);
            }
            None if rig.pose().is_some() => *rig = Rig::default(),
            None => {}
        }
    }
}

/// Queue sprites, creatures, health bars and saucers for all actors.
pub fn show_actors(
    actors: Query<(&Actor, &Rig, Has<LocalPlayer>)>,
    tick: Res<GameTick>,
    ui: Option<Res<UiState>>,
    skins: Res<sheets::ActorSkins>,
    sprites: Res<SpriteRegistry>,
    mut queue: ResMut<SpriteQueue>,
    mut effects: ResMut<Effects>,
) {
    effects.raptures.clear();
    let hides_player = ui.is_some_and(|ui| ui.clean_view);
    for (actor, rig, is_local) in &actors {
        let mut dissolve = 0;
        let ticks_since_death = actor.ticks_since_death(*tick);
        if let Some(ticks_since_death) = ticks_since_death {
            let state = timeline::eval(ticks_since_death);
            if state.ufo_visible {
                effects.raptures.push(Rapture {
                    ground: actor.place_of_death(),
                    ticks_since_death,
                    seed: actor.presentation.started_tick,
                });
            }
            if !state.body_visible {
                continue;
            }
            dissolve = (state.dissolve * 255.0 + 0.5) as u8;
        }
        if actor.presentation.kind == 0 || is_local && hides_player {
            continue;
        }
        let creature = rig.pose().cloned();
        if creature.is_some() && !actor.is_player {
            queue.push(SpriteRenderEntry {
                pos: actor.pos,
                yaw: actor.yaw,
                is_character: true,
                npc: true,
                creature,
                ..default()
            });
            continue;
        }
        let look = skins.0.look(&actor.appearance, actor.presentation.kind);
        let sprite_name = look.map_or(sheets::MARKER.to_string(), |look| look.sheet.name());
        let Some(atlas) = sprites.loaded.get(&sprite_name) else {
            continue;
        };
        let anim = look.map_or(0, |l| l.animation(actor.presentation.locomotion));
        let anim = anim.min(atlas.anims.len() - 1);
        let elapsed = actor.presentation.elapsed(tick.0);
        let frame = look.map_or(0, |l| l.playback.frame(elapsed, atlas.anims[anim] as u32));
        let has_bar = actor.max_hp > 0 && ticks_since_death.is_none();
        queue.push(SpriteRenderEntry {
            sprite_name,
            pos: actor.pos,
            yaw: actor.yaw,
            anim,
            frame: frame as usize,
            is_character: true,
            is_block: false,
            local_body: is_local && ticks_since_death.is_none(),
            npc: !actor.is_player,
            dissolve,
            health: has_bar.then_some([actor.hp, actor.max_hp]),
            creature,
        });
    }
}

/// Beyond this height the camera jumps instead of gliding.
const CAMERA_JUMP: f32 = 5.0;

/// Put the camera on the local player. Its height follows smoothly, and stays on the ground
/// while the saucer lifts the body.
pub fn follow_local_player(
    player: Option<Single<&Actor, With<LocalPlayer>>>,
    tick: Res<GameTick>,
    time: Res<Time>,
    mut camera: ResMut<GameCamera>,
    mut height: Local<Option<f32>>,
) {
    let Some(player) = player else {
        *height = None;
        return;
    };
    let [x, y, mut z] = player.pos;
    if player.ticks_since_death(*tick).is_some() {
        z = player.place_of_death()[2];
    }
    let from = height.unwrap_or(z);
    let z = if (z - from).abs() > CAMERA_JUMP {
        z
    } else {
        // Half of the way in each sixtieth of a second.
        z + (from - z) * 0.5_f32.powf(time.delta_secs() * 60.0)
    };
    *height = Some(z);
    camera.pos = [x, y, z];
}

pub struct ActorsPlugin;

fn schedule_camera_follow(app: &mut App) {
    app.add_systems(
        Update,
        follow_local_player
            .after(SessionSet)
            .before(camera_update_system)
            .run_if(in_state(GameState::Playing)),
    );
}

impl Plugin for ActorsPlugin {
    fn build(&self, app: &mut App) {
        schedule_camera_follow(app);
        app.init_resource::<GameTick>()
            .init_resource::<Effects>()
            .init_resource::<PlacedMeshes>()
            .init_resource::<items::WorldItems>()
            .init_resource::<items::HeldPreview>()
            .init_resource::<shots::Shots>()
            .init_resource::<shots::Decals>()
            .init_resource::<sheets::ActorSkins>()
            .init_resource::<sheets::Pieces>()
            .add_systems(Startup, sheets::load)
            .add_systems(Update, shots::paint_decals)
            .add_systems(
                PostUpdate,
                (
                    (move_creatures, sheets::compose),
                    (show_actors, items::show_items, shots::show_shots)
                        .in_set(CharacterSet::SpritePush),
                )
                    .chain()
                    .before(RenderSet::Pipeline)
                    .run_if(in_state(GameState::Playing)),
            );
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use asciicker_sim::appearance::Locomotion;
    use asciicker_sim::skins::Skins;

    use super::*;
    use crate::render::config::RenderConfig;
    use crate::render::sprite_atlas::SpriteAtlas;

    const DEATH: u32 = 1000;

    fn world() -> World {
        let mut world = World::new();
        let mut sprites = SpriteRegistry::default();
        for name in ["plydie-0000", "player-0000", sheets::MARKER] {
            let mut atlas = SpriteAtlas::marker();
            atlas.layout.anims = vec![5];
            sprites.loaded.insert(name.to_string(), atlas);
        }
        world.insert_resource(sprites);
        world.init_resource::<sheets::ActorSkins>();
        world.init_resource::<GameTick>();
        world.init_resource::<SpriteQueue>();
        world.init_resource::<Effects>();
        world.init_resource::<GameCamera>();
        world.init_resource::<RenderConfig>();
        world.init_resource::<Time>();
        world
    }

    fn actor(presentation_kind: u16) -> Actor {
        let mut appearance = Appearance::default();
        appearance.apply_profile(Skins::built_in().requested(""));
        Actor {
            appearance,
            presentation: Presentation {
                kind: presentation_kind,
                started_tick: DEATH,
                locomotion: Locomotion::Idle,
            },
            life: Life::Alive,
            is_player: true,
            hp: 40,
            max_hp: 100,
            ..default()
        }
    }

    fn show(world: &mut World, tick: u32) -> Vec<SpriteRenderEntry> {
        world.resource_mut::<GameTick>().0 = tick;
        world.run_system_cached(show_actors).unwrap();
        world.resource_mut::<SpriteQueue>().drain().collect()
    }

    #[test]
    fn actors_are_independent() {
        let mut world = world();
        world.spawn(actor(kind::IDLE_WALK));
        let mut strange = actor(kind::IDLE_WALK);
        strange.appearance.skin = 7;
        strange.max_hp = 0;
        world.spawn(strange);
        // Nothing to be seen yet.
        world.spawn(actor(0));
        let entries = show(&mut world, DEATH + 7);
        let shown: Vec<_> = entries
            .iter()
            .map(|e| (e.sprite_name.as_str(), e.frame, e.health))
            .collect();
        assert_eq!(
            shown,
            [
                ("player-0000", 2, Some([40, 100])),
                (sheets::MARKER, 0, None)
            ]
        );
    }

    #[test]
    fn the_saucer_takes_players_only() {
        let mut world = world();
        let dead = Actor {
            life: Life::Dead,
            ..actor(kind::DEATH)
        };
        world.spawn(Actor {
            is_player: false,
            ..dead.clone()
        });
        assert_eq!(show(&mut world, DEATH + 150).len(), 1);
        assert!(world.resource::<Effects>().raptures.is_empty());

        world.spawn(dead);
        let entries = show(&mut world, DEATH + 113);
        assert_eq!(world.resource::<Effects>().raptures.len(), 1);
        assert_eq!(entries[1].health, None);
        assert!(entries[1].dissolve > 200, "{}", entries[1].dissolve);
        assert_eq!(show(&mut world, DEATH + 114).len(), 1, "the body is gone");
    }

    #[test]
    fn the_camera_stays_on_the_ground_during_the_rapture() {
        let mut world = world();
        let follow = world.register_system(follow_local_player);
        let player = world.spawn((actor(kind::IDLE_WALK), LocalPlayer)).id();
        let mut camera_height = |z: f32, tick: u32, life: Life| {
            let mut actor = world.get_mut::<Actor>(player).unwrap();
            actor.pos[2] = z;
            // The sample can be older than the newest tick.
            actor.sample = Sample {
                pos: [0.0, 0.0, timeline::body_z(100.0, tick - DEATH - 2)],
                tick: tick - 2,
            };
            actor.life = life;
            world.resource_mut::<GameTick>().0 = tick;
            let mut time = world.resource_mut::<Time>();
            time.advance_by(Duration::from_micros(16_667));
            world.run_system(follow).unwrap();
            world.resource::<GameCamera>().pos[2]
        };
        assert_eq!(camera_height(100.0, DEATH + 2, Life::Alive), 100.0);
        assert!((camera_height(104.0, DEATH + 3, Life::Alive) - 102.0).abs() < 0.01);
        assert_eq!(camera_height(200.0, DEATH + 4, Life::Alive), 200.0);
        for tick in 60..180 {
            let height = camera_height(170.0, DEATH + tick, Life::Dead);
            assert!((height - 100.0).abs() < 0.01, "{height} at {tick}");
        }
    }

    #[test]
    fn moving_and_turning_in_one_frame_does_not_snap_the_camera() {
        use crate::render::camera::camera_update_system;
        fn session_step(
            mut player: Single<&mut Actor, With<LocalPlayer>>,
            mut camera: ResMut<GameCamera>,
        ) {
            player.pos[0] += 0.25;
            camera.yaw += 1.0;
        }

        fn fixture() -> App {
            let mut app = App::new();
            app.add_plugins((MinimalPlugins, bevy::state::app::StatesPlugin))
                .init_state::<GameState>()
                .insert_state(GameState::Playing)
                .init_resource::<GameTick>()
                .init_resource::<Time>()
                .init_resource::<GameCamera>()
                .init_resource::<RenderConfig>()
                .add_systems(Update, session_step.in_set(SessionSet))
                .add_systems(Update, camera_update_system.after(SessionSet));
            app.world_mut().spawn((actor(kind::IDLE_WALK), LocalPlayer));
            app
        }

        // Reproduce the old ordering with the real systems: camera update in Update,
        // followed by player follow and the second projection update in PostUpdate.
        let mut old = fixture();
        old.add_systems(
            PostUpdate,
            (follow_local_player, camera_update_system).chain(),
        );
        old.update();
        old.update();
        assert!(old.world().resource::<GameCamera>().snap_to_cells);

        let mut app = fixture();
        schedule_camera_follow(&mut app);
        app.update();
        app.update();
        let camera = app.world().resource::<GameCamera>();
        assert!(
            !camera.snap_to_cells,
            "turning while moving must retain unsnapped projection"
        );
        assert_eq!(camera.previous.unwrap().0, camera.pos);
    }
}
