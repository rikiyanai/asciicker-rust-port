//! From the player to the server, and what input has to know for that.

use std::cmp::Ordering;
use std::time::Duration;

use asciicker_sim::catalog::{self, slot};
use asciicker_sim::client::{ClientSession, Control};
use asciicker_sim::creatures;
use asciicker_sim::movement::Block;
use asciicker_sim::protocol::{ItemChange, NOBODY, item_state, mount, snapshot_state};
use asciicker_sim::server::{PICKUP_RADIUS, blocks, is_in_reach};
use bevy::prelude::*;

use super::Game;
use crate::actors::items::HeldPreview;
use crate::asset_loader::constants::HEIGHT_SCALE;
use crate::input::{Action, Intent, Pickup, Situation};
use crate::render::camera::GameCamera;
use crate::render::config::RenderConfig;
use crate::render::effects::project_to_cell;
use crate::ui;
use crate::ui::data::{PickupItem, PickupItems};
use crate::ui::pickup::PickupStrip;
use crate::ui::talk::SayText;

/// Raw height by which blocks can be placed too high or too low.
const MOST_LIFT: f32 = 16.0 * HEIGHT_SCALE as f32;

/// How long the server may take to answer. Asking twice would put a block away again.
const HAND_TIMEOUT: Duration = Duration::from_secs(1);

/// Puts blocks into the hand that the player takes, and after placing one the next of its kind.
/// In C++ players do that in the inventory each time.
#[derive(Default)]
pub(super) struct Hand {
    wish: Option<Wish>,
    /// The block that the server was last asked to put into the hand, and when.
    asked: Option<(u16, Duration)>,
}

enum Wish {
    /// This block, once the player has it.
    Taken(u16),
    /// Another block like this one, once it is placed.
    Next { placed: u16, definition: u16 },
}

impl Hand {
    fn hold(&mut self, client: &mut ClientSession, item: u16, now: Duration) {
        let is_asked = |(asked, at)| asked == item && now.saturating_sub(at) < HAND_TIMEOUT;
        if !self.asked.is_some_and(is_asked) {
            self.asked = Some((item, now));
            client.use_item(item);
        }
    }

    fn fill(&mut self, client: &mut ClientSession, now: Duration) {
        let held = held_block(client).map(|(item, _)| item.item_id);
        let wanted = match self.wish {
            None => return,
            Some(Wish::Next { placed, .. }) if held == Some(placed) => return,
            _ if held.is_some() => None,
            Some(Wish::Taken(item)) => {
                if !client.owned_items().any(|owned| owned.item_id == item) {
                    return;
                }
                Some(item)
            }
            Some(Wish::Next { placed, definition }) => client
                .owned_items()
                .find(|item| item.definition == definition && item.item_id != placed)
                .map(|item| item.item_id),
        };
        self.wish = None;
        if let Some(item) = wanted {
            self.hold(client, item, now);
        }
    }
}

