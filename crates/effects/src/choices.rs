use super::*;
use simcore_engine::engine::hooks::Watch;
use simcore_engine::engine::{DamageEvent, Flag, HealOptions};
use simcore_model::combat::DamageType;
use std::collections::BTreeMap;

#[derive(Debug)]
struct Card {
    key: String,
    min_row: Option<f64>,
    mods: Value,
}

/// The cards whose condition held when the battle started. Every character that lands later takes them too.
#[derive(Debug, Default)]
struct Granted(Vec<(String, Value)>);

#[derive(Debug)]
struct Flawless {
    key: String,
    mods: Value,
}

#[derive(Debug, Default)]
struct SelfRecovery(f64);

pub(super) fn prepare(
    player: &Value,
    data: &Value,
    effects: &mut PlayerEffects,
) -> Result<(), String> {
    for entry in list(&player["playerEffects"]) {
        let Some(effect_id) = simcore_model::effect_content::choice_id(entry) else {
            continue;
        };
        let plan = data["choices"]
            .get(effect_id)
            .ok_or_else(|| unsupported("choice record", effect_id))?;
        if plan.is_null() {
            continue;
        }
        let count = n(&plan["gate"]["count"]);
        let gate = s(&plan["gate"]["kind"]);
        if matches!(gate, "benchAtLeast" | "benchAtMost")
            && !entry["params"]["prepOk"].as_bool().unwrap_or_else(|| {
                player["contentInfo"]["handUnits"]
                    .as_f64()
                    .is_some_and(|hand| {
                        if gate == "benchAtLeast" {
                            hand >= count
                        } else {
                            hand <= count
                        }
                    })
            })
        {
            continue;
        }
        let heal = n(&plan["heal"]);
        if !list(&plan["enemy"]).is_empty()
            || gate == "sameRow" && (heal > 0. || plan["flawless"].is_object())
        {
            return Err(unsupported("choice runtime effect", effect_id));
        }
        let id = match &entry["id"] {
            Value::Null => String::new(),
            Value::String(id) => id.clone(),
            Value::Number(id) => id.to_string(),
            _ => return Err(unsupported("choice effect ref ID", effect_id)),
        };
        let prefix = format!("choice:{effect_id}#");
        let key = if id.starts_with(&prefix) {
            id
        } else {
            prefix + &id
        };
        if heal > 0. {
            effects.seat_state.get_or_default::<SelfRecovery>().0 += heal;
        }
        if plan["flawless"]
            .as_object()
            .is_some_and(|mods| !mods.is_empty())
        {
            effects.add_seat_hook(Flawless {
                key: key.clone(),
                mods: plan["flawless"].clone(),
            });
        }
        if plan["opMods"].is_object() {
            effects.add_seat_hook(Card {
                key,
                min_row: (gate == "sameRow").then_some(count),
                mods: plan["opMods"].clone(),
            });
        }
    }
    Ok(())
}

/// 满血攻防 and 受伤回血 ask for no profession: they reach every ally, summons and map units included, and no device.
fn unmasked_in(actor: &Actor) -> bool {
    actor.is_operator() || actor.is_summon()
}

// Keep one buff per pick, and preserve its order while active.
fn sync_flawless(battle: &mut Battle, damaged: Option<usize>) {
    let mut changes = Vec::new();
    let mut check = |unit: usize| {
        let actor = &battle.actors()[unit];
        if !unmasked_in(actor) {
            return;
        }
        let Some((effects, _)) = battle.owner_effects(unit) else {
            return;
        };
        let full = actor.is_alive() && actor.current_hp() >= actor.effective_max_hp() - 1e-6;
        for card in effects.seat_hooks::<Flawless>() {
            let has = actor.buffs().iter().any(|buff| buff.key == card.key);
            if full != has {
                let buff = full.then(|| Buff::new(&card.key, card.mods.clone()));
                changes.push((unit, card.key.clone(), buff));
            }
        }
    };
    if let Some(unit) = damaged {
        check(unit);
    } else {
        // Include late arrivals and fallen units that need their buff removed.
        battle.ally_indices().for_each(check);
    }
    for (unit, key, buff) in changes {
        let actor = battle.actor_mut(unit);
        if let Some(buff) = buff {
            actor.put(buff);
        } else {
            actor.remove(&key);
        }
    }
}

