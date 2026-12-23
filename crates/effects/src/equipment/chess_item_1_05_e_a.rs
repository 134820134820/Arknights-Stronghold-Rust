// 源石溶剂: periodic damage.
use super::*;
use simcore_engine::engine::{Battle, Buff, BuffTicker, DamageEvent};

#[derive(Clone, Debug)]
struct Solvent {
    bearer: usize,
    key: String,
    amount: f64,
}

#[derive(Debug)]
struct SolventAt(f64);

pub(super) fn apply(bearer: usize, tag: &str, _: &str, p: &Value, effects: &mut PlayerEffects) {
    let amount = n(&p["damage"]);
    if amount > 0. {
        let key = format!("{tag}:drain");
        effects.buffs[bearer].push(EffectBuff {
            key: key.clone(),
            mods: Value::Null,
            flags: Value::Null,
        });
        effects.add_seat_hook(Solvent {
            bearer,
            key,
            amount,
        });
    }
}

// Install the buffs in equipment order, before the first stat snapshot.
pub(super) fn install(hooks: &mut Hooks) {
    hooks.on_roster_setup.on(0, false, |battle| {
        let drains: Vec<_> = battle
            .player_effect_rosters()
            .flat_map(|(effects, roster)| {
                effects.seat_hooks::<Solvent>().iter().map(move |solvent| {
                    (
                        roster.start + solvent.bearer,
                        drain_buff(&solvent.key, solvent.amount),
                    )
                })
            })
            .collect();
        for (bearer, drain) in drains {
            battle.actor_mut(bearer).put(drain);
        }
    });
}

pub(super) fn lend(b: &mut Battle, unit: usize, tag: &str, p: &Value, scope: &shadow::ItemScope) {
    let amount = n(&p["damage"]);
    if amount > 0. {
        scope.buff(b, unit, drain_buff(&format!("{tag}:drain"), amount));
    }
}

fn drain_buff(key: &str, amount: f64) -> Buff {
    let mut buff = Buff::new(key, Value::Null);
    buff.persist = true;
    buff.ticker = Some(BuffTicker {
        interval: 1.,
        acc: 0.,
        data: amount,
        tick: periodic_damage,
    });
    buff
}

// Hurt the bearer, then the allied units that use enemy records.
fn periodic_damage(battle: &mut Battle, bearer: usize, buff: &Buff) {
    let Some(ticker) = buff.ticker else { return };
    battle.deal_damage(bearer, DamageEvent::periodic(ticker.data, Some(bearer)));
    let now = battle.time();
    for target in 0..battle.actors().len() {
        let ally = &battle.actors()[target];
        if target == bearer
            || ally.is_enemy()
            || !ally.is_alive()
            || ally.is_device()
            || !ally.key().starts_with("enemy_")
            || ally.content().get::<SolventAt>().is_some_and(|last| {
                now - last.0 < 1. - 1e-6 // At most one hit per second on each unit.
            })
        {
            continue;
        }
        battle
            .actor_mut(target)
            .content_mut()
            .insert(SolventAt(now));
        battle.deal_damage(target, DamageEvent::periodic(ticker.data, None));
    }
}
