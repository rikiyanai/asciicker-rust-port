//! Items: lying around, carried, worn, ridden and placed.

use super::blocks;
use super::player::{Phase, Player};
use super::{MAX_ITEMS, Server, distance_squared};
use crate::appearance::Entry;
use crate::catalog::{self, Item, ItemUse, slot as gear_slot};
use crate::creatures;
use crate::movement::{Block, HEIGHT_SCALE, Mount, item_height};
use crate::protocol::{
    ItemAction, ItemChange, NOBODY, NPC_ID_BASE, ServerMessage, item_action, item_change,
    item_state,
};

pub const PICKUP_RADIUS: f32 = 6.0;
/// Items a player can carry.
const CAPACITY: usize = 160;
/// The one who drops an item cannot pick it up at once.
pub(super) const REGRAB_TICKS: u32 = 60;
const HEAL: i16 = 30;

/// Ids of map items that have none.
const FIRST_ITEM_ID: u16 = 0x6200;

#[derive(Clone)]
pub struct WorldItem {
    pub id: u16,
    pub kind: &'static Item,
    pub style: u16,
    pub pos: [f32; 3],
    /// `None` if the item is in the world. Creatures without a rider have the item that stands for
    /// them.
    pub owner: Option<u16>,
    /// What it occupies on its owner, or 0. Untouched map items name their slot too.
    pub slot: u16,
    is_from_map: bool,
    pub is_placed: bool,
    /// Quarter turns of a placed block, and how many more hits it stands.
    turn: u8,
    durability: u16,
    /// Who dropped it and when.
    dropped: Option<(u16, u32)>,
    /// The creature that it stands for, by its place among the NPCs. It waits there while somebody
    /// rides it.
    creature: Option<usize>,
}

impl WorldItem {
    fn in_world(&self, pos: [f32; 3]) -> Self {
        Self {
            owner: None,
            slot: 0,
            is_placed: false,
            pos,
            ..self.clone()
        }
    }

    fn in_slot(&self, slot: u16) -> Self {
        Self {
            slot,
            ..self.clone()
        }
    }

    fn carried_by(&self, owner: u16, slot: u16) -> Self {
        Self {
            owner: Some(owner),
            slot,
            is_placed: false,
            ..self.clone()
        }
    }

    fn state_flags(&self) -> u16 {
        const PLACED: u16 =
            item_state::PLACED | item_state::COLLIDABLE | item_state::EXPLICIT_PICKUP_ONLY;
        [
            (self.owner.is_none(), item_state::WORLD),
            (
                self.kind.id == catalog::item_id::SKIS,
                item_state::EXPLICIT_PICKUP_ONLY,
            ),
            (self.slot != 0, item_state::EQUIPPED),
            (self.is_from_map, item_state::MAP_AUTHORED),
            (self.is_placed, PLACED | blocks::turn_flags(self.turn)),
        ]
        .into_iter()
        .filter_map(|(is_set, flags)| is_set.then_some(flags))
        .sum()
    }

    fn block(&self) -> Option<Block> {
        let kind = self.kind.block.as_ref().filter(|_| self.is_placed)?;
        Some(blocks::placed(kind, self.id, self.pos, self.turn))
    }
}

impl Server {
    pub(super) fn spawn_skis(&mut self, pos: [f32; 3], yaw: f32) {
        if self.items.len() >= MAX_ITEMS
            || self
                .items
                .iter()
                .any(|i| i.kind.id == catalog::item_id::SKIS)
        {
            return;
        }
        let Some(id) = (FIRST_ITEM_ID..NOBODY).find(|id| self.items.iter().all(|i| i.id != *id))
        else {
            return;
        };
        let (s, c) = yaw.to_radians().sin_cos();
        let x = pos[0] - 4.0 * c;
        let y = pos[1] - 4.0 * s;
        let z = self.ground(x, y, pos[2]);
        self.items.push(WorldItem {
            id,
            kind: catalog::item(catalog::item_id::SKIS).unwrap(),
            style: catalog::STYLE_DEFAULT,
            pos: [x, y, z],
            owner: None,
            slot: 0,
            is_from_map: true,
            is_placed: false,
            turn: 0,
            durability: 0,
            dropped: None,
            creature: None,
        });
    }

