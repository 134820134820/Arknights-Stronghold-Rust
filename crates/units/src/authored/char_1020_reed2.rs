use super::*;
use serde_json::json;
use simcore_engine::engine::{
    Actor, AttackType, Battle, Buff, DT, DamageEvent, HealOptions, StatusEvent,
};
use std::rc::Rc;

const QUICK: &str = "skcom_quickattack[3]";
const S2: &str = "skchr_reed2_2";
const S3: &str = "skchr_reed2_3";
pub(super) const SKILLS: &[&str] = &[QUICK, S2, S3];
const SCORCH: &str = "reed2:scorch";

#[derive(Clone, Copy, Debug)]
struct Reed {
    prob: f64,
    skill_prob: f64,
    scorch_duration: f64,
    scorch_atk: f64,
    scorch_fragile: f64,
    dot: f64,
    burst: f64,
    radius: f64,
    reflect: f64,
    heal_boost: f64,
    incantation: Option<f64>,
    corner: f64,
    targets: usize,
    cooldown: f64,
    fireball: f64,
}

#[derive(Debug, Default)]
struct ReedState {
    elapsed: f64,
    carriers: Vec<Fireballs>,
}

#[derive(Debug)]
struct Fireballs {
    carrier: usize,
    deployment: u32,
    start: f64,
    ready: [f64; 3],
}

struct Fireball;

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    let targets = n(bb, "max_target", 1.).max(1.) as usize;
    if skill.id == QUICK {
        attack_bonus(skill, bb);
        push_mod(&mut skill.mods, "aspd", n(bb, "attack_speed", 0.));
    } else if skill.id == S2 {
        let duration = n(bb, "projectile_life_time", 0.);
        if duration > 0. {
            skill.duration = duration;
        }
    } else {
        // Her own ATK bonus is the first plain or skill-prefixed `atk`, excluding `talent@` keys.
        let atk = bb
            .as_object()
            .and_then(|bb| {
                bb.iter().find(|(k, _)| {
                    !k.starts_with("talent@") && (*k == "atk" || k.ends_with(".atk"))
                })
            })
            .and_then(|(_, v)| v.as_f64())
            .unwrap_or(0.);
        push_mod(&mut skill.mods, "atkPct", atk);
        skill.max_targets = Some(targets);
    }
    // S2's incantation listener honours the carrier on this damage instance.
    let incantation = if skill.id == S2
        && let Some(TraitBehavior::Incantation { ratio }) = unit.profile.trait_behavior
    {
        unit.profile.trait_behavior = None;
        Some(ratio)
    } else {
        None
    };
    let prob = n(t0, "prob", 0.);
    unit.install_owned_hooks = Some(install_owned);
    unit.kit_config = Some(Rc::new(Reed {
        prob,
        skill_prob: n(bb, "talent@prob", prob),
        scorch_duration: n(t0, "duration", 6.),
        scorch_atk: n(t0, "atk", 0.),
        scorch_fragile: n(t0, "damage_scale", 1.) - 1.,
        dot: n(bb, "talent@s3_atk_scale", 0.),
        burst: n(bb, "talent@aoe_scale", 0.),
        radius: n(bb, "talent@range_radius", 1.7),
        reflect: n(t1, "scale", 0.),
        heal_boost: n(t1, "heal_scale", 1.),
        incantation,
        corner: n(&d["moduleTalents"], "damage_scale", 1.),
        targets,
        cooldown: n(bb, "cooldown", 1.5).max(0.1) + 2. * DT,
        fireball: n(bb, "atk_scale", 1.),
    }));
    Ok(())
}

fn live(a: &Actor) -> bool {
    a.alive && !a.hidden
}

fn scorch(b: &mut Battle, i: usize, j: usize, c: Reed) {
    if !b.actors()[j].alive {
        return;
    }
    let a = &b.actors()[i];
    // While her skill is active, the scorch lasts as long as the skill has left.
    let duration = if a.active {
        a.time_left.max(0.1)
    } else {
        c.scorch_duration
    };
    let old = b.actors()[j].buffs.iter().find(|v| v.key == SCORCH);
    let mods = if c.scorch_atk != 0. {
        json!({"atkPct": c.scorch_atk})
    } else {
        old.map_or(Value::Null, |v| v.mods().clone())
    };
    let mut buff = Buff::new(SCORCH, mods);
    // A refresh extends the scorch but keeps its first source.
    buff.source = old.map_or(Some(i), |v| v.source);
    buff.left = old.map_or(duration, |v| duration.max(v.left));
    b.actor_mut(j).put(buff);
    if c.scorch_fragile > 0. {
        let mut status = StatusEvent::new(Status::ArtsFragile, duration);
        status.value = Some(c.scorch_fragile);
        b.apply_status(Some(i), j, status);
    }
}

