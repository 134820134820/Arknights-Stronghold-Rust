use super::{Actor, targeting};

pub const ROWS: i32 = targeting::ROWS;
pub const COLS: i32 = targeting::COLS;

pub trait StageRules {
    fn enabled(&self) -> bool;
    fn terrain_at(&self, _x: f64, _y: f64) -> Option<&'static str> {
        None
    }
    fn reset(&self, actor: &mut Actor);
    fn refresh(&self, actor: &mut Actor, now: f64);
    /// True if any terrain buff can tick in this battle. Fixed at setup.
    fn has_pulses(&self) -> bool {
        true
    }
    fn has_buff_pulse(&self, key: &str) -> bool;
    fn pulse(&self, actor: &mut Actor, at: usize, dt: f64) -> Option<(f64, bool)>;
}