pub(super) fn send(
    mut game: ResMut<Game>,
    mut intent: ResMut<Intent>,
    mut actions: MessageReader<Action>,
    mut texts: MessageReader<SayText>,
    mut ui: ResMut<ui::UiState>,
    time: Res<Time<Real>>,
) {
    let Some(running) = &mut game.0 else {
        actions.clear();
        texts.clear();
        return;
    };
    let client = &mut running.client;
    for action in actions.read() {
        let focused = |client: &ClientSession| {
            let rows = client.owned_items().count();
            let row = ui.inventory_focus.min(rows.saturating_sub(1));
            client.owned_items().nth(row).map(|item| item.item_id)
        };
        match *action {
            Action::Attack => client.attack(),
            Action::PickUp(item) => {
                client.pick_up(item);
                let definition = client.world().item(item).map(|item| item.definition);
                if definition
                    .and_then(catalog::item)
                    .is_some_and(|kind| kind.block.is_some())
                {
                    running.hand.wish = Some(Wish::Taken(item));
                }
            }
            Action::SelectRow(row) => ui.inventory_focus = row,
            Action::MoveFocus(rows) => {
                let last = client.owned_items().count().saturating_sub(1);
                let focus = ui.inventory_focus.saturating_add_signed(rows as isize);
                ui.inventory_focus = focus.min(last);
            }
            Action::UseFocused => {
                running.hand.wish = None;
                if let Some(item) = focused(client) {
                    client.use_item(item);
                }
            }
            Action::DropFocused => {
                running.hand.wish = None;
                if let Some(item) = focused(client) {
                    client.drop_item(item);
                }
            }
            // Only what is held can be placed.
            Action::PlaceFocused => {
                if let Some(item) = focused(client).filter(|item| is_block(client, *item)) {
                    client.use_item(item);
                }
            }
            Action::PlaceHeld => {
                let held = held_block(client).map(|(item, _)| (item.item_id, item.definition));
                let carried = carried_blocks(client).next();
                if let Some((placed, definition)) = held {
                    client.place_item(placed, running.lift);
                    running.hand.wish = Some(Wish::Next { placed, definition });
                } else if let Some(item) = carried {
                    running.hand.hold(client, item, time.elapsed());
                }
            }
            Action::PlacementHeight(steps) => {
                let lift = running.lift + (steps * HEIGHT_SCALE as i32) as f32;
                running.lift = lift.clamp(-MOST_LIFT, MOST_LIFT);
            }
            Action::NextSkin => client.next_skin(),
            _ => {}
        }
    }
    running.hand.fill(client, time.elapsed());
    for SayText(text) in texts.read() {
        client.say(text);
    }
    if running.requires_skis
        && !client
            .owned_items()
            .any(|i| i.definition == catalog::item_id::SKIS)
    {
        intent.ski = false;
    }
    let jump = intent.take_jump();
    if jump {
        running.jumped = Some(time.elapsed());
    }
    client.control(Control {
        force: intent.force,
        yaw: intent.yaw,
        jump,
        fly: intent.fly,
        ski: intent.ski,
    });
}

fn is_block(client: &ClientSession, item_id: u16) -> bool {
    client
        .owned_items()
        .find(|item| item.item_id == item_id)
        .and_then(|item| catalog::item(item.definition))
        .is_some_and(|kind| kind.block.is_some())
}

/// The blocks that the player has.
fn carried_blocks(client: &ClientSession) -> impl Iterator<Item = u16> {
    let is_block = |item: &&ItemChange| {
        catalog::item(item.definition).is_some_and(|kind| kind.block.is_some())
    };
    let items = client.owned_items().filter(is_block);
    items.map(|item| item.item_id)
}

/// All blocks that stand somewhere.
pub(super) fn placed_blocks(client: &ClientSession) -> impl Iterator<Item = Block> {
    let items = client.world().items();
    items
        .filter(|item| item.owner == NOBODY)
        .filter_map(blocks::told)
}

/// The block in the hand of the player.
pub(super) fn held_block(client: &ClientSession) -> Option<(&ItemChange, &'static catalog::Block)> {
    client
        .owned_items()
        .filter(|item| item.equip_slot == slot::HELD)
        .find_map(|item| Some((item, catalog::item(item.definition)?.block.as_ref()?)))
}

