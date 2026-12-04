pub mod bonds;
pub mod gamedata;
pub mod pack;
pub mod spec_check;

use pack::Pack;
use serde_json::{Map, Value};
use simcore_model::json::{js_number as number, js_truthy as truthy};
use std::sync::Arc;

pub fn array(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

pub fn entries(value: &Value) -> impl Iterator<Item = (&String, &Value)> {
    value.as_object().into_iter().flat_map(Map::iter)
}

pub fn int(value: &Value) -> Option<i32> {
    let n = value.as_f64()?;
    (n.fract() == 0. && n >= i32::MIN as f64 && n <= i32::MAX as f64).then_some(n as i32)
}

pub fn positive_int(value: &Value, default: i32) -> i32 {
    int(value).filter(|&n| n > 0).unwrap_or(default)
}

pub fn num(value: &Value, default: f64) -> f64 {
    value.as_f64().unwrap_or(default)
}

pub struct Season {
    pub modes: gamedata::Modes,
    pub pack: Arc<Pack>,
}

impl Season {
    pub const VERSION: &'static str = "act3autochess@V3_1_1";

    pub fn raw(&self) -> &Arc<Value> {
        self.modes.raw()
    }
    pub fn new(raw: Arc<Value>, pack: Arc<Pack>) -> Self {
        Self {
            modes: gamedata::Modes::new(raw),
            pack,
        }
    }
}
