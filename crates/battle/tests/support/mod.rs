use serde_json::Value;
use simcore_engine::engine::Battle;
use simcore_season::{Season, pack::Pack};
use std::{path::PathBuf, sync::OnceLock};

#[path = "../../src/registry.rs"]
pub(crate) mod registry;

pub fn build(spec: &Value, data: &Value) -> Result<Battle, String> {
    Battle::with_registry(registry::CONTENT, spec, data, &data["effect"])
}

pub fn step(battle: &mut Battle) -> Result<(), String> {
    battle.advance_tick();
    match battle.fault() {
        Some(fault) => Err(format!("unsupported {fault}")),
        None => Ok(()),
    }
}

pub fn season() -> &'static Season {
    static DATA: OnceLock<Season> = OnceLock::new();
    DATA.get_or_init(|| {
        let directory = PathBuf::from(
            std::env::var_os("SIMCORE_DATA")
                .expect("Set SIMCORE_DATA to the directory containing tables and pack"),
        );
        Season::open(&directory).unwrap_or_else(|reason| panic!("{reason}"))
    })
}

pub fn pack() -> &'static Pack {
    &season().pack
}

#[allow(dead_code)]
pub fn ordinary_damage(
    source: Option<usize>,
    kind: simcore_model::combat::DamageType,
    amount: f64,
) -> simcore_engine::engine::DamageEvent {
    use simcore_engine::engine::{AttackType, DamageEvent, DamagePath};
    DamageEvent::classified(source, kind, amount, DamagePath::NotApplicable, AttackType::Normal)
}

#[allow(dead_code)]
pub fn true_strike(b: &mut Battle, source: usize) -> simcore_engine::engine::DamageEvent {
    use simcore_engine::engine::{AttackType, DamagePath};
    use simcore_model::combat::DamageType;
    let cast = if b.actors()[source].is_enemy() {
        b.begin_enemy_attack(source, DamageType::True)
    } else {
        b.unit_attack(source)
    };
    cast.damage(DamageType::True, 1., DamagePath::NotApplicable, AttackType::Normal)
}

#[allow(dead_code)]
pub fn sourceless_damage(
    kind: simcore_model::combat::DamageType,
    amount: f64,
    original: Option<usize>,
    killer: Option<usize>,
) -> simcore_engine::engine::DamageEvent {
    use simcore_engine::engine::{AttackType, DamageEvent, DamagePath};
    DamageEvent::classified_sourceless(
        kind, amount, original, killer, DamagePath::NotApplicable, AttackType::Normal,
    )
}
