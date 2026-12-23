//! Messages from the client to the server.

use super::wire::{Reader, Writer, wrong_size};
use super::{DecodeError, MAX_TALK, move_flags, wrap_degrees};

const HASH_SIZE: usize = 65;
const CONTENT_PACK_SIZE: usize = 129;
const NAME_SIZE: usize = 31;
const SKIN_SIZE: usize = 16;
const JOIN_SIZE: usize = 504;

#[derive(Debug, Clone, PartialEq)]
pub enum ClientMessage {
    /// `G`
    Join(Box<JoinRequest>),
    /// `M`
    Move(MoveInput),
    /// `I`
    Item(ItemAction),
    /// `H`, or `X` with an explicit target for debugging.
    Swing { target: u16, debug: bool },
    /// `T`; the text is CP437 and has at most [`MAX_TALK`] bytes.
    Talk(Vec<u8>),
    /// `A`: the sequence number of an accepted snapshot.
    Ack(u16),
    /// `S`
    NextSkin,
    /// `L`; the transport of the server answers it.
    LagProbe(LagProbe),
    /// `R`; servers ignore it.
    Respawn([f32; 3]),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct JoinRequest {
    pub version: u16,
    pub bundle_hash: String,
    pub ids_lock_hash: String,
    pub glyph_manifest_hash: String,
    pub content_pack_id: String,
    pub name: String,
    pub lut_hash: String,
    pub page_atlas_chain_hash: String,
    pub skin: String,
}

/// Movement wish of one client tick, as whole numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MoveInput {
    pub x: i8,
    pub y: i8,
    pub z: i8,
    /// Bits of [`move_flags`].
    pub flags: u8,
    /// Hundredths of a degree.
    pub yaw100: i16,
    /// Counts up from 1.
    pub seq: u16,
}

impl MoveInput {
    pub fn new(force: [f32; 3], yaw_degrees: f32, flags: u8, seq: u16) -> Self {
        let [x, y, z] = force.map(quantize_force);
        Self {
            x,
            y,
            z,
            flags,
            yaw100: quantize_yaw(yaw_degrees),
            seq,
        }
    }

    pub fn force(&self) -> [f32; 3] {
        [self.x, self.y, self.z].map(|value| f32::from(value) / 127.0)
    }

    pub fn yaw(&self) -> f32 {
        f32::from(self.yaw100) / 100.0
    }

    pub fn mount(&self) -> u8 {
        (self.flags & move_flags::MOUNT_MASK) >> move_flags::MOUNT_SHIFT
    }
}

fn quantize_force(value: f32) -> i8 {
    if value.is_finite() {
        (value.clamp(-1.0, 1.0) * 127.0).round() as i8
    } else {
        0
    }
}

