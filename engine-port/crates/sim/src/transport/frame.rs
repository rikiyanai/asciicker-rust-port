//! WebSocket frames (RFC 6455). Messages of this game always fit one frame.

use std::io::{self, Read};

pub const BINARY: u8 = 2;
pub const TEXT: u8 = 1;
pub const CLOSE: u8 = 8;
pub const PING: u8 = 9;
pub const PONG: u8 = 10;
const FINAL: u8 = 0x80;
const MASKED: u8 = 0x80;
/// Longest text in a close frame.
const MAX_REASON: usize = 123;

pub struct Frame {
    pub opcode: u8,
    pub payload: Vec<u8>,
}

/// Appends a frame. Only clients mask what they send.
pub fn write_frame(out: &mut Vec<u8>, opcode: u8, payload: &[u8], mask: Option<[u8; 4]>) {
    out.push(FINAL | opcode);
    let mask_bit = if mask.is_some() { MASKED } else { 0 };
    match payload.len() {
        size @ 0..126 => out.push(mask_bit | size as u8),
        size @ 126..0x1_0000 => {
            out.push(mask_bit | 126);
            out.extend_from_slice(&(size as u16).to_be_bytes());
        }
        size => {
            out.push(mask_bit | 127);
            out.extend_from_slice(&(size as u64).to_be_bytes());
        }
    }
    let start = out.len();
    if let Some(mask) = mask {
        out.extend_from_slice(&mask);
        out.extend_from_slice(payload);
        apply_mask(&mut out[start + 4..], mask);
    } else {
        out.extend_from_slice(payload);
    }
}

fn apply_mask(payload: &mut [u8], mask: [u8; 4]) {
    for (byte, key) in payload.iter_mut().zip(mask.iter().cycle()) {
        *byte ^= key;
    }
}

/// Reads one frame, masked or not: C++ native clients do not mask theirs.
pub fn read_frame(stream: &mut impl Read, limit: usize) -> io::Result<Frame> {
    let [first, second] = read_array(stream)?;
    let size = match second & 0x7F {
        126 => u64::from(u16::from_be_bytes(read_array(stream)?)),
        127 => u64::from_be_bytes(read_array(stream)?),
        size => size.into(),
    };
    let opcode = first & 0x0F;
    if first & FINAL == 0 || opcode == 0 {
        return Err(invalid("a message in several frames"));
    }
    if size > limit as u64 {
        return Err(invalid("a frame that is too large"));
    }
    let mask = if second & MASKED != 0 {
        Some(read_array(stream)?)
    } else {
        None
    };
    let mut payload = vec![0; size as usize];
    stream.read_exact(&mut payload)?;
    if let Some(mask) = mask {
        apply_mask(&mut payload, mask);
    }
    Ok(Frame { opcode, payload })
}

fn read_array<const N: usize>(stream: &mut impl Read) -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    stream.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn invalid(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

pub fn close_payload(code: u16, reason: &str) -> Vec<u8> {
    let mut payload = code.to_be_bytes().to_vec();
    payload.extend(reason.bytes().take(MAX_REASON));
    payload
}

/// Code and reason of a close frame; 1005 stands for a frame without a code.
pub fn parse_close(payload: &[u8]) -> (u16, String) {
    match payload.split_first_chunk() {
        Some((code, reason)) => (
            u16::from_be_bytes(*code),
            String::from_utf8_lossy(reason).into_owned(),
        ),
        None => (1005, String::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_survive_the_way() {
        for size in [0, 1, 125, 126, 2048, 65_535, 65_536] {
            for mask in [None, Some([1, 2, 3, 250])] {
                let payload: Vec<u8> = (0..size).map(|index| index as u8).collect();
                let mut bytes = Vec::new();
                write_frame(&mut bytes, BINARY, &payload, mask);
                let frame = read_frame(&mut bytes.as_slice(), 65_536).unwrap();
                assert_eq!(frame.opcode, BINARY);
                assert_eq!(frame.payload, payload);
            }
        }
    }

    #[test]
    fn large_frames_are_refused_before_they_are_read() {
        let huge = [0x82, 127, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF];
        assert_eq!(
            read_frame(&mut huge.as_slice(), 2048).err().unwrap().kind(),
            io::ErrorKind::InvalidData
        );
    }
}
