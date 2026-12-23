use super::*;
use crate::professions::{allies_in_grid, bard_aura};
use radian::NoInspire;
use serde_json::json;
use simcore_engine::engine::{
    AuraClock, Battle, Buff, BuffTicker, DamageEvent, DeathReason, FixedDamageReduction, SpGainOptions,
    SpSource,
};
use simcore_model::grid::Tile;
use std::rc::Rc;

pub(super) const SKILLS: &[&str] = &["skchr_skadi2_1", "skchr_skadi2_2", "skchr_skadi2_3"];
const SEABORN: &str = "token_10017_skadi2_dedant";
const PULSE: f64 = 0.5;
const HOLD: f64 = 0.75;
// S3. `BLEEDING` is her own HP loss: every 1 s from the cast, first at 0.95 s.
// `TIDE` is the damage aura around her and each seaborn: every 1 s, first 0.9 s after an enemy enters
// (0.85 s for a seaborn's). Each enemy has its own clock per aura, which ends when it leaves.
const BLEEDING: &str = "skadi2:bleeding";
const TIDE: &str = "skadi2:tide";
const TIDE_FIRST: f64 = 0.9;
const TIDE_FIRST_SEABORN: f64 = 0.85;
const TIDE_INTERVAL: f64 = 1.;

/// The tide's name for its (aura source, enemy) clocks (aura.rs).
const TIDE_AURA: &str = "skadi2:tide";
// Operators counted as 深海猎人.
const ABYSSAL: &[&str] = &[
    "char_143_ghost",
    "char_263_skadi",
    "char_474_glady",
    "char_4145_ulpia",
    "char_1023_ghost2",
    "char_218_cuttle",
];

#[derive(Clone, Copy, Debug)]
struct Bard {
    mode: usize,
    normal_regen: f64,
    skill_regen: f64,
    inspire_atk: f64,
    inspire_def: f64,
    tide_atk: f64,
    tide_loss: f64,
    transfer: f64,
    predator: f64,
    abyssal: f64,
    predator_def: f64,
    deploy_sp: f64,
    module_at: f64,
    module_atk: f64,
    flat_reduction: f64,
}

#[derive(Clone, Copy, Debug)]
struct Seaborn(f64);

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let mode = SKILLS
        .iter()
        .position(|&x| s.id == x)
        .ok_or("unsupported Skadi skill")?;
    let bb = &d["skill"]["bb"];
    let t = &d["talents"][1]["bb"];
    let m = &d["moduleTalents"];
    if mode == 0 {
        push_mod(&mut s.mods, "hpPct", n(bb, "max_hp", 0.));
    } else if mode == 1 {
        s.kind = SkillKind::Toggle;
        s.rule = SkillTrigger::SpFull;
    }
    u.profile.trait_behavior = None; // This kit installs the bard trait over both regions.
    let ratio_key = "attack@atk_to_hp_recovery_ratio";
    let aura = n(&d["traitBb"], ratio_key, 0.1);
    let atk = n(t, "skadi2_t_2[atk][1].atk", 0.);
    let abyssal = n(t, "skadi2_t_2[atk][2].atk", atk);
    u.kit_config = Some(Rc::new(Bard {
        mode,
        normal_regen: aura,
        skill_regen: n(bb, ratio_key, aura),
        inspire_atk: n(bb, "atk", 0.),
        inspire_def: n(bb, "def", 0.),
        tide_atk: n(bb, "atk_scale", 0.),
        tide_loss: n(bb, "hp_ratio", 0.),
        transfer: n(bb, "damage_resistance", 0.).clamp(0., 1.),
        predator: n(t, "skadi2_e_003_t_2[atk][1].atk", atk),
        abyssal: n(t, "skadi2_e_003_t_2[atk][2].atk", abyssal),
        predator_def: n(t, "skadi2_e_003_t_2[def].def", 0.),
        deploy_sp: n(t, "sp", 0.),
        module_at: n(m, "cnt", f64::INFINITY),
        module_atk: n(m, "atk", 0.),
        flat_reduction: -n(m, "damage_resistance", 0.),
    }));
    u.board_token = Some(board_seaborn);
    u.install_owned_hooks = Some(install_bard);
    Ok(())
}