    pub(super) fn create_items(&mut self) {
        for (index, item) in self.map.items.clone().into_iter().enumerate() {
            let Some(kind) = catalog::item(item.definition).filter(|kind| kind.slot != 0) else {
                continue;
            };
            if self.items.len() == MAX_ITEMS {
                break;
            }
            let is_used = |id: u16| self.items.iter().any(|item| item.id == id);
            let mut id = u16::try_from(item.story_id)
                .ok()
                .filter(|&id| id != 0 && !is_used(id))
                .unwrap_or(FIRST_ITEM_ID.wrapping_add(index as u16));
            while is_used(id) {
                id = id.wrapping_add(1);
            }
            let [x, y, z] = item.pos;
            let terrain = self.ground(x, y, z);
            let item = WorldItem {
                id,
                kind,
                style: if item.style == 0 {
                    catalog::STYLE_DEFAULT
                } else {
                    item.style
                },
                pos: [x, y, item_height(&*self.surroundings, item.pos, terrain)],
                owner: None,
                slot: kind.slot,
                is_from_map: true,
                is_placed: false,
                turn: 0,
                durability: 0,
                dropped: None,
                creature: None,
            };
            self.items.push(item);
            self.free_if_creature(self.items.len() - 1);
        }
    }

    /// Adds the creatures that live on this map.
    pub(super) fn create_settled(&mut self) {
        for creature in self.settled.clone() {
            let Some(pos) = self.place_for(creature) else {
                continue;
            };
            if self.items.len() == MAX_ITEMS {
                return;
            }
            let is_used = |id: &u16| self.items.iter().any(|item| item.id == *id);
            let Some(id) = (FIRST_ITEM_ID..NOBODY).find(|id| !is_used(id)) else {
                return;
            };
            self.items.push(WorldItem {
                id,
                kind: catalog::item(creature.item.id).unwrap_or(&creature.item),
                style: catalog::STYLE_DEFAULT,
                pos,
                owner: None,
                slot: 0,
                is_from_map: false,
                is_placed: false,
                turn: 0,
                durability: 0,
                dropped: None,
                creature: None,
            });
            self.free_if_creature(self.items.len() - 1);
        }
    }

    /// A creature that lies in the world gets up. Without room for it, its item is gone.
    fn free_if_creature(&mut self, index: usize) {
        let item = &self.items[index];
        let Some(creature) = creatures::of_item(item.kind.id) else {
            return;
        };
        let Some(npc) = self.add_creature(creature, item.pos) else {
            self.items.remove(index);
            return;
        };
        let item = &mut self.items[index];
        item.creature = Some(npc);
        item.owner = Some(NPC_ID_BASE + npc as u16);
        item.slot = 0;
    }

    /// Where an item is that players can pick up.
    fn free_place(&self, item: &WorldItem) -> Option<[f32; 3]> {
        match item.creature {
            Some(index) => {
                let npc = self.npcs.get(index)?;
                (npc.is_active && npc.hunting.is_none()).then(|| npc.body.pos())
            }
            None => item.owner.is_none().then_some(item.pos),
        }
    }

    /// An item after somebody has let go of it, with the kind of the change. Creatures keep the
    /// item that stands for them.
    fn let_go(item: &WorldItem, pos: [f32; 3]) -> (WorldItem, u8) {
        let owner = item.creature.map(|index| NPC_ID_BASE + index as u16);
        let kind = match owner {
            Some(_) => item_change::OWNER_SET,
            None => item_change::DROP,
        };
        let item = WorldItem {
            owner,
            ..item.in_world(pos)
        };
        (item, kind)
    }

    /// The creature that somebody has let go of roams where they are.
    fn free_from(&mut self, slot: u16, item: &WorldItem) {
        let (Some(index), Some(player)) = (item.creature, self.player(slot)) else {
            return;
        };
        let state = &player.body.actor.state;
        let (pos, facing) = (state.pos, state.facing);
        self.free_creature(index, pos, facing);
    }

