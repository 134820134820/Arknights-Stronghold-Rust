use super::*;
use simcore_engine::engine::{AttackType, Battle, Buff, Calculation, DamageEvent};
use simcore_model::combat::{DamageType, DeathReason};
use std::collections::BTreeSet;

const BOND: &str = "egirShip";
const PASSIVE: &str = "bond:egir";
const MARK: &str = "bond:egir:devour";

#[derive(Clone, Debug)]
struct Egir {
    members: Vec<usize>,
    following: Vec<usize>,
    mirrored: bool,
    damage: f64,
    base_hp: f64,
    hp_per_layer: f64,
    pending: bool,
}

#[derive(Debug)]
struct Revives {
    remaining: usize,
    seen: BTreeSet<usize>,
    opening: Option<Vec<usize>>,
}

#[derive(Debug)]
struct HandSwitch {
    remaining: usize,
    /// Only a member's first knock-out calls the hand.
    fallen: BTreeSet<usize>,
    /// Members whose mark carries what they devoured to the chess that replaces them.
    extending: BTreeSet<usize>,
}

impl Egir {
    fn mods(&self, layers: f64) -> Map<String, Value> {
        modifiers(0., 0., self.base_hp + self.hp_per_layer * layers)
    }
}

pub(super) fn members(effects: &mut PlayerEffects) -> Option<&mut Vec<usize>> {
    Some(&mut effects.seat_state.get_mut::<Egir>()?.members)
}

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> Result<(), String> {
    let replacement = ctx.effect_id == "bondeffect_egir_2";
    let p = match ctx.effect_id {
        "bondeffect_egir" => params(ctx.buffs, "act1autochess_bond_eff_egir"),
        "bondeffect_egir_2" => params(ctx.buffs, "act3autochess_bond_eff_egir"),
        _ => None,
    }
    .ok_or_else(|| unsupported("synergy definition", ctx.effect_id))?;
    let members = ctx
        .definitions
        .iter()
        .enumerate()
        .filter(|(_, unit)| ctx.member(unit))
        .map(|(i, _)| i)
        .collect::<Vec<_>>();
    let following = members.iter().map(|&i| effects.buffs[i].len()).collect();
    let egir = Egir {
        members,
        following,
        mirrored: ctx.player["side"] == "R",
        damage: n(&p["damage_value"]),
        base_hp: n(&p["base_max_hp"]),
        hp_per_layer: n(&p["max_hp_per_stack"]),
        pending: false,
    };
    effects.seat_state.insert(egir);
    if !meets_count(ctx.bond, ctx.def, n(&p["power_bond_char_cnt"])) {
        return Ok(());
    }
    if replacement {
        effects.seat_state.insert(HandSwitch {
            remaining: n(&p["switch_cnt_max"]).max(0.).floor() as usize,
            fallen: BTreeSet::new(),
            extending: BTreeSet::new(),
        });
    } else {
        effects.seat_state.insert(Revives {
            remaining: n(&p["max_free_respawn_cnt"]).max(0.).floor() as usize,
            seen: BTreeSet::new(),
            opening: None,
        });
    }
    Ok(())
}

// Generate all marks and stat inheritance before resolving any HP loss.
fn devour(b: &mut Battle, egir: &Egir, first: usize) {
    let available = |b: &Battle, i: usize| {
        let a = &b.actors()[i];
        a.is_operator()
            && a.deployment() != 0
            && (a.alive
                || a.last_exit_reason() == Some(DeathReason::ForcedExit) && a.is_waiting_operator())
    };
    let mut order: Vec<_> = egir
        .members
        .iter()
        .map(|&i| first + i)
        .filter(|&i| available(b, i))
        .collect();
    order.sort_by_key(|&i| {
        let (r, c) = b.actors()[i].tile();
        let col = if egir.mirrored { -c } else { c };
        (r, col, i)
    });
    let mut marked_by = vec![Vec::new(); b.actors().len()];
    let mut marks = Vec::new();
    for marker in order {
        let mut seen = BTreeSet::from([marker]);
        let mut current = marker;
        let (mut attack, mut block) = (0., 0.);
        for _ in 0..64 {
            let front = b.actors()[current].front_tile();
            let target =
                b.ally_indices().find(|&i| available(b, i) && b.actors()[i].tile() == front);
            let Some(target) = target else { break };
            if !seen.insert(target) || marked_by[target].contains(&marker) {
                break;
            }
            let a = &b.actors()[target];
            let Some(stats) = a.unit_content().map(|u| &u.stats) else {
                break;
            };
            attack += stats.atk;
            block += stats.block_count;
            marked_by[marker].push(target);
            marks.push((marker, target, a.deployment()));
            if !b.actors()[target].bonds.iter().any(|bond| bond == BOND)
                && !b.owner_effects(target).is_some_and(|(effects, local)| {
                    effects
                        .seat_state
                        .get::<Egir>()
                        .is_some_and(|egir| egir.members.contains(&local))
                })
            {
                break;
            }
            current = target;
        }
        let mut mods = Map::new();
        if attack > 0. {
            put(&mut mods, "atkFinal", attack);
        }
        if block > 0. {
            put(&mut mods, "blockCnt", block);
        }
        if !mods.is_empty() {
            let mut buff = Buff::new(MARK, Value::Object(mods));
            buff.persist = true;
            b.actor_mut(marker).put(buff);
        }
    }
    let mut layered = BTreeSet::new();
    for (marker, target, deployment) in marks {
        let actor = &b.actors()[target];
        if !actor.alive || actor.deployment() != deployment {
            continue;
        }
        let tier = actor.unit_content().map_or(1, |u| u.tier.max(1));
        if egir.damage > 0. && !actor.has_carried_health() {
            // The mark's damage has the victim itself as its source: DEF applies,
            // but no source calculation or modifier events.
            let mut hit = DamageEvent::new(Some(target), DamageType::Phys, egir.damage);
            hit.attribute_to(Some(marker));
            hit.attack_type = AttackType::Buff;
            hit.calculation = Calculation::Precomputed;
            hit.no_sp = true;
            hit.tags.extend(["hpLoss", MARK]);
            b.deal_skipped_damage(target, hit);
        }
        if layered.insert(target) {
            b.gain_layers(BOND, f64::from(tier), true, Some(marker), "bond", None);
        }
    }
}