fn seaborn(u: &mut UnitContent, d: &Value) {
    // 远古血亲 fallback when the token has no lifetime blackboard.
    let lifetime = n(&d["talents"][0]["bb"], "duration", 25.);
    u.kit_config = Some(Rc::new(Seaborn(lifetime)));
    u.profile.no_attack = true;
    u.skill = None;
}

fn board_seaborn(_: &UnitContent, u: &mut UnitContent, d: &Value) -> Result<bool, String> {
    if u.id != SEABORN {
        return Ok(false);
    }
    seaborn(u, d);
    Ok(true)
}

fn up(b: &Battle, i: usize) -> bool {
    b.actors()[i].alive && !b.actors()[i].hidden
}

fn seaborns(b: &Battle, i: usize) -> Vec<usize> {
    b.actors()
        .iter()
        .enumerate()
        .filter(|(j, a)| {
            up(b, *j) && a.summon_owner() == Some(i) && a.unit_config::<Seaborn>().is_some()
        })
        .map(|(j, _)| j)
        .collect()
}

fn covered(b: &Battle, i: usize, tokens: &[usize]) -> Vec<usize> {
    let mut covered = allies_in_grid(b, i);
    for &t in tokens {
        for j in allies_in_grid(b, t) {
            if !covered.contains(&j) {
                covered.push(j);
            }
        }
    }
    covered.retain(|j| !tokens.contains(j));
    covered
}

fn in_cover(b: &Battle, i: usize, j: usize) -> bool {
    b.in_current_range(i, j) || seaborns(b, i).into_iter().any(|t| b.in_current_range(t, j))
}

/// While S2 or S3 runs, the allies covered by her or her seaborns gain a share of her ATK (S2: also of her DEF)
/// as a final addition.
fn encourage(b: &mut Battle, i: usize, c: Bard) {
    let a = &b.actors()[i];
    let on = up(b, i) && a.active && c.mode != 0;
    let (atk, def) = (a.attack(), a.defense());
    let mut grants = vec![(0, c.inspire_atk, atk)];
    if c.mode == 1 {
        grants.push((1, c.inspire_def, def));
    }
    let inside = on.then(|| {
        let tokens = seaborns(b, i);
        covered(b, i, &tokens).into_iter().filter(|&j| j != i).collect()
    });
    radian::encourage(b, i, "skadi2:encourage", inside, &grants);
}

/// Trait: heals the allies she and her seaborns cover, starting as soon as they come in.
/// Auras of different sources count separately. There is none during S3.
fn heal_aura(b: &mut Battle, i: usize, c: Bard) {
    let a = &b.actors()[i];
    let active = a.active;
    let on = up(b, i) && !(active && c.mode == 2);
    let ratio = if active { c.skill_regen } else { c.normal_regen };
    let inside = on.then(|| {
        let tokens = seaborns(b, i);
        covered(b, i, &tokens)
    });
    bard_aura(b, i, 0., ratio, inside);
}

// S3: true damage at her ATK x atk_scale, on each enemy's own aura clock.
fn tide(b: &mut Battle, i: usize, now: f64) {
    if b.actors()[i].buffs().iter().all(|buff| buff.key != TIDE) {
        b.pulse_aura(i, TIDE_AURA, now, None, |_| AuraClock { first: 0., interval: 0. });
        return;
    }
    let mut inside = Vec::new();
    for src in std::iter::once(i).chain(seaborns(b, i)) {
        for j in b.range_targets_in_index_order(src, false) {
            inside.push((src, j));
        }
    }
    let clock = |src| AuraClock {
        first: if src == i { TIDE_FIRST } else { TIDE_FIRST_SEABORN },
        interval: TIDE_INTERVAL,
    };
    let due: Vec<usize> = b.pulse_aura(i, TIDE_AURA, now, Some(&inside), clock).into_iter().map(|(_, j)| j).collect();
    let c = *b.actors()[i].unit_config::<Bard>().unwrap();
    let atk = b.actors()[i].attack();
    if atk * c.tide_atk <= 0. {
        return;
    }
    for j in due {
        if b.actors()[j].alive {
            let mut hit = DamageEvent::new(Some(i), DamageType::True, atk * c.tide_atk);
            hit.is_skill = true;
            hit.tags.extend(["skill", "tide"]);
            b.deal_damage(j, hit);
        }
    }
}

// S3's cost: hp_ratio of her max HP. It can take her down.
fn bleeding(b: &mut Battle, i: usize, _: &Buff) {
    let c = *b.actors()[i].unit_config::<Bard>().unwrap();
    let loss = b.actors()[i].max_hp() * c.tide_loss;
    if loss > 0. {
        b.apply_skipped_loss(i, loss, Some(i), &[]);
    }
}