    pub(super) fn item_change(&self, item: &WorldItem, kind: u8) -> ItemChange {
        ItemChange {
            kind,
            item_id: item.id,
            owner: item.owner.unwrap_or(NOBODY),
            definition: item.kind.id,
            style: item.style,
            equip_slot: item.slot,
            state_flags: item.state_flags(),
            event_id: self.last_item_event + 1,
            tick: self.tick,
            pos: item.pos,
        }
    }

    /// Tells everybody that an item will be like `item`. False if there is no room for it.
    fn announce(&mut self, item: &WorldItem, kind: u8) -> bool {
        let change = ServerMessage::ItemChange(self.item_change(item, kind));
        let is_told = self.events.push(&change, None);
        if is_told {
            self.last_item_event += 1;
        }
        is_told
    }

    /// Changes an item only if everybody can be told.
    fn change(&mut self, index: usize, item: WorldItem, kind: u8) -> bool {
        let is_told = self.announce(&item, kind);
        if is_told {
            self.items[index] = item;
        }
        is_told
    }

    pub(super) fn act_on_item(&mut self, slot: u16, action: &ItemAction) {
        let Some(player) = self.player(slot).filter(|p| p.phase == Phase::Alive) else {
            return;
        };
        let player_z = player.body.pos()[2];
        if action.kind == item_action::PICKUP {
            return self.pick_up(slot, action.item_id);
        }
        let is_meant = |item: &WorldItem| {
            item.owner == Some(slot) && (action.item_id == NOBODY || action.item_id == item.id)
        };
        let Some(index) = self.items.iter().position(is_meant) else {
            return;
        };
        match action.kind {
            item_action::DROP => {
                self.drop_item(slot, index);
            }
            item_action::USE => self.use_item(slot, index),
            item_action::PLACE => {
                let lift = action.pos[2] - player_z;
                let most = 16.0 * HEIGHT_SCALE;
                let lift = if self.config.fly && lift.is_finite() {
                    lift.clamp(-most, most)
                } else {
                    0.0
                };
                self.place(slot, index, lift);
            }
            _ => {}
        }
    }

    fn pick_up(&mut self, slot: u16, id: u16) {
        let Some(player) = self.player(slot) else {
            return;
        };
        let pos = player.body.pos();
        let tick = self.tick;
        let mut standing = self.blocks.iter().flatten();
        let is_at_block = !self.surroundings.has_faults_of_cpp()
            && standing.any(|block| block.item_id == id && blocks::is_in_reach(block, pos));
        let is_near = |item: &WorldItem| {
            let is_regrabbed = item
                .dropped
                .is_some_and(|(by, at)| by == slot && tick - at < REGRAB_TICKS);
            let place = self.free_place(item);
            item.id == id
                && !is_regrabbed
                && place.is_some_and(|place| {
                    is_at_block || distance_squared(place, pos) <= PICKUP_RADIUS * PICKUP_RADIUS
                })
        };
        let Some(index) = self.items.iter().position(is_near) else {
            return;
        };
        match self.items[index].kind.usage {
            ItemUse::Weapon | ItemUse::Wearable | ItemUse::Mount => self.equip(slot, index),
            ItemUse::Consumable | ItemUse::Loot | ItemUse::Block => {
                if self.items_of(slot) < CAPACITY {
                    let item = self.items[index].carried_by(slot, 0);
                    if self.change(index, item, item_change::PICKUP) {
                        self.remove_block(id);
                    }
                }
            }
        }
    }

