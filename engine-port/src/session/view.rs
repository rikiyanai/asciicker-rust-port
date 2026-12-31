//! From the server to the player: actors, items, interface and sounds.

use std::collections::HashMap;
use std::time::Duration;

use asciicker_sim::appearance::{self, Appearance, Life, Locomotion, Presentation};
use asciicker_sim::catalog::{self, slot};
use asciicker_sim::client::{self, ClientSession, News, Phase};
use asciicker_sim::movement::Mount;
use asciicker_sim::movement::spherical::{Sphere, SpherePose};
use asciicker_sim::protocol::{
    self, ItemChange, NOBODY, S3Pose, combat, life, locomotion, mount, snapshot_state,
};
use asciicker_sim::server::blocks;
use bevy::prelude::*;

use super::Game;
use super::control::{held_block, placed_blocks};
use crate::actors::items::{HeldPreview, WorldItem, WorldItems};
use crate::actors::shots::{Decal, Decals, Shots};
use crate::actors::{Actor, GameTick, LocalPlayer, Sample, sheets};
use crate::audio::ActorSound;
use crate::input::{self, Intent, Situation, UiAreas, UiTarget};
use crate::maps::CurrentMap;
use crate::render::camera::GameCamera;
use crate::render::spherical::Planet;
use crate::settings::Settings;
use crate::ui::cells::color;
use crate::ui::data::{
    ActorKind, ConnectionState, DamageNumber, DamageNumbers, LocalVitals, MapMarker, MapMarkers,
    OwnedItem, OwnedItems, RemoteActor, RemoteActors, Speech, SpeechFeed,
};
use crate::ui::pickup::PickupStrip;
use crate::ui::{UiCells, UiState};

/// Bubbles that hang over one speaker at a time.
const MOST_BUBBLES: usize = 3;
/// Nobody rises as fast on a slope, in raw heights per sixtieth of a second.
const JUMPING: f32 = 5.0;
/// The server has answered a jump by then.
const JUMP_ANSWER: Duration = Duration::from_millis(500);

/// Keeps one entity for everybody the server shows, and tells what can be heard of them.
pub(super) fn show_actors(
    mut commands: Commands,
    game: Res<Game>,
    mut tick: ResMut<GameTick>,
    mut entities: Local<HashMap<u16, Entity>>,
    mut actors: Query<&mut Actor>,
    mut sounds: MessageWriter<ActorSound>,
    time: Res<Time<Real>>,
) {
    let client = game.client();
    let now = client.map_or(0, |client| client.world().tick());
    // Players are thrown up as well. Of others the server does not tell why they rise.
    let jumped = game.0.as_ref().and_then(|running| running.jumped);
    let has_jumped = jumped.is_some_and(|jumped| time.elapsed() - jumped < JUMP_ANSWER);
    let is_news = now != tick.0;
    tick.0 = now;

    entities.retain(|&id, &mut entity| {
        let is_there = client.is_some_and(|client| client.world().actor(id).is_some());
        if !is_there {
            commands.entity(entity).despawn();
            sounds.write(ActorSound::Gone { id });
        }
        is_there
    });
    let Some(client) = client else {
        return;
    };
    for seen in client.world().actors() {
        let is_own = Some(seen.id) == client.id();
        if is_news {
            sounds.write(sound(seen, is_own, !is_own || has_jumped, now));
        }
        // The server tells how somebody looks before it tells where they are.
        let Some(look) = client.world().appearance(seen.id) else {
            continue;
        };
        let shown = actor(seen, look, client.world().is_player(seen.id), now);
        let known = entities.get(&seen.id);
        if let Some(mut actor) = known.and_then(|&entity| actors.get_mut(entity).ok()) {
            *actor = shown;
            continue;
        }
        let mut entity = commands.spawn(shown);
        if is_own {
            entity.insert(LocalPlayer);
        }
        entities.insert(seen.id, entity.id());
    }
}