fn cast_clock(key: &str, first: f64, tick: fn(&mut Battle, usize, &Buff)) -> Buff {
    let mut buff = Buff::new(key, Value::Null);
    buff.ticker = Some(BuffTicker {
        interval: 1.,
        acc: 1. - first,
        data: 0.,
        tick,
    });
    buff
}

fn predator(b: &mut Battle, i: usize, c: Bard) {
    let tokens = seaborns(b, i);
    let allies = covered(b, i, &tokens);
    // Count operators in her range or any seaborn's range.
    // Count each operator only once across overlapping areas.
    let own = allies
        .iter()
        .filter(|&&j| j != i && b.actors()[j].is_operator())
        .count();
    let mut ops = allies
        .into_iter()
        .filter(|&j| j != i && b.actors()[j].is_operator())
        .peekable();
    let has = ops.peek().is_some();
    let atk = if ops.any(|j| {
        b.actors()[j]
            .character_id()
            .is_some_and(|id| ABYSSAL.contains(&id))
    }) {
        c.abyssal
    } else if has {
        c.predator
    } else {
        0.
    };
    let atk = atk
        + if own as f64 >= c.module_at {
            c.module_atk
        } else {
            0.
        };
    let def = if has { c.predator_def } else { 0. };
    if atk > 0. || def > 0. {
        let mut f = Buff::new("skadi2:predator", json!({"atkPct":atk,"defPct":def}));
        f.left = HOLD;
        b.actor_mut(i).put(f);
    }
}

fn return_seaborn(b: &mut Battle, i: usize, tile: Tile, cost: f64, tries: usize) {
    // far-relative's callback retries at one second, at most 301 times.
    if tries > 300 {
        return;
    }
    if !up(b, i)
        || b.spawn_paid_kit_token(i, SEABORN, tile, cost, seaborn)
            .is_none()
    {
        b.after_effect(1., false, move |b| {
            return_seaborn(b, i, tile, cost, tries + 1)
        });
    }
}

// An ally keeps its place in the order until it is really no longer covered.
fn sync_reduction(b: &mut Battle, i: usize, target: Option<usize>) {
    if target.is_some_and(|j| b.actors()[j].is_enemy() || b.actors()[j].is_device()) {
        return;
    }
    let a = &b.actors()[i];
    let Some(c) = a.unit_config::<Bard>() else {
        return;
    };
    let amount = c.flat_reduction;
    let active = a.active && up(b, i);
    let key = format!("skadi2:reduction:{}", i + 1);
    for j in target.map_or(0..b.actors().len(), |j| j..j + 1) {
        let ally = &b.actors()[j];
        let covered =
            active && !ally.is_enemy() && !ally.is_device() && up(b, j) && in_cover(b, i, j);
        let held = ally.buffs().iter().any(|buff| buff.key == key);
        if covered && !held {
            let mut buff = Buff::new(&key, Value::Null);
            buff.source = Some(i);
            buff.injury.fixed_reduction = Some(FixedDamageReduction {
                group: Some("skadi2:reduction"),
                phys: amount,
                arts: amount,
                ..Default::default()
            });
            b.actor_mut(j).put(buff);
        } else if !covered && held {
            b.actor_mut(j).remove(&key);
        }
    }
}

