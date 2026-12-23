//! Damage and healing stages. Attack turns and target selection enter from the
//! sibling `attacks` and `targeting` modules.

mod calculation;
mod effects;
mod element;
pub(super) mod heal;
mod health;
pub(super) mod helpers;
mod hit;
mod recovery;
mod transfer;