    fn use_item(&mut self, slot: u16, index: usize) {
        // J and the touch button switch modes. Never consume the pair as loot.
        if self.items[index].kind.id == catalog::item_id::SKIS {
            return;
        }
        let item = &self.items[index];
        match item.kind.usage {
            ItemUse::Weapon | ItemUse::Wearable if item.slot != 0 => {
                let gear = item.slot;
                if self.change(index, item.in_slot(0), item_change::EQUIP_CLEAR) {
                    let tick = self.tick;
                    if let Some(player) = self.player_mut(slot) {
                        player.body.look.take_off(gear);
                        player.body.refresh_after_gear(tick);
                    }
                }
            }
            ItemUse::Mount if item.slot != 0 => {
                self.drop_item(slot, index);
            }
            ItemUse::Weapon | ItemUse::Wearable | ItemUse::Mount => self.equip(slot, index),
            ItemUse::Block => {
                let (held, kind) = if item.slot == gear_slot::HELD {
                    (0, item_change::EQUIP_CLEAR)
                } else {
                    (gear_slot::HELD, item_change::EQUIP_SET)
                };
                self.change(index, item.in_slot(held), kind);
            }
            ItemUse::Consumable | ItemUse::Loot => {
                let heal = if item.kind.usage == ItemUse::Consumable {
                    HEAL
                } else {
                    0
                };
                if self.announce(&item.clone(), item_change::CONSUME) {
                    self.items.remove(index);
                    if let Some(player) = self.player_mut(slot) {
                        player.body.hp = (player.body.hp + heal).min(super::player::MAX_HP);
                    }
                }
            }
        }
    }

    /// Puts on gear or sits on a mount, from the world or the inventory, in place of what is there.
    fn equip(&mut self, slot: u16, index: usize) {
        let Some(player) = self.player(slot) else {
            return;
        };
        let look = &player.body.look;
        let pos = player.body.pos();
        let item = self.items[index].clone();
        let gear = item.kind.slot;
        let entry = Entry {
            style: item.style,
            instance: item.id,
            ..Entry::worn(item.kind)
        };
        let mount = catalog::mount(item.kind.mount);
        let mut changed = look.clone();
        changed.wear(entry);
        if let Some(mount) = mount {
            changed.set_mount(mount.id);
        }
        if !self.config.skins.is_complete(&changed) {
            return;
        }
        let worn = look.entry(gear).map(|entry| entry.instance);
        let worn = self
            .items
            .iter()
            .position(|other| other.owner == Some(slot) && Some(other.id) == worn);

        let is_full = item.owner != Some(slot) && self.items_of(slot) >= CAPACITY;
        if is_full && worn.is_none() {
            return;
        }
        if !self
            .events
            .has_room_for_items(1 + usize::from(worn.is_some()))
        {
            return;
        }
        if let Some(worn) = worn {
            let old = self.items[worn].clone();
            if is_full || old.creature.is_some() {
                let (mut free, kind) = Self::let_go(&old, pos);
                free.dropped = Some((slot, self.tick));
                self.change(worn, free, kind);
                self.free_from(slot, &old);
            } else {
                self.change(worn, old.in_slot(0), item_change::EQUIP_CLEAR);
            }
        }
        self.change(index, item.carried_by(slot, gear), item_change::EQUIP_SET);

        let creature = item.creature.map(|index| {
            let npc = &mut self.npcs[index];
            npc.is_active = false;
            let state = &npc.body.actor.state;
            (state.pos, state.facing)
        });
        let tick = self.tick;
        let Some(player) = self.player_mut(slot) else {
            return;
        };
        let body = &mut player.body;
        body.look.wear(entry);
        if let Some(mount) = mount {
            body.mount = Mount::from_wire(mount.state);
            body.look.set_mount(mount.id);
        }
        if let Some((pos, facing)) = creature {
            // It is too large to appear where its rider stands.
            body.teleport(pos);
            body.actor.state.contact = 1.0;
            body.actor.state.facing = facing;
        }
        body.refresh_after_gear(tick);
    }

    /// Lays an item at the feet of its owner.
    fn drop_item(&mut self, slot: u16, index: usize) -> bool {
        let tick = self.tick;
        let Some(player) = self.player(slot) else {
            return false;
        };
        let old = self.items[index].clone();
        let (mut item, kind) = Self::let_go(&old, player.body.pos());
        item.dropped = Some((slot, tick));
        let id = item.id;
        if !self.change(index, item, kind) {
            return false;
        }
        self.free_from(slot, &old);
        if let Some(player) = self.player_mut(slot) {
            let entries = &player.body.look.entries;
            if let Some(entry) = entries.iter().find(|entry| entry.instance == id) {
                let gear = entry.slot;
                player.body.look.take_off(gear);
                if gear == gear_slot::MOUNT {
                    dismount(player);
                    player.refresh_presentation(tick);
                }
            }
        }
        true
    }

