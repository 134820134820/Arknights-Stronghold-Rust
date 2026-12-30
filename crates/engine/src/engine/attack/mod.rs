//! Damage and healing stages. Attack turns and target selection enter from the
//! sibling `attacks` and `targeting` modules.

pub(super) mod accuracy;
mod calculation;
mod effects;
pub(super) mod element;
pub(super) mod heal;
mod health;
pub(super) mod helpers;
mod hit;
mod recovery;
pub(super) mod transfer;
