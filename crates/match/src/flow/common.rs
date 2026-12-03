pub use crate::player::common::{OK, fail};

// Virtual match-flow timing, in real milliseconds (BAND_TURN_SECONDS excepted).
pub const BOSS_CLOCK_MS: u32 = 250;
pub const BAND_TURN_SECONDS: u32 = 50;
pub const ROUND_START: u32 = 2000;
pub const COMBAT_END: u32 = 1500;
pub const SETTLE: u32 = 3000;