    /// A dying player loses all items, but not some of them only.
    pub(super) fn drop_everything(&mut self, slot: u16) {
        if self.events.has_room_for_items(self.items_of(slot)) {
            for index in 0..self.items.len() {
                if self.items[index].owner == Some(slot) {
                    self.drop_item(slot, index);
                }
            }
        }
    }

    /// Lays down what somebody still has who leaves or starts anew, told or not.
    pub(super) fn release_items(&mut self, slot: u16) {
        let Some(player) = self.player(slot) else {
            return;
        };
        let pos = player.body.pos();
        for index in 0..self.items.len() {
            if self.items[index].owner == Some(slot) {
                let old = self.items[index].clone();
                let (item, kind) = Self::let_go(&old, pos);
                self.announce(&item, kind);
                self.items[index] = item;
                self.free_from(slot, &old);
            }
        }
        if let Some(player) = self.player_mut(slot) {
            player.body.look.entries.clear();
            dismount(player);
        }
    }

    fn items_of(&self, slot: u16) -> usize {
        let owned = |item: &&WorldItem| item.owner == Some(slot);
        self.items.iter().filter(owned).count()
    }

    /// Places the block in the player's hands ahead of the player, `lift` higher than it fits.
    fn place(&mut self, slot: u16, index: usize, lift: f32) {
        let item = &self.items[index];
        let (Some(kind), Some(player)) = (&item.kind.block, self.player(slot)) else {
            return;
        };
        if item.slot != gear_slot::HELD {
            return;
        }
        let placed: Vec<Block> = self.items.iter().filter_map(WorldItem::block).collect();
        let body = &player.body;
        let facing = body.actor.state.facing;
        let players = self.players_in_world().map(|(_, player)| &player.body);
        let npcs = self.npcs.iter().filter(|npc| npc.is_alive());
        let bodies = players.chain(npcs.map(|npc| &npc.body));
        let bodies: Vec<_> = bodies.map(|body| (body.pos(), body.mount)).collect();
        let site = blocks::Site {
            map: &*self.surroundings,
            blocks: &placed,
            bodies: &bodies,
        };
        let from = (body.pos(), body.mount);
        let Some(block) = blocks::find_place(&site, kind, item.id, from, facing, lift) else {
            return;
        };
        let item = WorldItem {
            is_from_map: false,
            is_placed: true,
            turn: block.turn,
            durability: kind.durability,
            ..item.in_world(block.pos)
        };
        if self.change(index, item, item_change::PLACE) {
            match self.blocks.iter_mut().find(|place| place.is_none()) {
                Some(gap) => *gap = Some(block),
                None => self.blocks.push(Some(block)),
            }
        }
    }

    /// Wears a placed block down by a hit. After the last one it lies at the feet of who broke it,
    /// for the next time. In C++ it is gone.
    pub(super) fn hit_block(&mut self, index: usize, feet: [f32; 3]) {
        let item = self.items[index].clone();
        if item.durability > 1 {
            self.items[index].durability -= 1;
            self.announce(&item, item_change::PLACE);
        } else if !self.surroundings.has_faults_of_cpp() {
            if self.change(index, item.in_world(feet), item_change::DROP) {
                self.remove_block(item.id);
            }
        } else if self.announce(&item, item_change::REMOVE) {
            self.items.remove(index);
            self.remove_block(item.id);
        }
    }

    fn remove_block(&mut self, id: u16) {
        for place in &mut self.blocks {
            if place.is_some_and(|block| block.item_id == id) {
                *place = None;
            }
        }
    }
}

fn dismount(player: &mut Player) {
    player.body.mount = Mount::None;
    player.body.look.set_mount(0);
}
