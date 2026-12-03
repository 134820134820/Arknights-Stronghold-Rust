// server/sim/content/kits/ops/chess_char_6_04-skadi2.js — skadi2.
use super::*;
use crate::professions::{allies_in_grid, bard_regen};
use radian::{NoInspire, inspire};
use serde_json::json;
use simcore_engine::engine::{
    Battle, Buff, DamageEvent, DeathReason, FixedDamageReduction, SpGainOptions, SpSource,
};
use simcore_model::grid::Tile;
use std::rc::Rc;

pub(super) const SKILLS: &[&str] = &["skchr_skadi2_1", "skchr_skadi2_2", "skchr_skadi2_3"];
const SEABORN: &str = "token_10017_skadi2_dedant";
const PULSE: f64 = 0.5;
const HOLD: f64 = 0.75;
// kits/shared/tier5.js ABYSSAL_VERSION.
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

fn pulse(b: &mut Battle, i: usize, c: Bard, n: usize) {
    let forbidden: Vec<_> = b.actors()[i]
        .buffs()
        .iter()
        .rev()
        .filter(|f| {
            f.key == "inspire" || f.key.starts_with("inspire:") || f.key.ends_with(":inspire")
        })
        .map(|f| f.seq)
        .collect();
    for f in forbidden {
        b.actor_mut(i).remove_by_seq(f);
    }
    let tokens = seaborns(b, i);
    let allies = covered(b, i, &tokens);
    let a = &b.actors()[i];
    let (atk, def, active) = (a.attack(), a.defense(), a.active);
    if active && c.mode == 2 {
        // char_1012_skadi2 mode S3 has no HealAura (its generalAbilities are empty): the trait regen she gave
        // leaves every ally as soon as S3 runs, instead of running out its hold time.
        let key = format!("trait:bard:{}", i + 1);
        for j in 0..b.actors().len() {
            if b.actors()[j].buffs().iter().any(|f| f.key == key) {
                b.actor_mut(j).remove(&key);
            }
        }
    }
    if active && c.mode != 0 {
        for &j in &allies {
            if j == i {
                continue;
            }
            inspire(b, j, atk * c.inspire_atk, i, 0, HOLD);
            if c.mode == 1 {
                inspire(b, j, def * c.inspire_def, i, 1, HOLD);
            }
        }
        if c.mode == 2 {
            if n % 2 == 0 {
                if atk * c.tide_atk > 0. {
                    for src in std::iter::once(i).chain(tokens) {
                        for j in b.range_targets_in_index_order(src, false) {
                            let mut hit =
                                DamageEvent::new(Some(i), DamageType::True, atk * c.tide_atk);
                            hit.is_skill = true;
                            hit.tags.extend(["skill", "tide"]);
                            b.deal_damage(j, hit);
                        }
                    }
                }
                // skchr_skadi2_3 "特性变为自身每秒流失{hp_ratio}生命": a plain HP loss with no floor, so it can take
                // her down (no undying node in the skill or character prefab).
                let loss = b.actors()[i].max_hp() * c.tide_loss;
                if loss > 0. {
                    b.lose_hp(i, loss, Some(i), &[]);
                }
            }
            return;
        }
    }
    let value = atk
        * if active {
            c.skill_regen
        } else {
            c.normal_regen
        };
    for j in allies {
        bard_regen(b, i, j, value, HOLD);
    }
}

fn predator(b: &mut Battle, i: usize, c: Bard) {
    let tokens = seaborns(b, i);
    let allies = covered(b, i, &tokens);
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
    let c = *b.actors()[i].unit_config::<Bard>().unwrap();
    b.actor_mut(i).content_mut().insert(NoInspire);
    b.set_skill_trigger_areas(i, seaborns, true, None);
    let mut n = 0;
    b.every_owned_effect(i, PULSE, false, move |b| {
        if up(b, i) {
            n += 1;
            pulse(b, i, c, n);
        }
        true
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