pub(super) fn install_hooks(h: &mut Hooks) {
    // Add the passive after roster talents and before the initial deployment.
    h.on_roster_setup.on(-100, false, |b| {
        for (seat, first) in egir_seats(b) {
            let effects = b.field_effects(seat);
            let Some(egir) = effects.seat_state.get::<Egir>() else {
                continue;
            };
            // Later static passives stay after the core bond even when roster talents ran late.
            let following: Vec<_> = egir
                .members
                .iter()
                .zip(&egir.following)
                .map(|(&local, &start)| {
                    let unit = first + local;
                    let keys = &effects.buffs[local][start..];
                    let held = b.actors()[unit]
                        .buffs()
                        .iter()
                        .filter(|buff| keys.iter().any(|key| key.key == buff.key))
                        .cloned()
                        .collect::<Vec<_>>();
                    (unit, held)
                })
                .collect();
            for (i, buffs) in &following {
                for buff in buffs {
                    b.actor_mut(*i).remove_by_seq(buff.seq);
                }
            }
            refresh(b, seat, first);
            for (i, buffs) in following {
                for buff in buffs {
                    b.actor_mut(i).put(buff);
                }
            }
        }
    });
    h.on_death_context.on(11, false, |b, unit, reason, _, _| {
        knock_out(b, unit, reason);
    });
    h.on_effect_setup.on(0, true, |b| {
        b.hooks_mut().on_battle_start.on(0, true, |b| b.at_auto_chess_mode_change(start));
        b.hooks_mut().on_death_context.on(0, false, |b, unit, reason, _, _| {
            hand_switch(b, unit, reason);
        });
        b.hooks_mut().on_bench_switch.on(0, false, extend);
    });
    // Refresh the persistent max-HP multiplier after the gain settles.
    h.on_bond_layer_gain
        .on(-100, false, |b, player, id, _, _, _, _| {
            if id != BOND {
                return;
            }
            // Each player on a shared (leader) field reads its own layers.
            let Some(seat) = b.player_slot(player) else {
                return;
            };
            let Some(egir) = b.field_effects_mut(seat).seat_state.get_mut::<Egir>() else {
                return;
            };
            if !egir.pending {
                egir.pending = true;
                b.after_effect(0., false, move |b| {
                    let first = b.player_effect_roster(seat).1.start;
                    refresh(b, seat, first);
                });
            }
        });
}

fn egir_seats(b: &Battle) -> Vec<(usize, usize)> {
    b.player_effect_rosters()
        .enumerate()
        .filter(|(_, (effects, _))| effects.seat_state.get::<Egir>().is_some())
        .map(|(seat, (_, roster))| (seat, roster.start))
        .collect()
}

