/// The random numbers of the server. The same seed gives the same game.
#[derive(Debug, Clone)]
pub struct Rng(u32);

impl Rng {
    pub fn new(seed: u32) -> Self {
        Self(seed)
    }

    /// A number from 0 to `n` - 1, for `n` up to 32768.
    pub(super) fn below(&mut self, n: i32) -> i32 {
        self.0 = self.0.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (self.0 >> 16 & 0x7FFF) as i32 % n
    }

    /// A number from -5 to 4.
    pub(super) fn offset(&mut self) -> f32 {
        (self.below(10) - 5) as f32
    }
}