fn start_fireballs(b: &mut Battle, i: usize, c: Reed) {
    // Allies whose centre tile is in the grid and who can be selected. Reading another ally's isolated
    // flag also brings its current HP up to date, so the syncing read is used.
    let mut carriers = b
        .allies_in_grid(i)
        .into_iter()
        .filter(|&j| b.actors()[j].is_operator() && live(&b.actors()[j]))
        .collect::<Vec<_>>();
    carriers.sort_by(|&j, &k| {
        let (a, z) = (&b.actors()[j], &b.actors()[k]);
        (i == j)
            .cmp(&(i == k))
            .then_with(|| b.low_ground(k).cmp(&b.low_ground(j)))
            .then_with(|| a.hp_ratio().total_cmp(&z.hp_ratio()))
            .then_with(|| a.deployment().cmp(&z.deployment()))
    });
    carriers.truncate(c.targets);
    let key = format!("reed2:fireball:{}", i + 1);
    let duration = b.actors()[i].time_left;
    for &j in &carriers {
        let mut buff = Buff::new(&key, Value::Null);
        buff.left = duration;
        buff.source = Some(i);
        b.actor_mut(j).put(buff);
    }
    // The three projectiles spawn on frame six and can hit from frame seven.
    let start = b.time();
    let balls = carriers.into_iter().map(|carrier| Fireballs {
        carrier,
        deployment: b.actors()[carrier].deployment(),
        start,
        ready: [start + DT; 3],
    }).collect();
    b.actor_mut(i).content_mut().get_or_default::<ReedState>().carriers = balls;
}

fn tick_fireballs(b: &mut Battle, i: usize, c: Reed) {
    let mut carriers = std::mem::take(
        &mut b.actor_mut(i).content_mut().get_or_default::<ReedState>().carriers,
    );
    let now = b.time();
    for balls in &mut carriers {
        let ally = balls.carrier;
        if !live(&b.actors()[ally]) || b.actors()[ally].deployment() != balls.deployment {
            continue;
        }
        // The fireballs orbit at 150 degrees/s on a fixed radius and hit ground enemies only. Each ball
        // keeps moving during its own cooldown, including while out of contact.
        let phase = (now - balls.start) * 150_f64.to_radians();
        for (slot, ready) in balls.ready.iter_mut().enumerate() {
            if now + 1e-9 < *ready || !live(&b.actors()[ally]) || !b.actors()[i].active {
                continue;
            }
            let angle = phase + std::f64::consts::TAU * slot as f64 / 3.;
            let Some(j) = orbit_contact(b, b.actors()[ally].position(), 0.5, angle, 0.6, true) else {
                continue;
            };
            *ready = now + c.cooldown;
            let mut damage =
                DamageEvent::new(Some(i), DamageType::Arts, b.actors()[i].s.atk * c.fireball);
            damage.is_skill = true;
            damage.tags = vec!["skill", "fireball"];
            damage.mark::<Fireball>(ally);
            b.deal_damage(j, damage);
        }
    }
    if b.actors()[i].active {
        b.actor_mut(i).content_mut().get_or_default::<ReedState>().carriers = carriers;
    }
}

fn tick_scorch(b: &mut Battle, i: usize, c: Reed) {
    let elapsed = &mut b
        .actor_mut(i)
        .content_mut()
        .get_or_default::<ReedState>()
        .elapsed;
    *elapsed += DT;
    // S3 deals one pulse per second.
    if *elapsed + 1e-9 < 1. {
        return;
    }
    *elapsed -= 1.;
    if c.dot > 0. {
        for j in 0.. {
            let Some(target) = b.actors().get(j) else {
                break;
            };
            if target.is_enemy() && live(target) && target.buffs.iter().any(|v| v.key == SCORCH) {
                let mut damage =
                    DamageEvent::new(Some(i), DamageType::Arts, b.actors()[i].s.atk * c.dot);
                damage.is_skill = true;
                damage.tags = vec!["skill", "scorch"];
                b.deal_damage(j, damage);
            }
        }
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, i| {
        let Some(c) = b.actors()[i]
            .unit_config::<Reed>()
            .copied()
            .filter(|c| c.corner > 1.)
        else {
            return;
        };
        // The module's check: she deals more damage while another operator in range is injured.
        b.every_owned_effect(i, 0.25, false, move |b| {
            if live(&b.actors()[i])
                && b.injured_allies_in_range(i)
                    .iter()
                    .any(|&j| j != i && b.actors()[j].is_operator())
            {
                let mut buff = Buff::new("reed2:corner", json!({"dmgDealtMul": c.corner}));
                buff.left = 0.4;
                b.actor_mut(i).put(buff);
            }
            true
        });
    });
    h.on_skill_open.on(0, false, |b, i, skill| {
        if skill.id == S3 && b.actors()[i].unit_config::<Reed>().is_some() {
            b.actor_mut(i)
                .content_mut()
                .get_or_default::<ReedState>()
                .elapsed = 0.
        }
    });
    // S2 picks its allies and hands out the fireballs when its spell lands, not at the cast's start.
    h.on_skill_spell.on(0, false, |b, i, skill| {
        if skill.id == S2
            && let Some(c) = b.actors()[i].unit_config::<Reed>().copied()
        {
            start_fireballs(b, i, c);
        }
    });
    h.on_skill_tick.on_kit::<Reed>(|b, i, skill| {
        let Some(c) = b.actors()[i].unit_config::<Reed>().copied() else {
            return;
        };
        match skill.id.as_str() {
            S2 => tick_fireballs(b, i, c),
            S3 => tick_scorch(b, i, c),
            _ => {}
        }
    });
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        if b.actors()[i]
            .unit_config::<Reed>()
            .is_some_and(|c| c.incantation.is_some())
        {
            let carriers = std::mem::take(
                &mut b
                    .actor_mut(i)
                    .content_mut()
                    .get_or_default::<ReedState>()
                    .carriers,
            );
            let key = format!("reed2:fireball:{}", i + 1);
            for balls in carriers {
                b.actor_mut(balls.carrier).remove(&key);
            }
        }
    });
}