fn install_bard(b: &mut Battle, i: usize) {
    withdraw_tokens_on_exit(b, i);
    let c = *b.actors()[i].unit_config::<Bard>().unwrap();
    b.actor_mut(i).content_mut().insert(NoInspire);
    b.set_skill_trigger_areas(i, seaborns, true, None);
    b.hooks_mut().on_tick.on_owned(i, 0, false, move |b, _| {
        encourage(b, i, c);
        heal_aura(b, i, c);
    });
    b.every_owned_effect(i, PULSE, false, move |b| {
        if up(b, i) {
            predator(b, i, c);
        }
        true
    });

    let h = b.hooks_mut();
    h.on_deploy.on_owned(i, 0, false, |b, j, _| {
        if b.actors()[j].summon_owner() == b.hook_owner()
            && let Some(Seaborn(lifetime)) = b.actors()[j].unit_config::<Seaborn>().copied()
        {
            b.start_token_countdown(j, lifetime);
        }
    });
    if c.deploy_sp > 0. {
        h.on_deploy.on_owned(i, 0, false, |b, j, _| {
            let i = b.hook_owner().unwrap();
            let sp = b.actors()[i].unit_config::<Bard>().unwrap().deploy_sp;
            if i != j && b.actors()[j].is_operator() && up(b, i) && in_cover(b, i, j) {
                b.gain_skill_points(i, sp, SpSource::Talent, SpGainOptions::default());
            }
        });
    }
    if c.mode == 0 {
        h.on_hp_damage
            .on_owned(i, -2000, false, |b, j, damage, event| {
                let i = b.hook_owner().unwrap();
                let ratio = b.actors()[i].unit_config::<Bard>().unwrap().transfer;
                if ratio <= 0.
                    || event.amount <= 0.
                    || i == j
                    || b.actors()[j].is_enemy()
                    || b.actors()[j].is_device()
                    || damage.tags.contains(&"transfer")
                    || !up(b, i)
                    || !b.actors()[i].active
                    || !in_cover(b, i, j)
                {
                    return;
                }
                // Only the strongest covering transfer wins, with stable actor order for ties.
                if (0..b.actors().len()).any(|k| {
                    k != i
                        && k != j
                        && up(b, k)
                        && b.actors()[k].active
                        && b.actors()[k].unit_config::<Bard>().is_some_and(|c| {
                            c.mode == 0 && (c.transfer > ratio || c.transfer == ratio && k < i)
                        })
                        && in_cover(b, k, j)
                }) {
                    return;
                }
                let (source, credit) = (damage.source, damage.credit);
                event.reserve(ratio, "transfer", move |b, amount, tags| {
                    b.lose_hp_credited(i, amount, DamageType::True, source, credit, tags);
                });
            });
    }
    if c.flat_reduction > 0. {
        h.on_deploy.on_owned(i, 0, false, |b, _, _| {
            sync_reduction(b, b.hook_owner().unwrap(), None);
        });
        h.on_death.on_owned(i, 0, false, |b, _| {
            sync_reduction(b, b.hook_owner().unwrap(), None);
        });
        h.on_tick.on_owned(i, 0, false, |b, _| {
            sync_reduction(b, b.hook_owner().unwrap(), None);
        });
        h.on_skill_start.on_owned(i, 0, false, |b, i, _| {
            if b.hook_owner() == Some(i) {
                sync_reduction(b, i, None);
            }
        });
        h.on_skill_end.on_owned(i, 0, false, |b, i, _| {
            if b.hook_owner() == Some(i) {
                sync_reduction(b, i, None);
            }
        });
        h.on_damage_hit.on_owned(i, 0, false, |b, j, _| {
            sync_reduction(b, b.hook_owner().unwrap(), Some(j));
        });
        sync_reduction(b, i, None);
    }
    if c.mode == 2 {
        let h = b.hooks_mut();
        h.on_skill_start.on_owned(i, 0, false, |b, i, _| {
            if b.hook_owner() == Some(i) {
                let a = b.actor_mut(i);
                a.put(cast_clock(BLEEDING, 0.95, bleeding));
                a.put(Buff::new(TIDE, Value::Null));
            }
        });
        h.on_before_skill_cleanup.on_owned(i, 0, false, |b, i| {
            if b.hook_owner() == Some(i) {
                let a = b.actor_mut(i);
                a.remove(BLEEDING);
                a.remove(TIDE);
            }
        });
        b.hooks_mut().on_tick.on_owned(i, 0, false, |b, now| {
            let i = b.hook_owner().unwrap();
            tide(b, i, now);
        });
    }
    if c.mode == 0 {
        b.hooks_mut()
            .on_skill_open
            .on_owned(i, 0, false, |b, i, _| {
                if b.hook_owner() == Some(i) {
                    b.actor_mut(i).set_full();
                }
            });
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.on_death_context.on(0, false, |b, j, reason, _, _| {
        let a = &b.actors()[j];
        if reason != DeathReason::Expired || a.unit_config::<Seaborn>().is_none() {
            return;
        }
        let (Some(i), Some(u)) = (a.summon_owner(), a.unit_content()) else {
            return;
        };
        let (tile, cost, wait) = (a.tile(), u.stats.cost, u.stats.respawn_time);
        b.after_effect(wait, false, move |b| return_seaborn(b, i, tile, cost, 0));
    });
}
