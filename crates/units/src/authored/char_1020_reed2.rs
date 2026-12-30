use simcore_engine::engine::{Cadence, First};
use super::*;
use serde_json::json;
use simcore_engine::engine::{
    Attr, Actor, AttackType, Battle, Buff, DamageEvent, HealOptions, StatusEvent,
};

const QUICK: &str = "skcom_quickattack[3]";
const S2: &str = "skchr_reed2_2";
const S3: &str = "skchr_reed2_3";
pub(super) const SKILLS: &[&str] = &[QUICK, S2, S3];
const SCORCH: &str = "reed2:scorch";
const DIFFUSE: &str = "reed2:diffuse";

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
    carriers: Vec<Fireballs>,
}

const BURST_DELAY: f64 = 0.1;

#[derive(Debug, Default)]
struct BurstRound(u32);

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
    if skill.id == S3 {
        unit.skill_attachment = Some(diffuse);
    }
    unit.kit_config = Some(std::sync::Arc::new(Reed {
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
        cooldown: n(bb, "cooldown", 1.5).max(0.1),
        fireball: n(bb, "atk_scale", 1.),
    }));
    Ok(())
}

fn live(a: &Actor) -> bool {
    a.alive && !a.hidden
}

/// A stronger mark replaces the current one. Other applications extend its duration.
fn mark(b: &mut Battle, i: usize, j: usize, key: &str, duration: f64, c: Reed) {
    let source = match holder(b, j, key) {
        Some(source) if !outranks(b, i, source, key) => source,
        _ => {
            clear_mark(b, j, key);
            i
        }
    };
    let mods = if c.scorch_atk != 0. { json!({"atkPct": c.scorch_atk}) } else { Value::Null };
    let mut buff = Buff::new(key, mods);
    buff.source = Some(source);

    buff.left = duration;
    b.actor_mut(j).put_or_extend(buff);
    let fragile = b.actors()[source].unit_config::<Reed>().map_or(0., |c| c.scorch_fragile);
    if fragile > 0. {
        let mut status = StatusEvent::new(Status::ArtsFragile, duration);
        status.value = Some(fragile);
        b.apply_status(Some(source), j, status);
    }
}

fn holder(b: &Battle, j: usize, key: &str) -> Option<usize> {
    b.actors()[j].buff(key).and_then(|v| v.source)
}

fn outranks(b: &Battle, i: usize, held: usize, key: &str) -> bool {
    let rank = |k: usize| {
        let c = b.actors()[k].unit_config::<Reed>().unwrap();
        if key == DIFFUSE { c.burst } else { c.scorch_fragile }
    };
    rank(i) > rank(held)
}

fn clear_mark(b: &mut Battle, j: usize, key: &str) {
    if let Some(source) = holder(b, j, key) {
        b.actor_mut(j).remove(key);
        b.withdraw_strongest(j, Status::ArtsFragile.key(), source);
    }
}

fn diffuse(b: &mut Battle, i: usize, j: usize) {
    let c = *b.actors()[i].unit_config::<Reed>().unwrap();
    if holder(b, j, DIFFUSE).is_none_or(|k| outranks(b, i, k, DIFFUSE)) {
        end_diffuse(b, j);
        clear_mark(b, j, SCORCH);
    }
    mark(b, i, j, DIFFUSE, f64::INFINITY, c);
    let mut dot = Buff::new(&burn(i), Value::Null);
    dot.source = Some(i);
    dot.ticker = Some(Cadence::new(1., First::After(0.2)).ticker(c.dot, tick_scorch));
    b.actor_mut(j).extend_periodic(dot);
}

fn burn(i: usize) -> String {
    format!("reed2:dot:{}", i + 1)
}

/// The mark of S3 goes, and every pulse hung on it.
fn end_diffuse(b: &mut Battle, j: usize) {
    if b.actors()[j].buff(DIFFUSE).is_none() {
        return;
    }
    clear_mark(b, j, DIFFUSE);
    for k in b.ally_indices().collect::<Vec<_>>() {
        b.actor_mut(j).remove(&burn(k));
    }
}

fn put_out(b: &mut Battle, i: usize) {
    for j in 0..b.actors().len() {
        if holder(b, j, DIFFUSE) == Some(i) {
            end_diffuse(b, j);
        }
        b.actor_mut(j).remove(&burn(i));
    }
}