// Finish every player's opening devour before scanning for revives.
fn start(b: &mut Battle) {
    let seats = egir_seats(b);
    for &(seat, _) in &seats {
        if let Some(revives) = b.field_effects_mut(seat).seat_state.get_mut::<Revives>() {
            revives.opening = Some(Vec::new());
        }
    }
    for &(seat, first) in &seats {
        if let Some(egir) = b.field_effects(seat).seat_state.get::<Egir>().cloned() {
            devour(b, &egir, first);
        }
    }
    for (seat, first) in seats {
        let Some(egir) = b.field_effects(seat).seat_state.get::<Egir>() else {
            continue;
        };
        let mirrored = egir.mirrored;
        let down = egir
            .members
            .iter()
            .map(|&i| first + i)
            .filter(|&i| {
                b.actors()[i].is_waiting_operator()
                    && b.actors()[i].last_exit_reason() == Some(DeathReason::ForcedExit)
            })
            .collect::<Vec<_>>();
        let Some(revives) = b.field_effects_mut(seat).seat_state.get_mut::<Revives>() else {
            continue;
        };
        let mut batch = revives.opening.take().unwrap_or_default();
        batch.extend(down.into_iter().filter(|i| revives.seen.insert(*i)));
        batch.sort_by_key(|&i| {
            let (r, c) = b.actors()[i].tile();
            (if mirrored { -c } else { c }, r, i)
        });
        for i in batch {
            revive(b, i);
        }
    }
}

// Earlier revive listeners have already put the unit back on the field or handed it a revive card.
fn knock_out(b: &mut Battle, i: usize, reason: DeathReason) {
    if reason != DeathReason::Killed
        || !b.actors()[i].is_waiting_operator()
        || b.actors()[i].has_reborn_card()
        || !b.owner_effects(i).is_some_and(|(effects, local)| {
            effects
                .seat_state
                .get::<Egir>()
                .is_some_and(|egir| egir.members.contains(&local))
        })
    {
        return;
    }
    let seat = b.field_slot(i);
    let Some(revives) = b.field_effects_mut(seat).seat_state.get_mut::<Revives>() else {
        return;
    };
    if !revives.seen.insert(i) {
        return;
    }
    if let Some(batch) = &mut revives.opening {
        batch.push(i);
    } else {
        revive(b, i);
    }
}

// A member that 不屈 already revived through its card is skipped and keeps the seat's free revives.
fn revive(b: &mut Battle, i: usize) {
    let seat = b.field_slot(i);
    if b.actors()[i].has_reborn_card() {
        return;
    }
    // The revive is a free card with no redeploy time, which the seat's deployment poll brings back.
    // The free revive is spent as the card is handed out.
    if let Some(revives) = b.field_effects_mut(seat).seat_state.get_mut::<Revives>()
        && revives.remaining > 0
    {
        revives.remaining -= 1;
        b.grant_reborn_card(i);
    }
}

fn hand_switch(b: &mut Battle, unit: usize, reason: DeathReason) {
    if reason != DeathReason::Killed
        || !b.actors()[unit].is_waiting_operator()
        || !b.owner_effects(unit).is_some_and(|(effects, local)| {
            effects
                .seat_state
                .get::<Egir>()
                .is_some_and(|egir| egir.members.contains(&local))
        })
    {
        return;
    }
    let seat = b.field_slot(unit);
    let bonds = [BOND.to_owned()];
    let available = b.has_bench_switch(unit, &bonds);
    let Some(config) = b.field_effects_mut(seat).seat_state.get_mut::<HandSwitch>() else {
        return;
    };
    if config.fallen.insert(unit) && config.remaining > 0 && available {
        config.remaining -= 1;
        config.extending.insert(unit);
        b.mark_bench_switch(unit, &bonds);
    }
}

/// The replacement adds the ATK and block the fallen member had devoured to its own.
fn extend(b: &mut Battle, left: usize, arrived: usize) {
    let seat = b.field_slot(left);
    if !b
        .field_effects_mut(seat)
        .seat_state
        .get_mut::<HandSwitch>()
        .is_some_and(|config| config.extending.remove(&left))
    {
        return;
    }
    let mut mods = Map::new();
    for key in ["atkFinal", "blockCnt"] {
        let total: f64 = [left, arrived]
            .into_iter()
            .flat_map(|i| b.actors()[i].buffs())
            .filter(|buff| buff.key == MARK)
            .map(|buff| n(&buff.mods()[key]))
            .sum();
        if total > 0. {
            put(&mut mods, key, total);
        }
    }
    if !mods.is_empty() {
        let mut buff = Buff::new(MARK, Value::Object(mods));
        buff.persist = true;
        b.actor_mut(arrived).put(buff);
    }
}

/// The health passive is applied after roster setup, so a late member needs a refresh of its own.
pub(super) fn install_late(b: &mut Battle, seat: usize, local: usize) {
    if members(b.field_effects_mut(seat)).is_some_and(|members| members.contains(&local)) {
        let first = b.player_effect_roster(seat).1.start;
        refresh(b, seat, first);
    }
}

fn refresh(b: &mut Battle, seat: usize, first: usize) {
    let effects = b.field_effects_mut(seat);
    let layers = effects.layers.live(BOND);
    let Some(egir) = effects.seat_state.get_mut::<Egir>() else {
        return;
    };
    egir.pending = false;
    let mods = Value::Object(egir.mods(layers));
    for i in egir.members.clone() {
        let mut buff = Buff::new(PASSIVE, mods.clone());
        buff.persist = true;
        b.actor_mut(first + i).put(buff);
    }
}
