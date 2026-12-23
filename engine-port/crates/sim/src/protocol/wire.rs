//! Writing and reading packed little-endian fields.

use super::DecodeError;

pub struct Writer(Vec<u8>);

impl Writer {
    pub fn new(token: u8, size: usize) -> Self {
        let mut bytes = Vec::with_capacity(size);
        bytes.push(token);
        Self(bytes)
    }

    pub fn finish(self) -> Vec<u8> {
        self.0
    }

    pub fn u8(&mut self, value: u8) -> &mut Self {
        self.0.push(value);
        self
    }

    pub fn i8(&mut self, value: i8) -> &mut Self {
        self.bytes(&value.to_le_bytes())
    }

    pub fn u16(&mut self, value: u16) -> &mut Self {
        self.bytes(&value.to_le_bytes())
    }

    pub fn i16(&mut self, value: i16) -> &mut Self {
        self.bytes(&value.to_le_bytes())
    }

    pub fn u32(&mut self, value: u32) -> &mut Self {
        self.bytes(&value.to_le_bytes())
    }

    pub fn u64(&mut self, value: u64) -> &mut Self {
        self.bytes(&value.to_le_bytes())
    }

    pub fn f32(&mut self, value: f32) -> &mut Self {
        self.bytes(&value.to_le_bytes())
    }

    pub fn f32s(&mut self, values: &[f32]) -> &mut Self {
        for value in values {
            self.f32(*value);
        }
        self
    }

    pub fn f64s(&mut self, values: &[f64]) -> &mut Self {
        for value in values {
            self.bytes(&value.to_le_bytes());
        }
        self
    }

    pub fn bytes(&mut self, bytes: &[u8]) -> &mut Self {
        self.0.extend_from_slice(bytes);
        self
    }

    /// A text field of fixed size, cut so that at least one zero byte remains at its end.
    pub fn text(&mut self, text: &str, size: usize) -> &mut Self {
        let end = self.0.len() + size;
        for character in text.chars().take(size - 1) {
            self.0.push(u8::try_from(character).unwrap_or(b'?'));
        }
        self.0.resize(end, 0);
        self
    }
}

/// Reads the fields after the token. The caller has checked the size of the message.
pub struct Reader<'a> {
    rest: &'a [u8],
}

impl<'a> Reader<'a> {
    pub fn new(fields: &'a [u8]) -> Self {
        Self { rest: fields }
    }

    /// Skips the token of a message that must have exactly `size` bytes.
    pub fn sized(message: &'a [u8], size: usize) -> Result<Self, DecodeError> {
        if message.len() == size {
            Ok(Self::new(&message[1..]))
        } else {
            Err(wrong_size(message))
        }
    }

    pub fn array<const N: usize>(&mut self) -> [u8; N] {
        let (field, rest) = self
            .rest
            .split_first_chunk()
            .expect("the size of the message was checked");
        self.rest = rest;
        *field
    }

    pub fn u8(&mut self) -> u8 {
        self.array::<1>()[0]
    }

    pub fn i8(&mut self) -> i8 {
        i8::from_le_bytes(self.array())
    }

    pub fn u16(&mut self) -> u16 {
        u16::from_le_bytes(self.array())
    }

    pub fn i16(&mut self) -> i16 {
        i16::from_le_bytes(self.array())
    }

    pub fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.array())
    }

    pub fn u64(&mut self) -> u64 {
        u64::from_le_bytes(self.array())
    }

    pub fn f32(&mut self) -> f32 {
        f32::from_le_bytes(self.array())
    }

    pub fn f32s<const N: usize>(&mut self) -> [f32; N] {
        std::array::from_fn(|_| self.f32())
    }

    pub fn f64s<const N: usize>(&mut self) -> [f64; N] {
        std::array::from_fn(|_| f64::from_le_bytes(self.array()))
    }

    /// A text field up to its first zero byte. Every byte becomes the character of the same number.
    pub fn text(&mut self, size: usize) -> String {
        let (field, rest) = self.rest.split_at(size);
        self.rest = rest;
        field
            .iter()
            .take_while(|byte| **byte != 0)
            .map(|byte| char::from(*byte))
            .collect()
    }

    pub fn skip(&mut self, size: usize) {
        self.rest = &self.rest[size..];
    }

    pub fn rest(&self) -> &'a [u8] {
        self.rest
    }
}

pub fn wrong_size(message: &[u8]) -> DecodeError {
    DecodeError::WrongSize {
        token: char::from(message[0]),
        size: message.len(),
    }
}
