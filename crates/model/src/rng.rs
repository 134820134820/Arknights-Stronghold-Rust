// mulberry32; constructing from state (including zero) differs from seeding.
#[derive(Clone, Copy)]
pub struct Rng(pub u32);
impl Rng {
    pub fn new(seed: u32) -> Self {
        Self(if seed == 0 { 0x9e3779b9 } else { seed })
    }
    pub fn draw(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x6d2b79f5);
        let mut t = (self.0 ^ (self.0 >> 15)).wrapping_mul(self.0 | 1);
        t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 61));
        (t ^ (t >> 14)) as f64 / 4294967296.
    }
}
pub fn derive(seed: u32, salt: &str) -> u32 {
    let mut h = seed ^ 0x85ebca6b;
    for c in salt.encode_utf16() {
        h = (h ^ c as u32).wrapping_mul(0x9e3779b1);
        h ^= h >> 13;
    }
    h
}
