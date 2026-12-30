use simcore_engine::engine::{Cadence, Schedule};
use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, HealFilter, StatusEvent};
use simcore_engine::engine::{EnemyTiles, TileCoverage};
use simcore_model::{grid::Tile, unit_content::DeploymentPosition};

const S1: &str = "skcom_assist_cost[3]";
const S2: &str = "skchr_sleach_2";
const S3: &str = "skchr_sleach_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];
const CAMOUFLAGE: &str = "sleach:camou";
// Seconds of the flag's flight, and its grid.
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
    next_dp: Option<Schedule>,
    next_regen: Option<Schedule>,
    regen: f64,
    cuts: Vec<(usize, f64)>,
    pending: bool,
    cast: u32,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    unit.mode_auras = &["sleach:flag"];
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
    unit.kit_config = Some(std::sync::Arc::new(Saileach {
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
fn flag_foes(b: &Battle, facing: &str, tile: Tile) -> Vec<usize> {
    b.enemies_on_tiles(
        EnemyTiles::Relative {
            origin: tile,
            facing,
            grid: &AREA,
        },
        TileCoverage::Collider,
        true,
    )
}
/// Around the flag, else around her: allies gain ASPD and enemies lose it.
fn aura(b: &mut Battle, i: usize, ally: f64, enemy: f64) {
    let a = &b.actors()[i];
    let up = a.alive;
    let pos = a.content().get::<State>().and_then(|s| s.flag).unwrap_or_else(|| a.tile());
    if ally != 0. {
        let all = 0..b.actors().len();
        b.lease_strongest(
            all,
            &format!("sleach:flag:ally:{}", i + 1),
            i,
            ally,
            |b, j| {
                let a = &b.actors()[j];
                up && a.is_operator() && a.alive && !a.hidden && area_contains(pos, a.tile())
            },
            |_, _| json!({"aspd":ally}),
        );
    }
    if enemy != 0. {
        let foes = b.aura_members(
            i,
            "sleach:flag",
            |b, j| {
                let e = &b.actors()[j];
                up && e.is_enemy() && e.alive && !e.hidden && e.body_tiles().any(|tile| area_contains(pos, tile))
            },
            |b, j| !b.actors()[j].is_target_free(),
        );
        b.lease_on(&foes, &format!("sleach:flag:enemy:{}", i + 1), i, enemy, || json!({"aspd":enemy}));
    }
}

/// S3: the enemies around the flag are Sluggish and Fragile.
fn hold_banner(b: &mut Battle, i: usize, fragile: f64) {
    let a = &b.actors()[i];
    let tile = a.content().get::<State>().and_then(|s| s.flag).filter(|_| a.alive && a.active);
    let foes = tile.map_or_else(Vec::new, |tile| flag_foes(b, a.direction(), tile));
    let mut sluggish = StatusEvent::new(Status::Sluggish, 0.);
    sluggish.resist_applied = true;
    let all = 0..b.actors().len();
    b.lease_timed_event(i, all, sluggish, |_, j| foes.contains(&j));
    if fragile > 0. {
        b.lease_status_on(&foes, Status::Fragile, i, fragile);
    }
}

fn s2_effect(b: &mut Battle, i: usize, defense: f64, ratio: f64) {
    let attack = b.actors()[i].attack();
    let Some(s) = b.actor_mut(i).content_mut().get_mut::<State>() else {
        return;
    };
    if s.next_regen.as_mut().is_some_and(|clock| clock.due(s.elapsed)) {
        s.regen = attack * ratio;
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
                a.is_operator()
                    && a.alive
                    && !a.hidden
                    // An ally under 孤立 cannot be selected.
                    && !a.is_isolated()
                    && b.inside_range(i, j, range)
            })
            .map(|(j, _)| j)
            // S2 plants the flag at the ally of the lowest HP ratio, herself included.
            .min_by(|&j, &k| b.heal_order(HealFilter::HpRatioNewestFirst, j, k))
            .map_or_else(|| owner.tile(), |j| b.actors()[j].tile());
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

/// Module X: while her skill is on, the operator in front of her blocks more.
fn hold_front(b: &mut Battle, i: usize, amount: f64) {
    let a = &b.actors()[i];
    let on = a.alive && a.active;
    let key = format!("sleach:front:{}", i + 1);
    let ahead = b.ally_occupying_tile(a.front_tile()).filter(|&j| {
        let a = &b.actors()[j];
        // An operator must be free to receive the flag and may keep it while unable to act.
        on && a.is_operator() && (a.can_act() || a.buffs().iter().any(|f| f.key == key))
    });
    b.lease_on(ahead.as_slice(), &key, i, amount, || json!({"blockCnt":amount}));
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
        let fragile = cfg.fragile;
        if ally != 0. || enemy != 0. {
            b.hold_aura(i, move |b| aura(b, i, ally, enemy));
        }
        if b.actors()[i].skill_definition().is_some_and(|s| s.id == S3) {
            b.hold_aura(i, move |b| hold_banner(b, i, fragile));
        }
        if front_amount > 0. {
            b.hold_aura_on(i, Watch::ANYONE, move |b| hold_front(b, i, front_amount));
        }
        setup_discount(b, i, discount, bonus);
        // Apply the bearer trait before the kit's
        // own skill-start and skill-end effects.
        let h = b.hooks_mut();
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
        let (interval, defense, regen, upfront, stun, scale) = (
            cfg.interval,
            cfg.defense,
            cfg.regen,
            cfg.upfront,
            cfg.stun,
            cfg.strike,
        );
        let s = b.actor_mut(i).content_mut().get_or_default::<State>();
        s.flag = tile;
        s.paid = 0.;
        s.elapsed = 0.;
        s.next_dp = Some(Cadence::delayed(interval).starting(0.));
        s.next_regen = Some(Cadence::immediate(1.).starting(0.));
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
            let facing = b.actors()[i].direction().to_owned();
            let point = (f64::from(tile.1), f64::from(tile.0));
            b.after_projectile("projectile_chr_sleach_s3_2", i, FLAG_FLIGHT, point, true, move |b, shot| {
                for target in flag_foes(b, &facing, tile) {
                    let mut hit = shot.damage(b, DamageType::Phys, scale, DamagePath::Melee, AttackType::Normal);
                    hit.tags = vec!["skill", "sleach:strike"];
                    b.deal_damage(target, hit);
                    if stun > 0. && b.actors()[target].alive {
                        shot.status(b, target, Status::Stun, stun);
                    }
                }
            });
        }
    });
    h.on_skill_tick.on_kit::<Saileach>(|b, i, skill| {
        let dt = b.dt();
        let Some(cfg) = b.actors()[i].unit_config::<Saileach>() else {
            return;
        };
        let (step, interval, total, defense, regen) = (
            cfg.step,
            cfg.interval,
            cfg.total,
            cfg.defense,
            cfg.regen,
        );
        let s = b.actor_mut(i).content_mut().get_or_default::<State>();
        s.elapsed += dt;
        let mut pay = 0.;
        if step > 0. && interval > 0. {
            for _ in 0..STEP_PER_TICK {
                if !s.next_dp.as_mut().is_some_and(|clock| clock.due(s.elapsed)) || s.paid + step > total + 1e-9 {
                    break;
                }
                s.paid += step;
                pay += step;
            }
        }
        if pay > 0. {
            b.add_dp(i, pay);
        }
        if skill.id == S2 {
            s2_effect(b, i, defense, regen);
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