fn sound(seen: &client::Actor, own: bool, may_jump: bool, tick: u32) -> ActorSound {
    let state = &seen.state;
    ActorSound::Seen {
        id: seen.id,
        own,
        alive: state.life == life::ALIVE,
        hp: state.hp,
        attacking: state.combat == combat::ATTACKING,
        moving: state.locomotion == locomotion::MOVING,
        jumping: may_jump
            && state.vel[2] > JUMPING
            && state.mount != mount::BEE
            && state.state_flags & snapshot_state::GROUNDED == 0,
        pos: state.pos,
        tick,
    }
}

fn actor(seen: &client::Actor, look: &protocol::Appearance, is_player: bool, tick: u32) -> Actor {
    let state = &seen.state;
    Actor {
        appearance: appearance(look),
        presentation: Presentation {
            kind: state.presentation_kind,
            started_tick: state.started_tick,
            locomotion: match state.locomotion {
                locomotion::IDLE => Locomotion::Idle,
                locomotion::MOVING => Locomotion::Moving,
                locomotion::AIRBORNE => Locomotion::Airborne,
                _ => Locomotion::None,
            },
        },
        life: match state.life {
            life::ALIVE => Life::Alive,
            life::DEAD => Life::Dead,
            _ => Life::None,
        },
        is_player,
        pos: seen.shown.pos,
        yaw: seen.shown.dir,
        hp: state.hp.into(),
        // Players see their own health at the edge of the screen and not that of others.
        max_hp: if is_player { 0 } else { state.max_hp.into() },
        sample: Sample {
            pos: state.pos,
            tick,
        },
    }
}