fn start_fireballs(b: &mut Battle, i: usize, c: Reed) {
    let dt = b.dt();
    // Allies whose centre tile is in the grid and who can be selected. Reading another ally's isolated
    // flag also brings its current HP up to date, so the syncing read is used.
    let mut carriers = b
        .allies_in_grid(i)
        .into_iter()
        .filter(|&j| b.actors()[j].is_operator() && live(&b.actors()[j]))
        .collect::<Vec<_>>();
    // S2's fireball picks an ally: ground units first, the latest deployed of them, herself included.
    carriers.sort_by(|&j, &k| {
        b.low_ground(k)
            .cmp(&b.low_ground(j))
            .then_with(|| b.newest_order(j, k))
    });
    carriers.truncate(c.targets);
    let key = format!("reed2:fireball:{}", i + 1);
    let duration = b.actors()[i].time_left();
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
        ready: [start + dt; 3],
    }).collect();
    b.actor_mut(i).content_mut().get_or_default::<ReedState>().carriers = balls;
}

fn tick_fireballs(b: &mut Battle, i: usize, c: Reed) {
    let dt = b.dt();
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
            *ready = now + c.cooldown + 2. * dt;
            let mut damage =
                DamageEvent::classified(
                    Some(i), DamageType::Arts, b.actors()[i].s.atk * c.fireball,
                    DamagePath::Ranged,
                    AttackType::Normal,
                );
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

fn tick_scorch(b: &mut Battle, j: usize, dot: &Buff) {
    let (Some(i), Some(clock)) = (dot.source, dot.ticker) else {
        return;
    };
    let a = &b.actors()[i];
    if live(a) && a.active && live(&b.actors()[j]) {
        let mut damage = DamageEvent::classified(
            Some(i), DamageType::Arts, a.s.atk * clock.data,
            DamagePath::NotApplicable,
            AttackType::Buff,
        );
        damage.is_skill = true;
        damage.tags = vec!["skill", "scorch"];
        b.deal_damage(j, damage);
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
        b.hold_aura_on(i, Watch::ALLIES | Watch::HEALTH, move |b| {
            let on = live(&b.actors()[i])
                && b.injured_allies_in_range(i)
                    .iter()
                    .any(|&j| j != i && b.actors()[j].is_operator());
            b.hold_stats(i, "reed2:corner", on.then(|| [(Attr::DmgDealtMul, c.corner)]));
        });
    });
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
        if skill.id == S2 {
            tick_fireballs(b, i, c);
        }
    });
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        if b.actors()[i].skill_definition().is_some_and(|k| k.id == S3) {
            put_out(b, i);
        }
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
    h.on_death.on_owned(owner, 0, false, |b, i| {
        if b.hook_owner() == Some(i) {
            for j in 0..b.actors().len() {
                clear_mark(b, j, SCORCH);
            }
            put_out(b, i);
        }
    });
    if incantation.is_some() {
        h.on_damage_applied
            .from_unit(owner, 0, false, |b, i, j, d, amount, _| {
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
    h.on_damage_output.from_unit(owner, 0, false, |b, i, j, d, _| {
        let a = &b.actors()[i];
        let Some(c) = a.unit_config::<Reed>().copied() else {
            return;
        };
        let target = &b.actors()[j];
        if !target.is_enemy()
            || !target.alive
            || d.kind == DamageType::Element
            || a.active && a.skill_definition().is_some_and(|s| s.id == S3)
            || d.tags.contains(&"scorch")
        {
            return;
        }
        let p = if a.active { c.skill_prob } else { c.prob };
        if p >= 1. || (p > 0. && b.rng_draw() < p) {
            mark(b, i, j, SCORCH, c.scorch_duration, c);
        }
    });
    h.on_kill_victim.on_owned(owner, 0, false, |b, _, victim| {
        let i = b.hook_owner().unwrap();
        let target = &b.actors()[victim];
        if !target.is_enemy() || holder(b, victim, DIFFUSE) != Some(i) {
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
        // The burst scorches everyone around at once; its damage is a buff's first pulse, BURST_DELAY later. Another
        // burst on the same enemy meanwhile starts that buff again.
        for j in b.centre_foes_in_radius(point, c.radius) {
            if !b.actors()[j].alive {
                continue;
            }
            diffuse(b, i, j);
            let round = &mut b.actor_mut(j).content_mut().get_or_default::<BurstRound>().0;
            *round += 1;
            let round = *round;
            let seq = b.actors()[j].deployment();
            b.after_effect(BURST_DELAY, false, move |b| {
                let target = &b.actors()[j];
                if !target.alive
                    || target.deployment() != seq
                    || target.content.get::<BurstRound>().is_none_or(|held| held.0 != round)
                {
                    return;
                }
                let mut damage =
                    DamageEvent::classified(
                        Some(i), DamageType::Arts, b.actors()[i].s.atk * c.burst,
                        DamagePath::NotApplicable,
                        AttackType::Splash,
                    );
                damage.is_skill = true;
                damage.off_target = true;
                damage.tags = vec!["skill", "scorch"];
                b.deal_damage(j, damage);
            });
        }
    });
    h.on_heal
        .modifier(owner, 0, |b, source, j, amount, _| {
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
