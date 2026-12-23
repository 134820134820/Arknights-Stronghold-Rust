use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DT, DamageEvent, StatusEvent};
use simcore_engine::engine::{EnemyTiles, TileCoverage};
use simcore_model::{grid::Tile, unit_content::DeploymentPosition};
use std::rc::Rc;

const S1: &str = "skcom_assist_cost[3]";
const S2: &str = "skchr_sleach_2";
const S3: &str = "skchr_sleach_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];
const CAMOUFLAGE: &str = "sleach:camou";
// Aura refresh period, aura buff life and the flag's flight time, in seconds.
const INTERVAL: f64 = 0.2;
const AURA_DURATION: f64 = 0.35;
const FLAG_FLIGHT: f64 = 1.;
const STEP_PER_TICK: usize = 8;
const AREA: [[i32; 2]; 9] = [
    [1, -1],
    [1, 0],
    [1, 1],
    [0, -1],
    [0, 0],
    [0, 1],
    [-1, -1],
    [-1, 0],
    [-1, 1],
];

#[derive(Debug)]
struct Saileach {
    total: f64,
    step: f64,
    interval: f64,
    ally: f64,
    enemy: f64,
    discount: f64,
    bonus: f64,
    front: f64,
    camou: bool,
    defense: f64,
    regen: f64,
    upfront: f64,
    strike: f64,
    stun: f64,
    fragile: f64,
    flag_range: Range,
}

#[derive(Debug, Default)]
struct State {
    flag: Option<Tile>,
    receiving: Option<usize>,
    elapsed: f64,
    paid: f64,
    next_dp: f64,
    next_regen: f64,
    regen: f64,
    aura_time: f64,
    covered: Vec<usize>,
    front: Vec<usize>,
    cuts: Vec<(usize, f64)>,
    pending: bool,
    cast: u32,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let talent = &d["namedTalents"][0]["bb"];
    let trait_bb = &d["traitBb"];
    let step_key = if skill.id == S2 {
        "sleach_s_2[cost].cost"
    } else {
        "cost"
    };
    let interval_key = if skill.id == S2 {
        "sleach_s_2[cost].interval"
    } else {
        "interval"
    };
    let flag_range = grid(&d["skill"]["rangeGrid"])
        .filter(|r| !r.is_empty())
        .unwrap_or_else(|| {
            if skill.id == S2 {
                vec![
                    [2, 0],
                    [1, -1],
                    [1, 0],
                    [1, 1],
                    [0, -2],
                    [0, -1],
                    [0, 0],
                    [0, 1],
                    [0, 2],
                    [-1, -1],
                    [-1, 0],
                    [-1, 1],
                    [-2, 0],
                ]
            } else {
                vec![
                    [2, 0],
                    [1, 0],
                    [1, 1],
                    [0, 0],
                    [0, 1],
                    [0, 2],
                    [-1, 0],
                    [-1, 1],
                    [-2, 0],
                ]
            }
        });
    skill.kind = SkillKind::Duration;
    skill.attack.no_attack = true;
    // S1 follows the official auto-cast rule if the data has it, and otherwise casts at full SP.
    if skill.id == S1 && skill.rule != SkillTrigger::Official {
        skill.rule = SkillTrigger::SpFull;
    }
    unit.kit_config = Some(Rc::new(Saileach {
        total: if skill.id == S3 {
            0.
        } else {
            n(bb, "value", 0.)
        },
        step: n(bb, step_key, 1.),
        interval: n(
            &d["skillSteps"],
            interval_key,
            n(bb, interval_key, if skill.id == S2 { 0.75 } else { 0.44 }),
        ),
        ally: n(talent, "sleach_t_1[ally].attack_speed", 0.),
        enemy: n(talent, "sleach_t_1[enemy].attack_speed", 0.),
        discount: n(&d["namedTalents"][1]["bb"], "value", 0.).abs(),
        bonus: n(&d["moduleTalents"], "cost", 0.),
        front: n(trait_bb, "block_cnt", 0.),
        camou: d["moduleActive"] == true
            && d["trait"]
                .as_str()
                .is_some_and(|text| text.contains("迷彩")),
        defense: n(bb, "def", 0.),
        regen: n(bb, "atk_to_hp_recovery_ratio", 0.),
        upfront: if skill.id == S3 {
            n(bb, "cost", 0.)
        } else {
            0.
        },
        strike: n(bb, "atk_scale", 1.),
        stun: n(bb, "stun", 0.),
        fragile: n(bb, "debuff.damage_scale", n(bb, "damage_scale", 1.) - 1.),
        flag_range,
    }));
    unit.init_actor_state = Some(|s| s.insert(State::default()));
    Ok(())
}

