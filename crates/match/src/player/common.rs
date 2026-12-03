use serde_json::{Value, json};

pub const HAND_SIZE: usize = 10;
pub const TEMP_SIZE: usize = 5;
pub use simcore_season::gamedata::MAX_OFFER_SLOTS;
pub const OK: bool = true;

pub fn fail(error: &str, detail: Option<&Value>) -> Value {
    match detail.filter(|detail| crate::truthy(detail)) {
        Some(detail) => json!({ "error": error, "detail": detail }),
        None => json!({ "error": error }),
    }
}
