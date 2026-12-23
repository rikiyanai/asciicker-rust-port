//! Messages from the server to the client.

use super::wire::{Reader, Writer, wrong_size};
use super::{DecodeError, MAX_TALK, Snapshot, WireLayout};

const HASH_SIZE: usize = 65;
const CONTENT_PACK_SIZE: usize = 129;
const PLAYER_NAME_SIZE: usize = 32;
const SUBJECT_KEY_SIZE: usize = 32;
const PLAYER_JOINED_SIZE: usize = 61;
const APPEARANCE_SIZE: usize = 120;
const APPEARANCE_ENTRIES: usize = 8;
const ITEM_CHANGE_SIZE: usize = 34;
const DECAL_SIZE: usize = 24;
const SWING_SIZE: usize = 35;
const LAG_ANSWER_SIZE: usize = 76;
const COLLISION_DEBUG_SIZE: usize = 577;
pub const COLLISION_SAMPLES_PER_MESSAGE: usize = 8;

#[derive(Debug, Clone, PartialEq)]
pub enum ServerMessage {
    /// `n`
    Joined(Box<Joined>),
    /// `g`; the reason is a [`super::RefuseReason`].
    Refused { reason: u8, version: u16 },
    /// `j`; it empties the slot, so appearance and items come after it.
    PlayerJoined(PlayerJoined),
    /// `e`
    PlayerLeft(u16),
    /// `a`
    Appearance(Appearance),
    /// `b` and `q`
    Snapshot(Snapshot),
    /// `i`
    ItemChange(ItemChange),
    /// `v`
    Decal(Decal),
    /// `h`
    Swing(Swing),
    /// `d`
    Damage(Damage),
    /// `k`
    Death { dead: u16, killer: u16 },
    /// `r`
    Respawn { player: u16, pos: [f32; 3] },
    /// `t`; the speaker does not get it. The text is CP437.
    Talk { player: u16, text: Vec<u8> },
    /// `l`
    LagAnswer(LagAnswer),
    /// `c`
    CollisionDebug(Box<CollisionDebug>),
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Joined {
    pub max_players: u8,
    pub id: u16,
    pub world_seed: u32,
    pub version: u16,
    pub bundle_hash: String,
    pub ids_lock_hash: String,
    pub glyph_manifest_hash: String,
    pub content_pack_id: String,
    pub lut_hash: String,
    pub page_atlas_chain_hash: String,
    /// `numabe` servers send it.
    pub curvature: Option<Curvature>,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Curvature {
    pub present: bool,
    /// 0 flat, 1 spherical, 2 hyperbolic.
    pub kind: u8,
    pub kappa: f32,
    pub anchor: [f32; 3],
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct PlayerJoined {
    pub id: u16,
    pub life: u8,
    pub mount: u8,
    pub locomotion: u8,
    pub combat: u8,
    pub pos: [f32; 3],
    pub dir: f32,
    pub presentation_kind: u16,
    pub started_tick: u32,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Appearance {
    /// One of [`super::appearance_type`].
    pub entity_type: u8,
    pub entity_id: u16,
    pub revision: u32,
    pub version: u16,
    pub profile: u16,
    pub skin: u16,
    pub mount: u16,
    pub variation: u16,
    pub rig: u16,
    pub source: u8,
    pub projection: u8,
    pub subject: u8,
    pub subject_key: String,
    /// At most 8.
    pub entries: Vec<AppearanceEntry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AppearanceEntry {
    pub slot: u16,
    pub item: u16,
    pub style: u16,
    pub flags: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ItemChange {
    /// One of [`super::item_change`].
    pub kind: u8,
    pub item_id: u16,
    pub owner: u16,
    pub definition: u16,
    pub style: u16,
    pub equip_slot: u16,
    /// Bits of [`super::item_state`].
    pub state_flags: u16,
    pub event_id: u32,
    pub tick: u32,
    pub pos: [f32; 3],
}

/// Paint on the terrain, such as blood.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Decal {
    pub material: u8,
    pub event_id: u32,
    pub tick: u32,
    pub x: f32,
    pub y: f32,
    pub radius: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Swing {
    pub attacker: u16,
    pub target: u16,
    pub weapon: u16,
    pub pos: [f32; 3],
    pub dir: f32,
    pub target_pos: [f32; 3],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Damage {
    pub amount: u8,
    pub target: u16,
    pub attacker: u16,
    pub new_hp: i16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LagAnswer {
    pub stamp: [u8; 3],
    pub trace_seq: u32,
    pub client_send_us: u32,
    pub server_rx_us: u32,
    pub server_enqueue_us: u32,
    pub server_flush_start_us: u32,
    pub server_flush_finish_us: u32,
    pub server_rx_epoch_us: u64,
    pub server_enqueue_epoch_us: u64,
    pub server_flush_start_epoch_us: u64,
    pub server_flush_finish_epoch_us: u64,
    pub previous_trace_seq: u32,
    pub previous_flush_finish_us: u32,
    pub previous_flush_finish_epoch_us: u64,
}

/// Part of the shapes a player touches; servers send it only when debugging.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CollisionDebug {
    pub total_count: u16,
    pub player: u16,
    pub tick: u32,
    pub chunk_index: u8,
    pub chunk_count: u8,
    pub support_source: u8,
    pub push_source: u8,
    pub support_item: u16,
    pub player_pos: [f32; 3],
    pub support_z: f32,
    /// At most [`COLLISION_SAMPLES_PER_MESSAGE`].
    pub samples: Vec<CollisionSample>,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CollisionSample {
    pub source: u8,
    /// 1 support top, 2 support only, 4 side hit.
    pub flags: u8,
    pub item_id: u16,
    pub entity_id: u64,
    pub instance_id: u64,
    pub mesh_id: u64,
    pub face: u32,
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub normal: [f32; 3],
}

impl ServerMessage {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Self::Joined(joined) => joined.encode(),
            Self::Refused { reason, version } => {
                let mut out = Writer::new(b'g', 4);
                out.u8(*reason).u16(*version);
                out.finish()
            }
            Self::PlayerJoined(player) => {
                let mut out = Writer::new(b'j', PLAYER_JOINED_SIZE);
                out.u8(player.life)
                    .u8(player.mount)
                    .u8(player.locomotion)
                    .u8(player.combat)
                    .f32s(&player.pos)
                    .f32(player.dir)
                    .u16(player.id)
                    .u16(player.presentation_kind)
                    .u32(player.started_tick)
                    .text(&player.name, PLAYER_NAME_SIZE);
                out.finish()
            }
            Self::PlayerLeft(id) => {
                let mut out = Writer::new(b'e', 4);
                out.u8(0).u16(*id);
                out.finish()
            }
            Self::Appearance(appearance) => appearance.encode(),
            Self::Snapshot(snapshot) => snapshot.encode(),
            Self::ItemChange(item) => {
                let mut out = Writer::new(b'i', ITEM_CHANGE_SIZE);
                out.u8(item.kind)
                    .u16(item.item_id)
                    .u16(item.owner)
                    .u16(item.definition)
                    .u16(item.style)
                    .u16(item.equip_slot)
                    .u16(item.state_flags)
                    .u32(item.event_id)
                    .u32(item.tick)
                    .f32s(&item.pos);
                out.finish()
            }
            Self::Decal(decal) => {
                let mut out = Writer::new(b'v', DECAL_SIZE);
                out.u8(decal.material)
                    .u16(0)
                    .u32(decal.event_id)
                    .u32(decal.tick)
                    .f32(decal.x)
                    .f32(decal.y)
                    .f32(decal.radius);
                out.finish()
            }
            Self::Swing(swing) => {
                let mut out = Writer::new(b'h', SWING_SIZE);
                out.u16(swing.attacker)
                    .u16(swing.target)
                    .u16(swing.weapon)
                    .f32s(&swing.pos)
                    .f32(swing.dir)
                    .f32s(&swing.target_pos);
                out.finish()
            }
            Self::Damage(damage) => {
                let mut out = Writer::new(b'd', 8);
                out.u8(damage.amount)
                    .u16(damage.target)
                    .u16(damage.attacker)
                    .i16(damage.new_hp);
                out.finish()
            }
            Self::Death { dead, killer } => {
                let mut out = Writer::new(b'k', 6);
                out.u8(0).u16(*dead).u16(*killer);
                out.finish()
            }
            Self::Respawn { player, pos } => {
                let mut out = Writer::new(b'r', 16);
                out.u8(0).u16(*player).f32s(pos);
                out.finish()
            }
            Self::Talk { player, text } => {
                let text = &text[..text.len().min(MAX_TALK)];
                let mut out = Writer::new(b't', 4 + text.len());
                out.u8(text.len() as u8).u16(*player).bytes(text);
                out.finish()
            }
            Self::LagAnswer(answer) => answer.encode(),
            Self::CollisionDebug(debug) => debug.encode(),
        }
    }

    /// Understands both wire layouts; they differ in size.
    pub fn decode(message: &[u8]) -> Result<Self, DecodeError> {
        let sized = |size| Reader::sized(message, size);
        Ok(match *message.first().ok_or(DecodeError::Empty)? {
            b'n' => Self::Joined(Box::new(Joined::decode(message)?)),
            b'g' => {
                let mut fields = sized(4)?;
                Self::Refused {
                    reason: fields.u8(),
                    version: fields.u16(),
                }
            }
            b'j' => {
                let mut fields = sized(PLAYER_JOINED_SIZE)?;
                Self::PlayerJoined(PlayerJoined {
                    life: fields.u8(),
                    mount: fields.u8(),
                    locomotion: fields.u8(),
                    combat: fields.u8(),
                    pos: fields.f32s(),
                    dir: fields.f32(),
                    id: fields.u16(),
                    presentation_kind: fields.u16(),
                    started_tick: fields.u32(),
                    name: fields.text(PLAYER_NAME_SIZE),
                })
            }
            b'e' => {
                let mut fields = sized(4)?;
                fields.skip(1);
                Self::PlayerLeft(fields.u16())
            }
            b'a' => Self::Appearance(Appearance::decode(sized(APPEARANCE_SIZE)?)),
            b'b' | b'q' => Self::Snapshot(Snapshot::decode(message)?),
            b'i' => {
                let mut fields = sized(ITEM_CHANGE_SIZE)?;
                Self::ItemChange(ItemChange {
                    kind: fields.u8(),
                    item_id: fields.u16(),
                    owner: fields.u16(),
                    definition: fields.u16(),
                    style: fields.u16(),
                    equip_slot: fields.u16(),
                    state_flags: fields.u16(),
                    event_id: fields.u32(),
                    tick: fields.u32(),
                    pos: fields.f32s(),
                })
            }
            b'v' => {
                let mut fields = sized(DECAL_SIZE)?;
                let material = fields.u8();
                fields.skip(2);
                Self::Decal(Decal {
                    material,
                    event_id: fields.u32(),
                    tick: fields.u32(),
                    x: fields.f32(),
                    y: fields.f32(),
                    radius: fields.f32(),
                })
            }
            b'h' => {
                let mut fields = sized(SWING_SIZE)?;
                Self::Swing(Swing {
                    attacker: fields.u16(),
                    target: fields.u16(),
                    weapon: fields.u16(),
                    pos: fields.f32s(),
                    dir: fields.f32(),
                    target_pos: fields.f32s(),
                })
            }
            b'd' => {
                let mut fields = sized(8)?;
                Self::Damage(Damage {
                    amount: fields.u8(),
                    target: fields.u16(),
                    attacker: fields.u16(),
                    new_hp: fields.i16(),
                })
            }
            b'k' => {
                let mut fields = sized(6)?;
                fields.skip(1);
                Self::Death {
                    dead: fields.u16(),
                    killer: fields.u16(),
                }
            }
            b'r' => {
                let mut fields = sized(16)?;
                fields.skip(1);
                Self::Respawn {
                    player: fields.u16(),
                    pos: fields.f32s(),
                }
            }
            b't' => {
                let length = usize::from(*message.get(1).ok_or(wrong_size(message))?);
                let mut fields = sized(4 + length)?;
                fields.skip(1);
                Self::Talk {
                    player: fields.u16(),
                    text: fields.rest().to_vec(),
                }
            }
            b'l' => Self::LagAnswer(LagAnswer::decode(sized(LAG_ANSWER_SIZE)?)),
            b'c' => Self::CollisionDebug(Box::new(CollisionDebug::decode(sized(
                COLLISION_DEBUG_SIZE,
            )?))),
            token => return Err(DecodeError::UnknownToken(token)),
        })
    }
}

impl Joined {
    fn encode(&self) -> Vec<u8> {
        let mut out = Writer::new(b'n', WireLayout::Numabe.joined_size());
        out.u8(self.max_players)
            .u16(self.id)
            .u32(self.world_seed)
            .u16(self.version)
            .text(&self.bundle_hash, HASH_SIZE)
            .text(&self.ids_lock_hash, HASH_SIZE)
            .text(&self.glyph_manifest_hash, HASH_SIZE)
            .text(&self.content_pack_id, CONTENT_PACK_SIZE)
            .text(&self.lut_hash, HASH_SIZE)
            .text(&self.page_atlas_chain_hash, HASH_SIZE);
        if let Some(curvature) = &self.curvature {
            out.u8(curvature.present.into())
                .u8(curvature.kind)
                .f32(curvature.kappa)
                .f32s(&curvature.anchor);
        }
        out.finish()
    }

    fn decode(message: &[u8]) -> Result<Self, DecodeError> {
        let curved = message.len() == WireLayout::Numabe.joined_size();
        let size = if curved {
            WireLayout::Numabe.joined_size()
        } else {
            WireLayout::Root.joined_size()
        };
        let mut fields = Reader::sized(message, size)?;
        Ok(Self {
            max_players: fields.u8(),
            id: fields.u16(),
            world_seed: fields.u32(),
            version: fields.u16(),
            bundle_hash: fields.text(HASH_SIZE),
            ids_lock_hash: fields.text(HASH_SIZE),
            glyph_manifest_hash: fields.text(HASH_SIZE),
            content_pack_id: fields.text(CONTENT_PACK_SIZE),
            lut_hash: fields.text(HASH_SIZE),
            page_atlas_chain_hash: fields.text(HASH_SIZE),
            curvature: curved.then(|| Curvature {
                present: fields.u8() == 1,
                kind: fields.u8(),
                kappa: fields.f32(),
                anchor: fields.f32s(),
            }),
        })
    }
}

impl Appearance {
    fn encode(&self) -> Vec<u8> {
        let count = self.entries.len().min(APPEARANCE_ENTRIES);
        let mut out = Writer::new(b'a', APPEARANCE_SIZE);
        out.u8(self.entity_type)
            .u16(self.entity_id)
            .u32(self.revision)
            .u16(self.version)
            .u16(self.profile)
            .u16(self.skin)
            .u16(self.mount)
            .u16(self.variation)
            .u16(self.rig)
            .u8(self.source)
            .u8(self.projection)
            .u8(self.subject)
            .u8(count as u8)
            .text(&self.subject_key, SUBJECT_KEY_SIZE);
        for index in 0..APPEARANCE_ENTRIES {
            let entry = self.entries.get(index).copied().unwrap_or_default();
            out.u16(entry.slot)
                .u16(entry.item)
                .u16(entry.style)
                .u16(entry.flags);
        }
        out.finish()
    }

    fn decode(mut fields: Reader) -> Self {
        let mut appearance = Self {
            entity_type: fields.u8(),
            entity_id: fields.u16(),
            revision: fields.u32(),
            version: fields.u16(),
            profile: fields.u16(),
            skin: fields.u16(),
            mount: fields.u16(),
            variation: fields.u16(),
            rig: fields.u16(),
            source: fields.u8(),
            projection: fields.u8(),
            subject: fields.u8(),
            ..Self::default()
        };
        let count = usize::from(fields.u8()).min(APPEARANCE_ENTRIES);
        appearance.subject_key = fields.text(SUBJECT_KEY_SIZE);
        appearance.entries = (0..count)
            .map(|_| AppearanceEntry {
                slot: fields.u16(),
                item: fields.u16(),
                style: fields.u16(),
                flags: fields.u16(),
            })
            .collect();
        appearance
    }
}

impl LagAnswer {
    fn encode(&self) -> Vec<u8> {
        let mut out = Writer::new(b'l', LAG_ANSWER_SIZE);
        out.bytes(&self.stamp)
            .u32(self.trace_seq)
            .u32(self.client_send_us)
            .u32(self.server_rx_us)
            .u32(self.server_enqueue_us)
            .u32(self.server_flush_start_us)
            .u32(self.server_flush_finish_us)
            .u64(self.server_rx_epoch_us)
            .u64(self.server_enqueue_epoch_us)
            .u64(self.server_flush_start_epoch_us)
            .u64(self.server_flush_finish_epoch_us)
            .u32(self.previous_trace_seq)
            .u32(self.previous_flush_finish_us)
            .u64(self.previous_flush_finish_epoch_us);
        out.finish()
    }

    fn decode(mut fields: Reader) -> Self {
        Self {
            stamp: fields.array(),
            trace_seq: fields.u32(),
            client_send_us: fields.u32(),
            server_rx_us: fields.u32(),
            server_enqueue_us: fields.u32(),
            server_flush_start_us: fields.u32(),
            server_flush_finish_us: fields.u32(),
            server_rx_epoch_us: fields.u64(),
            server_enqueue_epoch_us: fields.u64(),
            server_flush_start_epoch_us: fields.u64(),
            server_flush_finish_epoch_us: fields.u64(),
            previous_trace_seq: fields.u32(),
            previous_flush_finish_us: fields.u32(),
            previous_flush_finish_epoch_us: fields.u64(),
        }
    }
}

impl CollisionDebug {
    fn encode(&self) -> Vec<u8> {
        let count = self.samples.len().min(COLLISION_SAMPLES_PER_MESSAGE);
        let mut out = Writer::new(b'c', COLLISION_DEBUG_SIZE);
        out.u16(count as u16)
            .u16(self.total_count)
            .u16(self.player)
            .u32(self.tick)
            .u8(self.chunk_index)
            .u8(self.chunk_count)
            .u8(self.support_source)
            .u8(self.push_source)
            .u16(self.support_item)
            .f32s(&self.player_pos)
            .f32(self.support_z);
        for index in 0..COLLISION_SAMPLES_PER_MESSAGE {
            let sample = self.samples.get(index).copied().unwrap_or_default();
            out.u8(sample.source)
                .u8(sample.flags)
                .u16(sample.item_id)
                .u64(sample.entity_id)
                .u64(sample.instance_id)
                .u64(sample.mesh_id)
                .u32(sample.face)
                .f32s(&sample.min)
                .f32s(&sample.max)
                .f32s(&sample.normal);
        }
        out.finish()
    }

    fn decode(mut fields: Reader) -> Self {
        let count = usize::from(fields.u16()).min(COLLISION_SAMPLES_PER_MESSAGE);
        let mut debug = Self {
            total_count: fields.u16(),
            player: fields.u16(),
            tick: fields.u32(),
            chunk_index: fields.u8(),
            chunk_count: fields.u8(),
            support_source: fields.u8(),
            push_source: fields.u8(),
            support_item: fields.u16(),
            player_pos: fields.f32s(),
            support_z: fields.f32(),
            samples: Vec::new(),
        };
        debug.samples = (0..count)
            .map(|_| CollisionSample {
                source: fields.u8(),
                flags: fields.u8(),
                item_id: fields.u16(),
                entity_id: fields.u64(),
                instance_id: fields.u64(),
                mesh_id: fields.u64(),
                face: fields.u32(),
                min: fields.f32s(),
                max: fields.f32s(),
                normal: fields.f32s(),
            })
            .collect();
        debug
    }
}