fn area_contains(pos: Tile, tile: Tile) -> bool {
    (pos.0 - tile.0).abs() <= 1 && (pos.1 - tile.1).abs() <= 1
}
fn flag_foes(b: &Battle, i: usize, tile: Tile) -> Vec<usize> {
    b.enemies_on_tiles(
        EnemyTiles::Relative {
            origin: tile,
            facing: b.actors()[i].direction(),
            grid: &AREA,
        },
        TileCoverage::Collider,
        true,
    )
}
fn aura(b: &mut Battle, i: usize, ally: f64, enemy: f64) {
    let a = &b.actors()[i];
    let Some(s) = a.content().get::<State>() else {
        return;
    };
    let pos = s.flag.unwrap_or_else(|| a.tile());
    let (friendly, hostile) = if a.alive {
        (
            if ally != 0. {
                b.actors()
                    .iter()
                    .enumerate()
                    .filter_map(|(j, a)| {
                        (a.is_operator() && a.alive && !a.hidden && area_contains(pos, a.tile()))
                            .then_some(j)
                    })
                    .collect::<Vec<_>>()
            } else {
                Vec::new()
            },
            if enemy != 0. {
                flag_foes(b, i, pos)
            } else {
                Vec::new()
            },
        )
    } else {
        (Vec::new(), Vec::new())
    };
    let ally_key = format!("sleach:flag:ally:{}", i + 1);
    let enemy_key = format!("sleach:flag:enemy:{}", i + 1);
    let previous = s.covered.clone();
    for (&j, key, value) in friendly
        .iter()
        .map(|j| (j, &ally_key, ally))
        .chain(hostile.iter().map(|j| (j, &enemy_key, enemy)))
    {
        let a = b.actor_mut(j);
        let mut buff = Buff::new(key, json!({"aspd":value}));
        buff.source = Some(i);
        buff.left = AURA_DURATION.max(
            a.buffs()
                .iter()
                .find(|f| f.key == *key)
                .map_or(0., |f| f.left),
        );
        a.put(buff);
    }
    for j in previous {
        if !friendly.contains(&j) && !hostile.contains(&j) {
            b.actor_mut(j).remove(&ally_key);
            b.actor_mut(j).remove(&enemy_key);
        }
    }
    b.actor_mut(i)
        .content_mut()
        .get_or_default::<State>()
        .covered = friendly.into_iter().chain(hostile).collect();
}

fn s2_effect(b: &mut Battle, i: usize, defense: f64, ratio: f64) {
    let attack = b.actors()[i].attack();
    let Some(s) = b.actor_mut(i).content_mut().get_mut::<State>() else {
        return;
    };
    if s.elapsed + 1e-9 >= s.next_regen {
        s.regen = attack * ratio;
        s.next_regen += 1.;
    }
    let Some(tile) = s.flag else {
        return;
    };
    let (previous, regen) = (s.receiving, s.regen);
    let target = b
        .ally_occupying_tile(tile)
        .filter(|&j| b.actors()[j].is_operator());
    let key = format!("sleach:s2:{}", i + 1);
    if let Some(j) = previous
        && previous != target
    {
        b.actor_mut(j).remove(&key);
    }
    if let Some(j) = target {
        let a = b.actor_mut(j);
        if a.buffs()
            .iter()
            .find(|f| f.key == key)
            .is_none_or(|f| f.mods()["hpRegen"] != regen)
        {
            let mut buff = Buff::new(&key, json!({"defPct":defense,"hpRegen":regen}));
            buff.source = Some(i);
            a.put(buff);
        }
    }
    b.actor_mut(i)
        .content_mut()
        .get_or_default::<State>()
        .receiving = target;
}