pub(super) fn describe_situation(
    game: Res<Game>,
    camera: Res<GameCamera>,
    config: Res<RenderConfig>,
    strip: Res<PickupStrip>,
    preview: Res<HeldPreview>,
    mut pickups: ResMut<PickupItems>,
    mut situation: ResMut<Situation>,
) {
    let mut near = Vec::new();
    *situation = Situation::default();
    if let Some(client) = game.client()
        && let Some(me) = client.me()
    {
        let size = [config.ascii_width, config.ascii_height].map(|v| v as i32);
        let is_on_screen = |pos| {
            project_to_cell(&camera, pos).is_some_and(|[column, row, _]| {
                (0..size[0]).contains(&column) && (0..size[1]).contains(&row)
            })
        };
        let distance_squared = |pos: [f32; 3]| {
            let [dx, dy] = [0, 1].map(|i| pos[i] - me.state.pos[i]);
            dx * dx + dy * dy
        };
        near = client
            .world()
            .free_items()
            .filter(|(_, pos)| is_on_screen(*pos))
            .filter_map(|(item, pos)| {
                Some((distance_squared(pos), item, catalog::item(item.definition)?))
            })
            .filter(|(distance, item, _)| {
                *distance <= PICKUP_RADIUS * PICKUP_RADIUS
                    || blocks::told(item)
                        .is_some_and(|block| blocks::is_in_reach(&block, me.state.pos))
            })
            .collect();
        // What stands comes last, so that `1` goes on taking from a pile, and the top of a stack
        // before what is below.
        near.sort_by(|(a, a_item, _), (b, b_item, _)| {
            let stands = |item| blocks::told(item).is_some();
            let below = || match stands(a_item) {
                true => b_item.pos[2].total_cmp(&a_item.pos[2]),
                false => Ordering::Equal,
            };
            let by_kind = stands(a_item).cmp(&stands(b_item));
            by_kind.then(a.total_cmp(b)).then_with(below)
        });
        // Of equal blocks that lie around, and of those that stand, the nearest is enough. Six from
        // a pile would hide a third of the picture.
        let mut seen = Vec::new();
        near.retain(|(_, item, kind)| {
            let sort = (kind.id, blocks::told(item).is_some());
            let is_seen = kind.block.is_some() && seen.contains(&sort);
            seen.push(sort);
            !is_seen
        });

        let mut worn = client.owned_items();
        let weapon = worn.find(|item| item.equip_slot == slot::WEAPON);
        let swung = weapon.and_then(|item| catalog::item(item.definition));
        let surroundings = game.surroundings();
        let target_in_reach = client.world().actors().any(|actor| {
            let state = &actor.state;
            actor.id != me.id
                && !client.world().is_tame(actor.id)
                && state.state_flags & snapshot_state::ALIVE != 0
                && surroundings.is_some_and(|map| {
                    let blocks = placed_blocks(client);
                    let look = client.world().appearance(actor.id);
                    let wild = look.and_then(|look| {
                        creatures::with_skin(look.skin)?.wild_with_skin(look.skin)
                    });
                    is_in_reach(map, blocks, swung, me.state.pos, actor.id, wild, state.pos)
                })
        });
        *situation = Situation {
            ski_pickup: near
                .iter()
                .find(|(_, _, kind)| kind.id == catalog::item_id::SKIS)
                .map(|(_, item, _)| item.item_id),
            has_skis: !game.0.as_ref().is_some_and(|g| g.requires_skis)
                || client
                    .owned_items()
                    .any(|i| i.definition == catalog::item_id::SKIS),
            weapon: weapon.map(|item| item.item_id),
            target_in_reach,
            placeable: held_block(client).is_some(),
            carries_block: carried_blocks(client).next().is_some(),
            blocks: carried_blocks(client).count(),
            has_room: preview.0.is_some(),
            block_in_reach: near
                .iter()
                .find(|(_, _, kind)| kind.block.is_some())
                .map(|(_, item, _)| (item.item_id, blocks::told(item).is_some())),
            pickups: near
                .iter()
                .map(|(_, item, kind)| Pickup {
                    item: item.item_id,
                    // C++ picks up blocks that nobody has placed yet by itself. Creatures are only
                    // mounted on purpose, as riders may be unable to fight.
                    explicit_only: kind.id == catalog::item_id::SKIS
                        || kind.block.is_some()
                        || creatures::of_item(kind.id).is_some()
                        || item.state_flags & item_state::EXPLICIT_PICKUP_ONLY != 0,
                })
                .collect(),
            strip_len: strip.len(),
            rides: me.state.mount != mount::NONE,
            grounded_bee: me.state.mount == mount::BEE
                && me.state.state_flags & snapshot_state::GROUNDED != 0,
        };
    }
    let near = near.iter().map(|(_, item, kind)| PickupItem {
        id: item.item_id,
        is_placed: blocks::told(item).is_some(),
        sprite: kind.look(item.style).sprite.to_string(),
    });
    pickups.set_if_neq(PickupItems(near.collect()));
}
