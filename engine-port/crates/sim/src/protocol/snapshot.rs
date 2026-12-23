//! Snapshots: where everybody is and what they do, sent to every client each tick.

use super::wire::{Reader, Writer, wrong_size};
use super::{DecodeError, WireLayout};

const HEADER_SIZE: usize = 12;
const OLDEST_LAYOUT: u8 = 9;

#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    /// `b`: entities that are not listed are gone. In a `q` they are listed with
    /// [`super::snapshot_state::REMOVE`].
    pub full: bool,
    pub wire: WireLayout,
    pub seq: u16,
    pub tick: u32,
    pub entities: Vec<SnapshotEntity>,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SnapshotEntity {
    pub id: u16,
    /// One of [`super::snapshot_type`].
    pub entity_type: u8,
    pub life: u8,
    pub mount: u8,
    pub locomotion: u8,
    pub combat: u8,
    /// One of [`super::presentation`].
    pub presentation_kind: u16,
    /// Bits of [`super::snapshot_state`].
    pub state_flags: u8,
    pub pos: [f32; 3],
    pub dir: f32,
    pub hp: i16,
    pub max_hp: i16,
    pub last_tick: u32,
    /// Tick at which the current presentation began.
    pub started_tick: u32,
    pub applied_input_seq: u16,
    pub vel: [f32; 3],
    pub yaw: f32,
    pub yaw_vel: f32,
    pub slope: f32,
    pub accum_contact: f32,
    pub knockback: [f32; 2],
    pub terrain_z: f32,
    pub support_z: f32,
    pub support_item: u16,
    /// One of [`super::support_source`].
    pub support_source: u8,
    pub support_valid: bool,
    /// Only a curved `numabe` world has it.
    pub s3_pose: Option<S3Pose>,
}

/// Place and east direction on the sphere of a curved world.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct S3Pose {
    pub ground: [f64; 3],
    pub east: [f64; 3],
}

impl Snapshot {
    pub(super) fn encode(&self) -> Vec<u8> {
        let entity_size = self.wire.entity_size();
        let size = HEADER_SIZE + self.entities.len() * entity_size;
        let mut out = Writer::new(if self.full { b'b' } else { b'q' }, size);
        out.u8(self.wire.snapshot_layout())
            .u16(self.seq)
            .u32(self.tick)
            .u16(self.entities.len() as u16)
            .u16(entity_size as u16);
        for entity in &self.entities {
            entity.encode(self.wire, &mut out);
        }
        out.finish()
    }

    /// Entities may be longer than this port knows; the rest is skipped.
    pub(super) fn decode(message: &[u8]) -> Result<Self, DecodeError> {
        if message.len() < HEADER_SIZE {
            return Err(wrong_size(message));
        }
        let mut header = Reader::new(&message[1..HEADER_SIZE]);
        let layout = header.u8();
        let seq = header.u16();
        let tick = header.u32();
        let count = usize::from(header.u16());
        let entity_size = usize::from(header.u16());
        let smallest = WireLayout::Root.entity_size();
        if entity_size < smallest || message.len() != HEADER_SIZE + count * entity_size {
            return Err(wrong_size(message));
        }
        if layout < OLDEST_LAYOUT {
            return Err(DecodeError::SnapshotLayout(layout));
        }
        Ok(Self {
            full: message[0] == b'b',
            wire: if entity_size < WireLayout::Numabe.entity_size() {
                WireLayout::Root
            } else {
                WireLayout::Numabe
            },
            seq,
            tick,
            entities: message[HEADER_SIZE..]
                .chunks_exact(entity_size)
                .map(SnapshotEntity::decode)
                .collect(),
        })
    }
}

impl SnapshotEntity {
    fn encode(&self, wire: WireLayout, out: &mut Writer) {
        out.u16(self.id)
            .u8(self.entity_type)
            .u8(self.life)
            .u8(self.mount)
            .u8(self.locomotion)
            .u8(self.combat)
            .u16(self.presentation_kind)
            .u8(self.state_flags)
            .f32s(&self.pos)
            .f32(self.dir)
            .i16(self.hp)
            .i16(self.max_hp)
            .u32(self.last_tick)
            .u32(self.started_tick)
            .u16(self.applied_input_seq)
            .f32s(&self.vel)
            .f32(self.yaw)
            .f32(self.yaw_vel)
            .f32(self.slope)
            .f32(self.accum_contact)
            .f32s(&self.knockback)
            .f32(self.terrain_z)
            .f32(self.support_z)
            .u16(self.support_item)
            .u8(self.support_source)
            .u8(self.support_valid.into());
        if wire == WireLayout::Numabe {
            let pose = self.s3_pose.unwrap_or_default();
            out.u8(self.s3_pose.is_some().into())
                .bytes(&[0; 3])
                .f64s(&pose.ground)
                .f64s(&pose.east);
        }
    }

    fn decode(entity: &[u8]) -> Self {
        let mut fields = Reader::new(entity);
        Self {
            id: fields.u16(),
            entity_type: fields.u8(),
            life: fields.u8(),
            mount: fields.u8(),
            locomotion: fields.u8(),
            combat: fields.u8(),
            presentation_kind: fields.u16(),
            state_flags: fields.u8(),
            pos: fields.f32s(),
            dir: fields.f32(),
            hp: fields.i16(),
            max_hp: fields.i16(),
            last_tick: fields.u32(),
            started_tick: fields.u32(),
            applied_input_seq: fields.u16(),
            vel: fields.f32s(),
            yaw: fields.f32(),
            yaw_vel: fields.f32(),
            slope: fields.f32(),
            accum_contact: fields.f32(),
            knockback: fields.f32s(),
            terrain_z: fields.f32(),
            support_z: fields.f32(),
            support_item: fields.u16(),
            support_source: fields.u8(),
            support_valid: fields.u8() != 0,
            s3_pose: (entity.len() >= WireLayout::Numabe.entity_size() && fields.u8() != 0).then(
                || {
                    fields.skip(3);
                    S3Pose {
                        ground: fields.f64s(),
                        east: fields.f64s(),
                    }
                },
            ),
        }
    }
}
