use simcore_engine::engine::Cadence;
use super::*;
use simcore_engine::engine::{Attr, Battle, Buff, SummonPlacement};
use simcore_engine::unit_content::UnitRow;
use simcore_model::combat::DeathReason;

const BOND: &str = "lethaniaShip";
const KEY: &str = "bond:lethania";
const AURA: &str = "bond:lethania:aura";
const NOTE: &str = "enemy_9025_aclts";
const CHORUS: &str = "enemy_9026_acltm";

#[derive(Debug)]
struct Lethania {
    members: Vec<usize>,
    power: bool,
    pending: bool,
    bb: Value,
    bleeding: [Bleeding; 2],
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Bleeding {
    interval: f64,
    ratio: f64,
}

impl Bleeding {
    fn from_enemy(record: &Value) -> Self {
        let talents = &record["talents"]["bb"];
        // The defaults cover packs without the two summon definitions.
        Self {
            interval: number(&talents["Bleeding.interval"]).unwrap_or(1.),
            ratio: number(&talents["Bleeding.hp_ratio"]).unwrap_or(0.1),
        }
    }
}

impl Lethania {
    fn attack(&self, layers: f64) -> f64 {
        n(&self.bb["atk_base"]) + n(&self.bb["atk_per_stack"]) * layers
    }
}

#[derive(Debug)]
struct ChorusAttacks(u8);

pub(super) fn members(effects: &mut PlayerEffects) -> Option<&mut Vec<usize>> {
    Some(&mut effects.seat_state.get_mut::<Lethania>()?.members)
}

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> Result<(), String> {
    let members: Vec<_> = ctx
        .definitions
        .iter()
        .enumerate()
        .filter_map(|(i, unit)| (unit["type"] != "token" && ctx.member(unit)).then_some(i))
        .collect();
    if members.is_empty() {
        return Ok(());
    }
    let bb = params(ctx.buffs, "act3autochess_bond_eff_lethania")
        .ok_or_else(|| unsupported("synergy definition", BOND))?;
    let lethania = Lethania {
        members,
        power: meets_count(ctx.bond, ctx.def, n(&bb["power_bond_char_cnt"])),
        pending: false,
        bb: bb.clone(),
        bleeding: [NOTE, CHORUS].map(|id| Bleeding::from_enemy(&ctx.def["summons"][id])),
    };
    let mods = modifiers(lethania.attack(ctx.layers), 0., 0.);
    for &i in &lethania.members {
        push(&mut effects.buffs[i], KEY.into(), mods.clone());
    }
    effects.seat_state.insert(lethania);
    Ok(())
}

fn summon_id(b: &Battle, i: usize) -> Option<&str> {
    let actor = &b.actors()[i];
    actor
        .is_summon()
        .then(|| actor.unit_content())
        .flatten()
        .map(|u| u.id.as_str())
}

fn passive(b: &mut Battle, i: usize, key: &str, mods: Value, flags: Value) {
    let mut buff = Buff::new(key, mods);
    if !flags.is_null() {
        buff.flags = flags;
    }
    buff.persist = true;
    b.actor_mut(i).put(buff);
}

// Summoners and summons read the highest active bond layers in the area.
fn summon_layers(b: &Battle) -> f64 {
    b.player_effect_rosters()
        .filter(|(effects, _)| effects.layers.is_active(BOND))
        .map(|(effects, _)| effects.layers.live(BOND))
        .fold(0., f64::max)
}

fn refresh_attack(b: &mut Battle, unit: usize, pct: f64) {
    // modifiers() omits an exact zero. Retain the empty buff and its sequence.
    let mut buff = if pct == 0. || !pct.is_finite() {
        Buff::new(KEY, Value::Object(modifiers(pct, 0., 0.)))
    } else {
        Buff::stats(KEY, [(Attr::AtkPct, pct)])
    };
    buff.persist = true;
    b.actor_mut(unit).put(buff);
}

fn refresh(b: &mut Battle, seat: usize) {
    let (effects, roster) = b.player_effect_roster(seat);
    let layer_count = effects.layers.live(BOND);
    let Some(lethania) = effects.seat_state.get::<Lethania>() else {
        return;
    };
    let member_attack = lethania.attack(layer_count);
    let summon_attack = lethania.attack(summon_layers(b));
    let members = lethania.members.clone();
    for i in members {
        refresh_attack(b, roster.start + i, member_attack);
    }
    for i in 0..b.actors().len() {
        if b.actors()[i].field_seat() == Some(seat)
            && matches!(summon_id(b, i), Some(NOTE | CHORUS))
        {
            refresh_attack(b, i, summon_attack);
        }
    }
}

pub(super) fn aura(b: &mut Battle, seat: usize, gone: Option<usize>) {
    let (effects, roster) = b.player_effect_roster(seat);
    let Some(lethania) = effects.seat_state.get::<Lethania>() else {
        return;
    };
    let count = (0..b.actors().len())
        .filter(|&i| {
            Some(i) != gone
                && b.actors()[i].field_seat() == Some(seat)
                && b.actors()[i].alive
                && summon_id(b, i) == Some(CHORUS)
        })
        .count();
    let members = lethania.members.clone();
    for local in members {
        let i = roster.start + local;
        if count > 0 && b.actors()[i].bonds.iter().any(|bond| bond == BOND) {
            // +20 attack speed for each summon counted.
            passive(b, i, AURA, json!({"aspd":20 * count}), Value::Null);
        } else {
            b.actor_mut(i).remove(AURA);
        }
    }
}

fn summon_one(b: &mut Battle, seat: usize, victim: usize) {
    let effects = b.field_effects(seat);
    let Some(lethania) = effects.seat_state.get::<Lethania>() else {
        return;
    };
    // Only the death trigger is owner-scoped; the summon roll uses the area's highest count.
    let power = b.player_effect_rosters().any(|(effects, _)| {
        effects.seat_state.get::<Lethania>().is_some_and(|bond| bond.power)
    });
    let bb = &lethania.bb;
    let cap = if power {
        number(&bb["summon_cnt_max_2"]).unwrap_or(20.)
    } else {
        number(&bb["summon_cnt_max_1"]).unwrap_or(10.)
    };
    let living = (0..b.actors().len())
        .filter(|&i| {
            b.actors()[i].field_seat() == Some(seat)
                && b.actors()[i].alive
                && matches!(summon_id(b, i), Some(NOTE | CHORUS))
        })
        .count();
    if living as f64 >= cap {
        return;
    }
    let layers = summon_layers(b);
    let chance = (number(&bb["summon_prob_base"]).unwrap_or(1.)
        + n(&bb["summon_prob_per_stack"]) * layers)
        .min(number(&bb["summon_prob_max"]).unwrap_or(1.));
    let big = (n(&bb["big_prob_base"]) + n(&bb["big_prob_per_stack"]) * layers)
        .min(number(&bb["big_prob_max"]).unwrap_or(1.));
    let bleeding = lethania.bleeding;
    if b.rng_draw() >= chance {
        return;
    }
    let chorus = power && b.rng_draw() < big;
    let bleeding = bleeding[usize::from(chorus)];
    static DEFINITIONS: std::sync::LazyLock<[UnitRow; 2]> =
        std::sync::LazyLock::new(|| [false, true].map(summon_definition));
    let def = &DEFINITIONS[usize::from(chorus)];
    if center_tile(&b.actors()[victim]).is_none() {
        return;
    }
    // Summon on the walkable tile nearest the fallen enemy's position in a straight line, ties broken by row
    // then column. A ground enemy usually leaves its summon on its own tile, while a flier above high ground
    // can leave one on an adjacent tile.
    let (x, y) = b.actors()[victim].position();
    let [r0, r1, c0, c1] = b.battlefield().rect;
    let grid = b.battlefield();
    let Some((row, col)) = (r0..=r1)
        .flat_map(|r| (c0..=c1).map(move |c| (r, c)))
        .filter(|&p| grid.walkable(p))
        .min_by(|&(ra, ca), &(rb, cb)| {
            let d = |r: i32, c: i32| (f64::from(c) - x).powi(2) + (f64::from(r) - y).powi(2);
            d(ra, ca).total_cmp(&d(rb, cb)).then((ra, ca).cmp(&(rb, cb)))
        })
    else {
        return;
    };
    let placement = SummonPlacement::Mobile {
        x: f64::from(col),
        y: f64::from(row),
    };
    let Some(i) = b.spawn_defined_token_for_seat(seat, def, (row, col), placement, |unit, _| {
        if chorus {
            unit.install_owned_hooks = Some(install_chorus_combo);
        }
    }) else {
        return;
    };
    let (radius, speed) = if chorus { (2.4, 0.5) } else { (0.5, 0.7) };
    let _ = b.start_pursuit(i, radius, speed, chorus, !chorus);
    // Both summons walk to the tile of the enemy nearest its route's end (the leader in a leader fight).
    let _ = b.trace_front_enemy(i);
    passive(
        b,
        i,
        "bond:lethania:noheal",
        json!({}),
        json!({"noHeal":true,"healFree":true}),
    );
    if chorus {
        aura(b, seat, None);
    }
    if bleeding.interval > 0. && bleeding.ratio > 0. {
        b.schedule_periodic(Cadence::delayed(bleeding.interval), Some(i), move |b| {
            if !b.actors()[i].alive {
                return false;
            }
            let amount = b.actor_mut(i).effective_max_hp() * bleeding.ratio;
            b.apply_skipped_loss(i, amount, Some(i), &["bond:lethania:bleed"]);
            b.actors()[i].alive
        });
    }
    refresh(b, seat);
}

fn summon_definition(chorus: bool) -> UnitRow {
    // Stats of the summoned allies.
    let (id, name, profession, attack, hp, atk, def, res, block, mass) = if chorus {
        (
            CHORUS,
            "“一个乐部”",
            "CASTER",
            "ranged",
            8500,
            950,
            450,
            30,
            2,
            3,
        )
    } else {
        (
            NOTE,
            "“一个小节”",
            "WARRIOR",
            "melee",
            2350,
            450,
            0,
            0,
            1,
            1,
        )
    };
    UnitRow::new(json!({
        "id":id, "charId":id, "name":name, "type":"token", "profession":profession,
        "rangeGrid":[[0,0]], "attackKind":attack, "dmgType":"arts", "canHitFly":false,
        "stats":{"maxHp":hp,"atk":atk,"def":def,"res":res,"aspd":100,"bat":3,"blockCnt":block,
                 "cost":10,"respawnTime":70,"spRecovery":1,"tauntLevel":0,"massLevel":mass,"hpRecoveryPerSec":0}
    }))
}

fn on_death(b: &mut Battle, victim: usize, reason: DeathReason, _: Option<usize>, _: bool) {
    let actor = &b.actors()[victim];
    let (owner, enemy, operator) = (actor.field_seat(), actor.is_enemy(), actor.is_operator());
    if summon_id(b, victim) == Some(CHORUS)
        && let Some(seat) = owner
    {
        aura(b, seat, Some(victim));
    }
    if reason == DeathReason::Killed {
        if enemy {
            for seat in 0..b.player_effect_rosters().count() {
                summon_one(b, seat, victim);
            }
        } else if operator
            && b.owner_effects(victim).is_some_and(|(effects, local)| {
                effects
                    .seat_state
                    .get::<Lethania>()
                    .is_some_and(|bond| bond.power && bond.members.contains(&local))
            })
            && let Some(seat) = owner
        {
            summon_one(b, seat, victim);
        }
    }
}

pub(super) fn install_hooks(h: &mut Hooks) {
    h.on_bond_layer_gain
        .on(-100, false, |b, player, bond, _, _, _, _| {
            if bond == BOND
                && let Some(seat) = b.player_slot(player)
                && let Some(lethania) = b.field_effects_mut(seat).seat_state.get_mut::<Lethania>()
                && !lethania.pending
            {
                lethania.pending = true;
                b.after_effect(0., false, move |b| {
                    if let Some(lethania) =
                        b.field_effects_mut(seat).seat_state.get_mut::<Lethania>()
                    {
                        lethania.pending = false;
                    }
                    for seat in 0..b.player_effect_rosters().count() {
                        refresh(b, seat);
                    }
                });
            }
        });
    // Registered after the initial unit kits, including their death-triggered rolls.
    h.on_effect_setup.on(0, true, |b| {
        if installed::<Lethania>(b) {
            b.hooks_mut().on_death_context.on(0, false, on_death);
        }
    });
}

fn install_chorus_combo(b: &mut Battle, unit: usize) {
    b.actor_mut(unit).content_mut().insert(ChorusAttacks(0));
    b.hooks_mut()
        .on_attack
        .on_owned(unit, 0, false, |b, i, targets, _, _| {
            if b.hook_owner() != Some(i) {
                return;
            }
            let Some(combo) = b.actor_mut(i).content_mut().get_mut::<ChorusAttacks>() else {
                return;
            };
            // A forced fourth attack emits attack again; the sentinel excludes that re-entry.
            if combo.0 == u8::MAX {
                return;
            }
            combo.0 += 1;
            if combo.0 > 3 {
                combo.0 = u8::MAX;
                b.force_attack(i, Some(targets), false);
                if let Some(combo) = b.actor_mut(i).content_mut().get_mut::<ChorusAttacks>() {
                    combo.0 = 0;
                }
            }
        });
}

#[cfg(test)]
#[test]
fn bleeding_uses_each_summons_max_hp_ratio() {
    let fixture: Value =
        serde_json::from_str(include_str!("regulation_strategy_fixture.json")).unwrap();
    for (id, expected) in [(NOTE, 352.5), (CHORUS, 1275.)] {
        let enemy = &fixture["lethaniaSummons"][id];
        let bleed = Bleeding::from_enemy(enemy);
        assert_eq!(bleed.interval, 1.);
        assert_eq!(bleed.ratio * n(&enemy["stats"]["maxHp"]), expected);
    }
}
