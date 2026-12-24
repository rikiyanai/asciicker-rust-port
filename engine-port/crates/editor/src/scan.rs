//! Reads the arguments of commands like `sscanf`.

#[derive(Debug, Clone, Copy)]
pub struct Scan<'a>(&'a str);

impl<'a> Scan<'a> {
    pub fn new(text: &'a str) -> Self {
        Self(text)
    }

    /// All that is left, without spaces around it.
    pub fn rest(&self) -> &'a str {
        self.0.trim()
    }

    pub fn word(&mut self) -> Option<&'a str> {
        let text = self.0.trim_start();
        let end = text.find(char::is_whitespace).unwrap_or(text.len());
        let (word, rest) = text.split_at(end);
        self.0 = rest;
        (!word.is_empty()).then_some(word)
    }

    /// The longest start of the next word that is a number.
    fn number<T: std::str::FromStr>(&mut self, allowed: &str) -> Option<T> {
        let text = self.0.trim_start();
        let end = text
            .find(|c: char| !c.is_ascii_digit() && !allowed.contains(c))
            .unwrap_or(text.len());
        let (value, end) = (1..=end)
            .rev()
            .find_map(|end| Some((text[..end].parse().ok()?, end)))?;
        self.0 = &text[end..];
        Some(value)
    }

    pub fn int(&mut self) -> Option<i32> {
        self.number("+-")
    }

    pub fn float(&mut self) -> Option<f32> {
        self.number("+-.eE")
    }

    pub fn double(&mut self) -> Option<f64> {
        self.number("+-.eE")
    }

    pub fn ints<const N: usize>(&mut self) -> Option<[i32; N]> {
        self.array(Self::int)
    }

    pub fn floats<const N: usize>(&mut self) -> Option<[f32; N]> {
        self.array(Self::float)
    }

    pub fn doubles<const N: usize>(&mut self) -> Option<[f64; N]> {
        self.array(Self::double)
    }

    fn array<T: Copy + Default, const N: usize>(
        &mut self,
        next: impl Fn(&mut Self) -> Option<T>,
    ) -> Option<[T; N]> {
        let mut values = [T::default(); N];
        for value in &mut values {
            *value = next(self)?;
        }
        Some(values)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_like_scanf() {
        let mut scan = Scan::new("  tree.akm -1.5 2e1 7x 3.5 rest of it\n");
        assert_eq!(scan.word(), Some("tree.akm"));
        assert_eq!(scan.floats(), Some([-1.5, 20.0]));
        assert_eq!(scan.int(), Some(7));
        assert_eq!(scan.int(), None);
        assert_eq!(scan.word(), Some("x"));
        assert_eq!(scan.int(), Some(3));
        assert_eq!(scan.float(), Some(0.5));
        assert_eq!(scan.rest(), "rest of it");
    }
}