fn quantize_yaw(degrees: f32) -> i16 {
    (wrap_degrees(degrees) * 100.0).round() as i16
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ItemAction {
    /// One of [`super::item_action`].
    pub kind: u8,
    /// [`super::NOBODY`] stands for the first owned item, except for a pickup.
    pub item_id: u16,
    /// Servers ignore it.
    pub pos: [f32; 3],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LagProbe {
    /// Low 24 bits of the client's clock in microseconds.
    pub stamp: [u8; 3],
    pub trace_seq: u32,
    pub client_send_us: u32,
}

impl ClientMessage {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Self::Join(join) => {
                let mut out = Writer::new(b'G', JOIN_SIZE);
                out.u16(join.version)
                    .text(&join.bundle_hash, HASH_SIZE)
                    .text(&join.ids_lock_hash, HASH_SIZE)
                    .text(&join.glyph_manifest_hash, HASH_SIZE)
                    .text(&join.content_pack_id, CONTENT_PACK_SIZE)
                    .text(&join.name, NAME_SIZE)
                    .text(&join.lut_hash, HASH_SIZE)
                    .text(&join.page_atlas_chain_hash, HASH_SIZE)
                    .text(&join.skin, SKIN_SIZE);
                out.finish()
            }
            Self::Move(input) => {
                let mut out = Writer::new(b'M', 9);
                out.i8(input.x)
                    .i8(input.y)
                    .i8(input.z)
                    .u8(input.flags)
                    .i16(input.yaw100)
                    .u16(input.seq);
                out.finish()
            }
            Self::Item(action) => {
                let mut out = Writer::new(b'I', 16);
                out.u8(action.kind).u16(action.item_id).f32s(&action.pos);
                out.finish()
            }
            Self::Swing { target, debug } => {
                let mut out = Writer::new(if *debug { b'X' } else { b'H' }, 4);
                out.u8(0).u16(*target);
                out.finish()
            }
            Self::Talk(text) => {
                let text = &text[..text.len().min(MAX_TALK)];
                let mut out = Writer::new(b'T', 4 + text.len());
                // Two more bytes follow the text, because C++ adds the header size of 't'.
                out.u8(text.len() as u8).bytes(text).u16(0);
                out.finish()
            }
            Self::Ack(seq) => {
                let mut out = Writer::new(b'A', 4);
                out.u8(0).u16(*seq);
                out.finish()
            }
            Self::NextSkin => vec![b'S', 0],
            Self::LagProbe(probe) => {
                let mut out = Writer::new(b'L', 12);
                out.bytes(&probe.stamp)
                    .u32(probe.trace_seq)
                    .u32(probe.client_send_us);
                out.finish()
            }
            Self::Respawn(pos) => {
                let mut out = Writer::new(b'R', 16);
                out.u8(0).u16(0).f32s(pos);
                out.finish()
            }
        }
    }

    pub fn decode(message: &[u8]) -> Result<Self, DecodeError> {
        let sized = |size| Reader::sized(message, size);
        Ok(match *message.first().ok_or(DecodeError::Empty)? {
            b'G' => {
                let mut fields = sized(JOIN_SIZE)?;
                Self::Join(Box::new(JoinRequest {
                    version: fields.u16(),
                    bundle_hash: fields.text(HASH_SIZE),
                    ids_lock_hash: fields.text(HASH_SIZE),
                    glyph_manifest_hash: fields.text(HASH_SIZE),
                    content_pack_id: fields.text(CONTENT_PACK_SIZE),
                    name: fields.text(NAME_SIZE),
                    lut_hash: fields.text(HASH_SIZE),
                    page_atlas_chain_hash: fields.text(HASH_SIZE),
                    skin: fields.text(SKIN_SIZE),
                }))
            }
            b'M' => {
                let mut fields = sized(9)?;
                Self::Move(MoveInput {
                    x: fields.i8(),
                    y: fields.i8(),
                    z: fields.i8(),
                    flags: fields.u8(),
                    yaw100: fields.i16(),
                    seq: fields.u16(),
                })
            }
            b'I' => {
                let mut fields = sized(16)?;
                Self::Item(ItemAction {
                    kind: fields.u8(),
                    item_id: fields.u16(),
                    pos: fields.f32s(),
                })
            }
            token @ (b'H' | b'X') => {
                let mut fields = sized(4)?;
                fields.skip(1);
                Self::Swing {
                    target: fields.u16(),
                    debug: token == b'X',
                }
            }
            b'T' => {
                let length = usize::from(*message.get(1).ok_or(wrong_size(message))?);
                if message.len() != 4 + length {
                    return Err(wrong_size(message));
                }
                Self::Talk(message[2..2 + length].to_vec())
            }
            b'A' => {
                let mut fields = sized(4)?;
                fields.skip(1);
                Self::Ack(fields.u16())
            }
            b'S' => {
                sized(2)?;
                Self::NextSkin
            }
            b'L' => {
                let mut fields = sized(12)?;
                Self::LagProbe(LagProbe {
                    stamp: fields.array(),
                    trace_seq: fields.u32(),
                    client_send_us: fields.u32(),
                })
            }
            b'R' => {
                let mut fields = sized(16)?;
                fields.skip(3);
                Self::Respawn(fields.f32s())
            }
            token => return Err(DecodeError::UnknownToken(token)),
        })
    }
}