fn install_owned(b: &mut Battle, owner: usize) {
    let incantation = b.actors()[owner].unit_config::<Reed>().unwrap().incantation;
    let h = b.hooks_mut();
    if incantation.is_some() {
        h.on_damage_applied
            .on_owned(owner, 0, false, |b, j, d, amount, _| {
                let i = b.hook_owner().unwrap();
                if d.source != Some(i) {
                    return;
                }
                let Some(ratio) = b.actors()[i]
                    .unit_config::<Reed>()
                    .and_then(|c| c.incantation)
                else {
                    return;
                };
                if !b.actors()[i].alive || !b.actors()[j].is_enemy() {
                    return;
                }
                let ally = if d.tags.contains(&"fireball") {
                    (0..b.actors().len()).find(|&j| d.marked_by::<Fireball>(j))
                } else {
                    b.lowest_hp_ally_in_range(i)
                };
                if let Some(ally) = ally {
                    b.heal_with_options(
                        i,
                        ally,
                        amount * ratio,
                        HealOptions {
                            self_heal: false,
                            tags: Some(&["incantation"]),
                            ..HealOptions::SELF
                        },
                    );
                }
            });
    }
    h.on_damage_taken.on_owned(owner, 0, false, |b, j, d, _| {
        let i = b.hook_owner().unwrap();
        if d.source != Some(i) {
            return;
        }
        let a = &b.actors()[i];
        let Some(c) = a.unit_config::<Reed>().copied() else {
            return;
        };
        let target = &b.actors()[j];
        if !target.is_enemy()
            || !target.alive
            || d.kind == DamageType::Element
            || d.tags.contains(&"scorch")
        {
            return;
        }
        let p = if a.active { c.skill_prob } else { c.prob };
        if p >= 1. || (p > 0. && b.rng_draw() < p) {
            scorch(b, i, j, c);
        }
    });
    h.on_kill_victim.on_owned(owner, 0, false, |b, _, victim| {
        let i = b.hook_owner().unwrap();
        let target = &b.actors()[victim];
        if !target.is_enemy() || !target.buffs.iter().any(|v| v.key == SCORCH) {
            return;
        }
        let point = target.position();
        let a = &b.actors()[i];
        let Some(c) = a
            .unit_config::<Reed>()
            .copied()
            .filter(|c| live(a) && a.active && c.burst > 0.)
        else {
            return;
        };
        // Zero-delay scheduling prevents chained kills from nesting the damage hook.
        b.after_effect(0., false, move |b| {
            if !live(&b.actors()[i]) {
                return;
            }
            let foes = b.centre_foes_in_radius(point, c.radius);
            for j in foes {
                if b.actors()[j].alive {
                    let mut damage =
                        DamageEvent::new(Some(i), DamageType::Arts, b.actors()[i].s.atk * c.burst);
                    damage.is_skill = true;
                    damage.attack_type = AttackType::Splash;
                    damage.off_target = true;
                    damage.tags = vec!["skill", "scorch"];
                    b.deal_damage(j, damage);
                    scorch(b, i, j, c);
                }
            }
        });
    });
    h.on_heal
        .on_owned(owner, 0, false, |b, source, j, amount, _| {
            let i = b.hook_owner().unwrap();
            if source != Some(i) || i == j {
                return;
            }
            let Some(c) = b.actors()[i].unit_config::<Reed>().copied() else {
                return;
            };
            *amount *= c.heal_boost;
            if c.reflect > 0. && *amount > 0. {
                b.heal_with_options(i, i, *amount * c.reflect, HealOptions::SELF);
            }
        });
}