fn skill_tile(b: &Battle, i: usize, kind: &str, range: &[[i32; 2]]) -> Tile {
    let owner = &b.actors()[i];
    if kind == S2 {
        return b
            .actors()
            .iter()
            .enumerate()
            .filter(|&(j, a)| {
                j != i
                    && a.is_operator()
                    && a.alive
                    && !a.hidden
                    // An ally under 孤立 cannot be selected.
                    && !a.is_isolated()
                    && b.inside_range(i, j, range)
            })
            .min_by(|&(j, a), &(k, z)| {
                a.hp_ratio()
                    .total_cmp(&z.hp_ratio())
                    .then(a.deployment().cmp(&z.deployment()))
                    .then(j.cmp(&k))
            })
            .map_or_else(|| owner.tile(), |(_, a)| a.tile());
    }
    let Some(enemy) = b.grid_targets(i, range, true).first().copied() else {
        return owner.tile();
    };
    let e = &b.actors()[enemy];
    let origin = owner.tile();
    let tile = e.tile();
    let low = |p| b.battlefield().inside(p) && b.battlefield().low(p);
    let tiles: Vec<_> = range
        .iter()
        .map(|&[r, c]| {
            let (r, c) = match owner.direction() {
                "UP" => (c, -r),
                "LEFT" => (-r, -c),
                "DOWN" => (-c, r),
                _ => (r, c),
            };
            (r + origin.0, c + origin.1)
        })
        .collect();
    if low(tile) && tiles.contains(&tile) {
        return tile;
    }
    tiles
        .into_iter()
        .filter(|&p| low(p) && b.ally_occupying_tile(p).is_none())
        .min_by(|a, z| {
            simcore_model::math::hypot(f64::from(a.1) - e.x, f64::from(a.0) - e.y).total_cmp(
                &simcore_model::math::hypot(f64::from(z.1) - e.x, f64::from(z.0) - e.y),
            )
        })
        .unwrap_or(origin)
}

fn front(b: &mut Battle, i: usize, amount: f64) {
    let tile = b.actors()[i].front_tile();
    // The operator in front must be able to act (not stunned, frozen or asleep).
    let Some(j) = b.ally_occupying_tile(tile).filter(|&j| {
        let a = &b.actors()[j];
        a.is_operator() && a.can_act()
    }) else {
        return;
    };
    let key = format!("sleach:front:{}", i + 1);
    if !b.actors()[j].buffs().iter().any(|f| f.key == key) {
        let mut buff = Buff::new(&key, json!({"blockCnt":amount}));
        buff.source = Some(i);
        b.actor_mut(j).put(buff);
        b.actor_mut(i)
            .content_mut()
            .get_or_default::<State>()
            .front
            .push(j);
    }
}

// BEA-X: gives once when the skill starts, then every 0.2 s until it ends.
fn give_front(b: &mut Battle, i: usize, amount: f64) {
    let cast = b.actors()[i].content().get::<State>().map_or(0, |s| s.cast);
    front(b, i, amount);
    b.every_owned_effect(i, INTERVAL, false, move |b| {
        let a = &b.actors()[i];
        if !a.alive || !a.active || a.content().get::<State>().is_none_or(|s| s.cast != cast) {
            return false;
        }
        front(b, i, amount);
        true
    });
}

