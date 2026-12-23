//! Unit category of a summon, as a bit mask: 1 default, 2 trap or item, 4 obstacle.
//! An effect restricted by category can target a unit only when the two masks share a bit.

#[rustfmt::skip]
#[path = "token_category_table.rs"]
mod table;

/// An ordinary unit.
pub const DEFAULT: u8 = 1;

/// The category mask of the summon `key`; DEFAULT for anything the table does not list.
pub fn category(key: &str) -> u8 {
    table::CATEGORIES
        .iter()
        .find(|(k, _)| *k == key)
        .map_or(DEFAULT, |e| e.1)
}