// Each pick contributes to the recipient's heal before the full-HP check.
fn recover_after_damage(battle: &mut Battle, unit: usize, damage: &DamageEvent, amount: f64) {
    let target = &battle.actors()[unit];
    if !(amount > 0.)
        || damage.kind == DamageType::Element
        || damage.tags.contains(&"hpLoss")
        || !unmasked_in(target)
        || !target.is_alive()
        || target.is_hidden()
        || target.current_hp() <= 0.
        || target.flag(Flag::NoHeal)
    {
        return;
    }
    if let Some(heal) = battle
        .owner_effects(unit)
        .and_then(|(effects, _)| effects.seat_state.get::<SelfRecovery>())
    {
        battle.heal_with_options(None, unit, heal.0, HealOptions::SELF);
    }
}

pub(super) fn land(battle: &mut Battle, unit: usize) {
    let granted = battle.field_effects(battle.field_slot(unit)).seat_state.get::<Granted>();
    for (key, mods) in granted.map(|cards| cards.0.clone()).unwrap_or_default() {
        let mut buff = Buff::new(&key, mods);
        buff.persist = true;
        battle.actor_mut(unit).put(buff);
    }
}

pub(super) fn install_hooks(hooks: &mut Hooks) {
    hooks.on_battle_start.on(-10, false, |battle| {
        for seat in 0..battle.player_effect_rosters().count() {
            let cards = battle.field_effects(seat).seat_hooks::<Card>();
            if cards.is_empty() {
                continue;
            }
            let mut rows = BTreeMap::new();
            for (_, actor) in battle
                .deployment_members(false)
                .filter(|(_, a)| a.field_seat() == Some(seat))
            {
                *rows.entry(actor.tile().0).or_insert(0) += 1;
            }
            let most = rows.values().copied().max().unwrap_or(0) as f64;
            // Row-gated cards come after the cards that are always enabled.
            let granted = cards
                .iter()
                .filter(|card| card.min_row.is_none())
                .chain(
                    cards
                        .iter()
                        .filter(|card| card.min_row.is_some_and(|n| most >= n)),
                )
                .map(|card| (card.key.clone(), card.mods.clone()))
                .collect();
            battle.field_effects_mut(seat).seat_state.insert(Granted(granted));
            for unit in seat_characters(battle, seat) {
                land(battle, unit);
            }
        }
    });
    hooks.on_roster_setup.on(0, true, |battle| {
        let flawless = has_seat_hooks::<Flawless>(battle);
        let recovery = battle
            .player_effect_rosters()
            .any(|(effects, _)| effects.seat_state.get::<SelfRecovery>().is_some());
        if flawless {
            battle
                .hooks_mut()
                .on_battle_start
                .on(-10, false, |b| sync_flawless(b, None));
        }
        // Runs after the bond, garrison and equipment damage listeners.
        if recovery || flawless {
            battle
                .hooks_mut()
                .on_damage_taken
                .on(-2, false, move |b, unit, damage, amount| {
                    if recovery {
                        recover_after_damage(b, unit, damage, amount);
                    }
                    if flawless {
                        sync_flawless(b, Some(unit));
                    }
                });
        }
    });
    hooks.on_effect_setup.on(0, true, |battle| {
        if has_seat_hooks::<Flawless>(battle) {
            battle
                .hooks_mut()
                .on_tick
                .watch(None, Watch::ALLIES | Watch::HEALTH, |b, _| sync_flawless(b, None));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choice_uses_explicit_prep_result_and_pick_id() {
        let data = json!({"choices":{"pick":{"gate":{"kind":"benchAtLeast","count":3},
            "opMods":{"resIgnoreFlat":20}}}});
        let mut player = json!({"contentInfo":{"handUnits":3},"playerEffects":[
            {"id":"choice:pick#8","key":"choice:other","data":{"effectId":"pick"},
             "params":{"prepOk":false}}
        ]});
        let mut effects = PlayerEffects::default();
        prepare(&player, &data, &mut effects).unwrap();
        assert!(effects.seat_hooks::<Card>().is_empty());
        player["playerEffects"][0]["params"] = Value::Null;
        prepare(&player, &data, &mut effects).unwrap();
        assert_eq!(effects.seat_hooks::<Card>()[0].key, "choice:pick#8");
    }
}