fn restore(b: &mut Battle, i: usize) {
    let Some(s) = b.actor_mut(i).content_mut().get_mut::<State>() else {
        return;
    };
    for (j, cut) in std::mem::take(&mut s.cuts) {
        let a = b.actor_mut(j);
        a.set_base_deployment_cost(a.base_deployment_cost() + cut);
    }
}
fn cut(b: &mut Battle, i: usize, j: usize, amount: f64) {
    let target = &b.actors()[j];
    if !target.is_waiting_operator() || target.field_seat() != b.actors()[i].field_seat() || j == i
    {
        return;
    }
    let amount = amount.min(target.base_deployment_cost());
    let s = b.actor_mut(i).content_mut().get_or_default::<State>();
    if amount > 0. && !s.cuts.iter().any(|&(index, _)| index == j) {
        s.cuts.push((j, amount));
        let a = b.actor_mut(j);
        a.set_base_deployment_cost(a.base_deployment_cost() - amount);
    }
}
fn setup_discount(b: &mut Battle, i: usize, discount: f64, bonus: f64) {
    if discount <= 0. && bonus <= 0. {
        return;
    }
    b.hooks_mut().on_deploy.on_owned(i, 0, false, |b, j, _| {
        let Some(i) = b.hook_owner() else {
            return;
        };
        let Some(cfg) = b.actors()[i].unit_config::<Saileach>() else {
            return;
        };
        let (discount, bonus) = (cfg.discount, cfg.bonus);
        if i == j {
            restore(b, i);
            b.actor_mut(i)
                .content_mut()
                .get_or_default::<State>()
                .pending = true;
            for j in 0..b.actors().len() {
                cut(b, i, j, discount);
            }
        } else {
            let a = &b.actors()[j];
            if a.is_operator()
                && a.field_seat() == b.actors()[i].field_seat()
                && !a.is_move_deployment()
                && b.actors()[i]
                    .content()
                    .get::<State>()
                    .is_some_and(|s| s.pending)
            {
                let melee = a
                    .unit_content()
                    .is_some_and(|u| u.deployment_position == Some(DeploymentPosition::Melee));
                restore(b, i);
                b.actor_mut(i)
                    .content_mut()
                    .get_or_default::<State>()
                    .pending = false;
                if melee && bonus > 0. {
                    b.add_dp(i, bonus);
                }
            }
        }
    });
    b.hooks_mut()
        .on_death_context
        .on_owned(i, 0, false, |b, j, _, _, _| {
            let Some(i) = b.hook_owner() else {
                return;
            };
            if i == j {
                restore(b, i);
                b.actor_mut(i)
                    .content_mut()
                    .get_or_default::<State>()
                    .pending = false;
            } else if b.actors()[i]
                .content()
                .get::<State>()
                .is_some_and(|s| s.pending)
                && let Some(cfg) = b.actors()[i].unit_config::<Saileach>()
            {
                cut(b, i, j, cfg.discount);
            }
        });
}

pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, i| {
        let Some(cfg) = b.actors()[i].unit_config::<Saileach>() else {
            return;
        };
        let (ally, enemy, discount, bonus) = (cfg.ally, cfg.enemy, cfg.discount, cfg.bonus);
        let (front_amount, camou) = (cfg.front, cfg.camou);
        if ally != 0. || enemy != 0. {
            b.every_owned_effect(i, INTERVAL, true, move |b| {
                aura(b, i, ally, enemy);
                true
            });
        }
        setup_discount(b, i, discount, bonus);
        // Apply the bearer trait before the kit's
        // own skill-start and skill-end effects.
        let h = b.hooks_mut();
        if front_amount > 0. {
            h.on_skill_start.on_owned(i, 0, false, |b, i, _| {
                if b.hook_owner() == Some(i)
                    && let Some(amount) = b.actors()[i].unit_config::<Saileach>().map(|c| c.front)
                {
                    give_front(b, i, amount);
                }
            });
            h.on_skill_end.on_owned(i, 0, false, |b, i, emits| {
                if !emits || b.hook_owner() != Some(i) {
                    return;
                }
                let previous = std::mem::take(
                    &mut b.actor_mut(i).content_mut().get_or_default::<State>().front,
                );
                let key = format!("sleach:front:{}", i + 1);
                for j in previous {
                    b.actor_mut(j).remove(&key);
                }
            });
        }
        if camou {
            h.on_skill_start.on_owned(i, 0, false, |b, i, _| {
                if b.hook_owner() == Some(i) {
                    let mut effect = Buff::new(CAMOUFLAGE, Value::Null);
                    effect.flags = json!({"camou":true});
                    b.actor_mut(i).put(effect);
                }
            });
            h.on_skill_end.on_owned(i, 0, false, |b, i, emits| {
                if emits && b.hook_owner() == Some(i) {
                    b.actor_mut(i).remove(CAMOUFLAGE);
                }
            });
        }
    });
    h.on_skill_open.on(0, false, |b, i, skill| {
        let a = &b.actors()[i];
        let Some(cfg) = a.unit_config::<Saileach>() else {
            return;
        };
        let tile = if skill.id == S1 {
            None
        } else {
            Some(skill_tile(b, i, &skill.id, &cfg.flag_range))
        };
        let (interval, defense, regen, upfront, stun, damage) = (
            cfg.interval,
            cfg.defense,
            cfg.regen,
            cfg.upfront,
            cfg.stun,
            a.attack() * cfg.strike,
        );
        let s = b.actor_mut(i).content_mut().get_or_default::<State>();
        s.flag = tile;
        s.paid = 0.;
        s.elapsed = 0.;
        s.next_dp = interval;
        s.next_regen = 0.;
        s.aura_time = INTERVAL;
        s.cast += 1;
        if skill.id == S2 {
            s2_effect(b, i, defense, regen);
        }
        if skill.id == S3
            && let Some(tile) = tile
        {
            if upfront > 0. {
                b.add_dp(i, upfront);
            }
            b.after_effect(FLAG_FLIGHT, false, move |b| {
                for target in flag_foes(b, i, tile) {
                    let mut hit = DamageEvent::new(Some(i), DamageType::Phys, damage);
                    hit.is_skill = true;
                    hit.tags = vec!["skill", "sleach:strike"];
                    b.deal_damage(target, hit);
                    if stun > 0. && b.actors()[target].alive {
                        b.status(i, target, Status::Stun, stun);
                    }
                }
            });
        }
    });
    h.on_skill_tick.on_kit::<Saileach>(|b, i, skill| {
        let Some(cfg) = b.actors()[i].unit_config::<Saileach>() else {
            return;
        };
        let (step, interval, total, fragile, defense, regen) = (
            cfg.step,
            cfg.interval,
            cfg.total,
            cfg.fragile,
            cfg.defense,
            cfg.regen,
        );
        let s = b.actor_mut(i).content_mut().get_or_default::<State>();
        s.elapsed += DT;
        let mut pay = 0.;
        if step > 0. && interval > 0. {
            for _ in 0..STEP_PER_TICK {
                if s.elapsed + 1e-9 < s.next_dp || s.paid + step > total + 1e-9 {
                    break;
                }
                s.next_dp += interval;
                s.paid += step;
                pay += step;
            }
        }
        s.aura_time += DT;
        let zone = if skill.id == S3 && s.aura_time + 1e-9 >= INTERVAL {
            s.aura_time = 0.;
            s.flag
        } else {
            None
        };
        if pay > 0. {
            b.add_dp(i, pay);
        }
        if skill.id == S2 {
            s2_effect(b, i, defense, regen);
        }
        if let Some(tile) = zone {
            for j in flag_foes(b, i, tile) {
                for (status, value) in [(Status::Sluggish, None), (Status::Fragile, Some(fragile))]
                {
                    if value.is_some_and(|v| v <= 0.) {
                        continue;
                    }
                    let mut event = StatusEvent::new(status, AURA_DURATION);
                    event.resist_applied = true;
                    event.value = value;
                    b.apply_status(Some(i), j, event);
                }
            }
        }
    });
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        let a = &b.actors()[i];
        let Some(cfg) = a.unit_config::<Saileach>() else {
            return;
        };
        let total = cfg.total;
        let duration = a.skill_definition().map_or(f64::INFINITY, |s| s.duration);
        let alive = a.alive;
        let s = b.actor_mut(i).content_mut().get_or_default::<State>();
        let completed = alive && s.elapsed + 1e-9 >= duration.max(0.01);
        let remaining = total - s.paid;
        let target = s.receiving.take();
        s.flag = None;
        if let Some(j) = target {
            b.actor_mut(j).remove(&format!("sleach:s2:{}", i + 1));
        }
        if completed && remaining > 1e-9 {
            b.add_dp(i, remaining);
        }
    });
}