fn appearance(look: &protocol::Appearance) -> Appearance {
    Appearance {
        contract_version: look.version,
        profile: look.profile,
        skin: look.skin,
        mount: look.mount,
        variation: look.variation,
        rig: look.rig,
        revision: look.revision,
        source_kind: look.source,
        projection_kind: look.projection,
        subject_kind: look.subject,
        subject_key: Default::default(),
        entries: look
            .entries
            .iter()
            .map(|entry| appearance::Entry {
                slot: entry.slot,
                item: entry.item,
                style: entry.style,
                flags: entry.flags,
                instance: 0,
            })
            .collect(),
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn report_news(
    mut game: ResMut<Game>,
    time: Res<Time>,
    settings: Res<Settings>,
    mut intent: ResMut<Intent>,
    mut shots: ResMut<Shots>,
    mut decals: ResMut<Decals>,
    mut numbers: ResMut<DamageNumbers>,
    mut feed: ResMut<SpeechFeed>,
) {
    let Some(running) = &mut game.0 else {
        return;
    };
    let now = time.elapsed();
    for news in running.news.drain(..) {
        match news {
            News::Turned(yaw) => intent.yaw = yaw,
            News::PlayerJoined { name, .. } => info!("{name} joined"),
            News::PlayerLeft { name, .. } => info!("{name} left"),
            News::Said {
                name, text, pos, ..
            } => {
                info!("{name} : {}", String::from_utf8_lossy(&text));
                let speaker = name.into_bytes();
                let is_same = |speech: &Speech| speech.speaker == speaker;
                if feed.0.iter().filter(|speech| is_same(speech)).count() >= MOST_BUBBLES
                    && let Some(oldest) = feed.0.iter().position(is_same)
                {
                    feed.0.remove(oldest);
                }
                if let Some(pos) = pos {
                    feed.0.push(Speech {
                        speaker,
                        text,
                        pos,
                        said_at: now,
                    });
                }
            }
            News::Decal(decal) if settings.blood => {
                running.is_stained = true;
                decals.0.push(Decal {
                    pos: [decal.x, decal.y],
                    radius: decal.radius,
                    material: decal.material,
                });
            }
            News::Swing(swing) => shots.swing(
                swing.weapon,
                swing.pos,
                swing.target_pos,
                now.as_micros() as u64,
            ),
            News::Damage(damage, pos) => numbers.0.push(DamageNumber {
                amount: damage.amount.into(),
                pos,
                dealt_at: now,
            }),
            News::Snapshot { .. }
            | News::ItemChanged(_)
            | News::Decal(_)
            | News::Died { .. }
            | News::Respawned { .. }
            | News::CollisionDebug(_) => {}
        }
    }
}

/// The camera looks where the player looks. An open inventory pushes the scene to the right.
pub(super) fn turn_camera(
    game: Res<Game>,
    intent: Res<Intent>,
    ui: Res<UiState>,
    input: Res<input::state::UiState>,
    mut camera: ResMut<GameCamera>,
) {
    camera.yaw = intent.yaw;
    camera.scene_shift = [ui.scene_shift / 2, 0];
    camera.planet = game
        .client()
        .and_then(|client| planet(client, input.first_person, input.pitch));
}

/// Where the own character is on a spherical map.
fn planet(client: &ClientSession, first_person: bool, pitch: f32) -> Option<Planet> {
    let curvature = client.joined()?.curvature.as_ref()?;
    let sphere = Sphere::new(curvature.kappa, curvature.anchor)?;
    let me = client.me()?;
    let S3Pose { ground, east } = me.state.s3_pose?;
    // It is shown between the places of two snapshots.
    let [x, y, _] = me.shown.pos;
    let pose = SpherePose { ground, east }.carried_to(sphere.pose_at(x, y).ground);
    Some(Planet {
        sphere,
        pose,
        first_person,
        pitch,
    })
}

pub(super) fn show_items(
    game: Res<Game>,
    mut world_items: ResMut<WorldItems>,
    mut preview: ResMut<HeldPreview>,
    mut owned: ResMut<OwnedItems>,
) {
    world_items.0.clear();
    preview.0 = None;
    let Some(client) = game.client() else {
        owned.set_if_neq(OwnedItems::default());
        return;
    };
    let lying = client.world().items().filter(|item| item.owner == NOBODY);
    world_items.0.extend(lying.map(|item| WorldItem {
        id: item.item_id,
        definition: item.definition,
        style: item.style,
        pos: item.pos,
        is_placed: blocks::told(item).is_some(),
        turn: blocks::told(item).map_or(0, |block| block.turn),
    }));
    preview.0 = game
        .surroundings()
        .and_then(|surroundings| place_for_held_block(client, surroundings, game.lift()));
    owned.set_if_neq(OwnedItems(client.owned_items().map(owned_item).collect()));
}

fn owned_item(item: &ItemChange) -> OwnedItem {
    let definition = catalog::item(item.definition);
    OwnedItem {
        id: item.item_id,
        label: definition.map_or("UNMAPPED", |item| item.slug).to_string(),
        is_equipped: item.equip_slot != 0,
        is_mount: definition.is_some_and(|item| item.slot == slot::MOUNT),
        sprite: definition
            .map_or("", |kind| kind.look(item.style).sprite)
            .to_string(),
    }
}

/// Where the block in the hand of the player would stand, if it can.
fn place_for_held_block(
    client: &ClientSession,
    surroundings: &dyn asciicker_sim::movement::Surroundings,
    lift: f32,
) -> Option<WorldItem> {
    let me = client.me()?;
    let (item, block) = held_block(client)?;
    let world = client.world();
    let blocks: Vec<_> = placed_blocks(client).collect();
    let mount = |actor: &client::Actor| Mount::from_wire(actor.state.mount);
    let (feet, facing) = (me.state.pos, me.state.dir);
    // Dead creatures are not in the way, dead players are.
    let bodies = world
        .actors()
        .filter(|actor| actor.state.life == life::ALIVE || world.is_player(actor.id))
        .map(|actor| (actor.state.pos, mount(actor)));
    let bodies: Vec<_> = bodies.collect();
    let site = blocks::Site {
        map: surroundings,
        blocks: &blocks,
        bodies: &bodies,
    };
    let place = blocks::find_place(&site, block, item.item_id, (feet, mount(me)), facing, lift)?;
    Some(WorldItem {
        id: item.item_id,
        definition: item.definition,
        style: item.style,
        pos: place.pos,
        is_placed: false,
        turn: place.turn,
    })
}

/// Tells input, and by a label the player, where the block in the hand can be tapped to place it.
#[allow(clippy::too_many_arguments)]
pub(super) fn mark_preview(
    preview: Res<HeldPreview>,
    camera: Res<GameCamera>,
    situation: Res<Situation>,
    vitals: Res<LocalVitals>,
    strip: Res<PickupStrip>,
    ui: Res<UiState>,
    mut cells: ResMut<UiCells>,
    mut areas: ResMut<UiAreas>,
) {
    if !situation.placeable || ui.show_inventory || ui.is_talking {
        return;
    }
    let (pos, text) = match &preview.0 {
        Some(block) if ui.has_touch => (block.pos, "TAP TO PLACE"),
        Some(block) => (block.pos, "P:PLACE"),
        None => (vitals.pos, "NO ROOM FOR BLOCK"),
    };
    if let Some(([x, y], moved)) = camera.place(pos) {
        let width = text.len() as i32;
        let left = x - width / 2;
        let mut y = strip.row_beside(x, y, width);
        if let Some(([px, py], _)) = camera.place(vitals.pos) {
            if left <= px + 12 && left + width > px - 12 && (-5..=10).contains(&(y - py)) {
                let above = strip.row_beside(x, py + 12, width);
                y = if above + 2 <= cells.height() {
                    above
                } else {
                    py - 7
                };
            }
        }
        cells.moved(moved, |cells| {
            cells.label(left, y, text, color::YELLOW, color::BLACK);
        });
        if preview.0.is_some() {
            areas.add(UiTarget::HeldPreview, left, y, width, 2);
        }
    }
    if let Some([first, last]) = preview.tap_area(&camera, [cells.width(), cells.height()]) {
        let [width, height] = [0, 1].map(|i| last[i] - first[i] + 1);
        areas.add(UiTarget::HeldPreview, first[0], first[1], width, height);
    }
}

pub(super) fn show_vitals(
    game: Res<Game>,
    intent: Res<Intent>,
    skins: Res<sheets::ActorSkins>,
    mut vitals: ResMut<LocalVitals>,
    mut remotes: ResMut<RemoteActors>,
    mut connection: ResMut<ConnectionState>,
) {
    remotes.0.clear();
    *connection = ConnectionState::default();
    let Some(client) = game.client() else {
        return;
    };
    *connection = ConnectionState {
        is_online: *client.phase() == Phase::Playing,
        lag_ms: client.lag_ms(),
        max_players: client
            .joined()
            .map_or(0, |joined| joined.max_players.into()),
        is_reconnecting: matches!(client.phase(), Phase::Reconnecting(_)),
    };
    for actor in client.world().actors() {
        let state = &actor.state;
        let look = client.world().appearance(actor.id);
        let sprite = look
            .and_then(|look| {
                let look = skins.0.look(&appearance(look), state.presentation_kind)?;
                Some(look.sheet.name())
            })
            .unwrap_or_default();
        if Some(actor.id) == client.id() {
            *vitals = LocalVitals {
                name: client.name().into(),
                hp: state.hp.into(),
                max_hp: state.max_hp.into(),
                pos: actor.shown.pos,
                dir: actor.shown.dir,
                yaw: intent.yaw,
                sprite,
            };
            continue;
        }
        let kind = if client.world().is_player(actor.id) {
            ActorKind::Player
        } else if client.world().is_tame(actor.id) {
            ActorKind::Creature
        } else {
            ActorKind::Enemy
        };
        remotes.0.push(RemoteActor {
            kind,
            name: client.world().name(actor.id).unwrap_or_default().into(),
            pos: actor.shown.pos,
            is_alive: state.life == life::ALIVE,
            lag_ms: None,
            sprite,
        });
    }
}

pub(super) fn show_markers(map: Res<CurrentMap>, mut markers: ResMut<MapMarkers>) {
    *markers = map_markers(&map);
}

pub(crate) fn map_markers(map: &CurrentMap) -> MapMarkers {
    let markers = map.markers.iter().map(|marker| MapMarker {
        name: marker.name.clone().into(),
        label: marker.label.clone().into(),
        pos: marker.pos,
        fg: marker.fg,
        glyph: marker.glyph,
        kind: marker.kind,
    });
    MapMarkers(markers.collect())
}
