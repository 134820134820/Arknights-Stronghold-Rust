use simcore_engine::engine::{Cadence, First};
use super::*;
use serde_json::json;
use simcore_engine::engine::{
    AttackType, Battle, Buff, DamageEvent, DeathReason, Flag, SkillActivation,
    stage::COLS,
};
use std::collections::HashSet;

const S1: &str = "skchr_ines_1";
const S2: &str = "skchr_ines_2";
const S3: &str = "skchr_ines_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

#[derive(Clone, Copy, Debug)]
struct Ines {
    s3: bool,
    dp: f64,
    bind: f64,
    steal_atk: f64,
    max_atk: f64,
    move_mul: f64,
    respawn_mul: f64,
    bleed_duration: f64,
    bleed_scale: f64,
    aspd_step: f64,
    max_aspd: f64,
    s3_atk: f64,
    recall_scale: f64,
    recall_width: f64,
    recall_targets: usize,
}

#[derive(Debug, Default)]
struct Shadows {
    woven: HashSet<usize>,
    atk_victims: Vec<usize>,
    aspd_victims: Vec<usize>,
    aspd: f64,
    sentry_keys: Vec<u16>,
    sentry_point: Option<(f64, f64)>,
    first_placement: bool,
    /// On the field only to leave the sentry.
    leaves: bool,
    first_retreat: bool,
}

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t0 = &d["talents"][0]["bb"];
    let t1 = &d["talents"][1]["bb"];
    match s.id.as_str() {
        S1 => {
            s.attack.enabled = true;
            s.kind = if s.charges > 1 {
                SkillKind::Charges
            } else {
                SkillKind::Instant
            };
        }
        S2 => {
            attack_bonus(s, bb);
            s.range = grid(&d["skill"]["rangeGrid"]).filter(|g| !g.is_empty());
        }
        S3 => {
            s.cost = 0.;
            s.sp_type = SpType::None;
            s.rule = SkillTrigger::Never;
        }
        _ => return Err(format!("Ines skill {}", s.id)),
    }
    u.install_owned_hooks = Some(install_ines);
    u.kit_config = Some(std::sync::Arc::new(Ines {
        s3: s.id == S3,
        dp: n(bb, "cost", if s.id == S1 { 2. } else { 1. }),
        bind: n(t0, "duration", 5.),
        steal_atk: n(t0, "steal_atk", 90.),
        max_atk: n(t0, "steal_atk_max", f64::INFINITY),
        move_mul: (1. + n(t1, "move_speed", -0.3)).max(0.),
        respawn_mul: 1. + n(&d["traitBb"], "respawn_time", 0.),
        bleed_duration: n(bb, "bleed_duration", 3.) + 1e-6,
        bleed_scale: n(bb, "bleed_atk_scale", 0.4),
        aspd_step: n(bb, "attack@steal_atk_speed", 5.),
        max_aspd: n(bb, "attack@steal_atk_speed_max", 50.),
        s3_atk: n(bb, "atk", 0.),
        recall_scale: n(bb, "atk_scale", 1.1),
        recall_width: n(bb, "projectile_range", 1.4),
        recall_targets: n(bb, "max_target", 4.).floor().max(1.) as usize,
    }));
    Ok(())
}

fn bleed_tick(b: &mut Battle, j: usize, buff: &Buff) {
    if let (Some(i), Some(clock)) = (buff.source, buff.ticker) {
        let mut damage = DamageEvent::classified(
            Some(i), DamageType::Arts, clock.data,
            DamagePath::NotApplicable,
            AttackType::Buff,
        );
        damage.tags = vec!["skill", "dot"];
        damage.is_skill = true;
        b.deal_damage(j, damage);
    }
}

fn bleed(b: &mut Battle, i: usize, j: usize, c: Ines) {
    b.add_dp(i, c.dp);
    if !b.actors()[j].is_alive() || !b.actors()[j].is_enemy() {
        return;
    }
    // one bleed, at the ATK of the stab that opened it
    let mut buff = Buff::new("ines:bleed", Value::Null);
    buff.left = c.bleed_duration;
    let held = b.actors()[j].buffs().iter().find(|held| held.key == buff.key);
    buff.source = held.and_then(|held| held.source).or(Some(i));
    buff.ticker = Some(Cadence::new(1., First::After(0.9)).ticker(b.actors()[i].attack() * c.bleed_scale, bleed_tick));
    b.actor_mut(j).extend_periodic(buff);
}

fn clear_aspd(b: &mut Battle, i: usize) {
    let shadows = b.actor_mut(i).content_mut().get_or_default::<Shadows>();
    shadows.aspd = 0.;
    let victims = std::mem::take(&mut shadows.aspd_victims);
    let key = format!("ines:aspd:{}", i + 1);
    for j in victims {
        b.actor_mut(j).remove(&key);
    }
    b.actor_mut(i).remove("ines:aspdGain");
}

fn steal_aspd(b: &mut Battle, i: usize, j: usize, c: Ines) {
    let a = &b.actors()[j];
    if !a.is_alive() || !a.is_enemy() {
        return;
    }
    let shadows = b.actor_mut(i).content_mut().get_or_default::<Shadows>();
    let room = c.max_aspd - shadows.aspd;
    if room <= 0. {
        return;
    }
    let step = c.aspd_step.min(room);
    shadows.aspd += step;
    let gain = shadows.aspd;
    if !shadows.aspd_victims.contains(&j) {
        shadows.aspd_victims.push(j);
    }
    let key = format!("ines:aspd:{}", i + 1);
    let old = b.actors()[j]
        .buffs()
        .iter()
        .find(|f| f.key == key)
        .map_or(0., |f| n(f.mods(), "aspd", 0.));
    let mut buff = Buff::new(&key, json!({"aspd": old - step}));
    buff.source = Some(i);
    b.actor_mut(j).put(buff);
    b.actor_mut(i)
        .put(Buff::new("ines:aspdGain", json!({"aspd": gain})));
}

fn refresh_atk(b: &mut Battle, i: usize, c: Ines) {
    let mut victims = std::mem::take(
        &mut b
            .actor_mut(i)
            .content_mut()
            .get_or_default::<Shadows>()
            .atk_victims,
    );
    victims.retain(|&j| b.actors()[j].is_alive());
    let gain = (c.steal_atk * victims.len() as f64).min(c.max_atk);
    let a = b.actor_mut(i);
    a.content_mut().get_or_default::<Shadows>().atk_victims = victims;
    if a.is_alive() {
        if gain > 0. {
            a.put(Buff::new("ines:atkGain", json!({"atkFlat": gain})));
        } else {
            a.remove("ines:atkGain");
        }
    }
}

fn weave(b: &mut Battle, i: usize, j: usize, c: Ines) {
    if !b
        .actor_mut(i)
        .content_mut()
        .get_or_default::<Shadows>()
        .woven
        .insert(j)
        || !b.actors()[j].is_alive()
    {
        return;
    }
    b.status(i, j, Status::Bind, c.bind);
    let mut buff = Buff::new(
        &format!("ines:atkSteal:{}", i + 1),
        json!({"atkFlat": -c.steal_atk}),
    );
    buff.source = Some(i);
    b.actor_mut(j).put(buff);
    b.actor_mut(i)
        .content_mut()
        .get_or_default::<Shadows>()
        .atk_victims
        .push(j);
    refresh_atk(b, i, c);
}

fn sentry_aura(b: &mut Battle, i: usize, c: Ines) {
    let a = &b.actors()[i];
    let mut keys = a
        .content
        .get::<Shadows>()
        .filter(|_| !a.is_removed())
        .map_or_else(Vec::new, |s| s.sentry_keys.clone());
    if a.is_alive() && !a.is_hidden() {
        keys.extend_from_slice(a.range_keys());
    }
    let key = format!("ines:sentry:{}", i + 1);
    let foes = b.spawned_indices();
    b.lease_aura(
        foes,
        &key,
        None,
        Some(i),
        |b, j| {
            let e = &b.actors()[j];
            e.is_enemy() && e.is_alive() && !e.is_hidden() && b.body_in_keys(j, &keys)
        },
        || {
            let mut buff = Buff::new(&key, json!({"moveMul": c.move_mul}));
            buff.flags = json!({"reveal": true});
            buff.source = Some(i);
            buff
        },
    );
}

// S3 recalls the shadow sentry, if one is out, at the spell point. The ATK bonus is on from the start of the
// cast.
fn recall(b: &mut Battle, i: usize, c: Ines) {
    let shadow = b.actor_mut(i).content_mut().get_or_default::<Shadows>();
    let Some((ax, ay)) = shadow.sentry_point.take() else {
        return;
    };
    shadow.sentry_keys.clear();
    let (bx, by) = b.actors()[i].position();
    let (dx, dy) = (bx - ax, by - ay);
    let length_sq = dx * dx + dy * dy;
    let mut hits = Vec::new();
    for (j, e) in b.actors().iter().enumerate() {
        if !e.is_enemy()
            || !e.is_alive()
            || e.is_hidden()
            || [Flag::Untargetable, Flag::Invulnerable, Flag::Sleep].into_iter().any(|flag| e.flag(flag))
        {
            continue;
        }
        let (x, y) = e.position();
        let t = if length_sq > 1e-9 {
            (((x - ax) * dx + (y - ay) * dy) / length_sq).clamp(0., 1.)
        } else {
            0.
        };
        let (x, y) = (ax + t * dx, ay + t * dy);
        if e.overlaps_circle(x, y, c.recall_width) {
            hits.push((j, t, e.body_distance(x, y)));
        }
    }
    hits.sort_by(|a, z| {
        a.1.total_cmp(&z.1)
            .then_with(|| a.2.total_cmp(&z.2))
            .then(a.0.cmp(&z.0))
    });
    let amount = b.actors()[i].attack() * c.recall_scale;
    for (j, _, _) in hits.into_iter().take(c.recall_targets) {
        let mut damage = DamageEvent::classified(
            Some(i), DamageType::Phys, amount,
            DamagePath::Ranged,
            AttackType::Normal,
        );
        damage.is_skill = true;
        damage.tags = vec!["skill", "sentryRecall"];
        b.deal_damage(j, damage);
    }
}

fn install_ines(b: &mut Battle, owner: usize) {
    let c = *b.actors()[owner].unit_config::<Ines>().unwrap();
    let h = b.hooks_mut();
    h.on_damaged
        .from_unit(owner, 0, false, |b, i, j, kind, _, _, _| {
            if kind != DamageType::Element
                && b.actors()[j].is_enemy()
                && b.actors()[i].is_alive()
            {
                weave(b, i, j, *b.actors()[i].unit_config::<Ines>().unwrap());
            }
        });
    h.on_death_context
        .on_owned(owner, 0, false, |b, j, _, _, _| {
            let i = b.hook_owner().unwrap();
            if b.actors()[j].is_enemy()
                && b.actors()[i]
                    .content
                    .get::<Shadows>()
                    .is_some_and(|s| s.atk_victims.contains(&j))
            {
                refresh_atk(b, i, *b.actors()[i].unit_config::<Ines>().unwrap());
            }
            if i == j {
                let s = b.actor_mut(i).content_mut().get_or_default::<Shadows>();
                s.woven.clear();
                for j in std::mem::take(&mut s.atk_victims) {
                    b.actor_mut(j).remove(&format!("ines:atkSteal:{}", i + 1));
                }
            }
        });
    h.on_death_context
        .on_owned(owner, 20, false, |b, i, reason, _, _| {
            if b.hook_owner() == Some(i) && reason != DeathReason::Expired {
                let keys = b
                    .base_range_tiles_of(i)
                    .map(|(r, c)| (r * COLS + c) as u16)
                    .collect();
                b.actor_mut(i)
                    .content_mut()
                    .get_or_default::<Shadows>()
                    .sentry_keys = keys;
            }
        });
    b.hold_aura_on(owner, Watch::ANYONE, move |b| sentry_aura(b, owner, c));
    if c.s3 {
        b.hooks_mut()
            .on_deploy
            .on_owned(owner, 0, false, |b, i, _| {
                if b.hook_owner() != Some(i) || b.actors()[i].is_move_deployment() {
                    return;
                }
                let state = b.actor_mut(i).content_mut().get_or_default::<Shadows>();
                if state.first_placement {
                    b.activate_ready_skill(i, SkillActivation::Explicit);
                } else {
                    state.first_placement = true;
                    state.leaves = true;
                }
            });
        // S3: her first placement only leaves the sentry. She withdraws at the end of her entrance.
        b.hooks_mut()
            .on_located
            .on_owned(owner, 0, false, |b, i, _| {
                if b.hook_owner() != Some(i) {
                    return;
                }
                let state = b.actor_mut(i).content_mut().get_or_default::<Shadows>();
                if state.leaves {
                    b.retreat(i, DeathReason::Retreat, false, false);
                }
            });
        let h = b.hooks_mut();
        h.on_death_context
            .on_owned(owner, 20, false, |b, i, reason, _, _| {
                if b.hook_owner() == Some(i) && reason != DeathReason::Expired {
                    let point = b.actors()[i].position();
                    b.actor_mut(i)
                        .content_mut()
                        .get_or_default::<Shadows>()
                        .sentry_point = Some(point);
                }
            });
        // Leaving the sentry allows immediate redeployment at the same cost.
        h.on_death_context
            .on_owned(owner, -20, false, |b, i, _, _, _| {
                if b.hook_owner() == Some(i) {
                    let now = b.time();
                    let a = b.actor_mut(i);
                    if std::mem::take(&mut a.content_mut().get_or_default::<Shadows>().leaves) {
                        a.scale_redeployment_delay(now, 0.);
                        a.forgive_recycle();
                    }
                }
            });
        h.on_damaged
            .from_unit(owner, 0, false, |b, i, j, kind, amount, _, _| {
                let a = &b.actors()[i];
                if kind != DamageType::Element
                    && amount > 0.
                    && b.actors()[j].is_enemy()
                    && a.active
                    && a.time_left() > 0.
                {
                    b.add_dp(i, a.unit_config::<Ines>().unwrap().dp);
                }
            });
    }
    let h = b.hooks_mut();
    if c.respawn_mul != 1. {
        h.on_death_context
            .on_owned(owner, 0, false, |b, i, _, _, _| {
                if b.hook_owner() != Some(i) || !b.actors()[i].redeployment_at().is_finite() {
                    return;
                }
                let s = b.actor_mut(i).content_mut().get_or_default::<Shadows>();
                if !s.first_retreat && !s.leaves {
                    s.first_retreat = true;
                    let now = b.time();
                    let mul = b.actors()[i].unit_config::<Ines>().unwrap().respawn_mul;
                    b.actor_mut(i).scale_redeployment_delay(now, mul.max(0.));
                }
            });
    }
    h.on_skill_open.on_owned(owner, 0, false, |b, i, s| {
        if b.hook_owner() != Some(i) {
            return;
        }
        if s.id != S2 || b.actors()[i].unit_config::<Ines>().is_none() {
            return;
        }
        let key = format!("skill:{}", i + 1);
        let mut buff = b.actors()[i]
            .buffs()
            .iter()
            .find(|f| f.key == key)
            .cloned()
            .unwrap_or_else(|| Buff::new(&key, Value::Null));
        buff.flags = json!({"stealth": true});
        b.actor_mut(i).put(buff);
    });
    h.on_skill_open.on_owned(owner, 0, false, |b, i, s| {
        if b.hook_owner() != Some(i) {
            return;
        }
        if let Some(c) = b.actors()[i].unit_config::<Ines>().copied() {
            match s.id.as_str() {
                S2 => clear_aspd(b, i),
                S3 => b
                    .actor_mut(i)
                    .put(Buff::new("ines:s3", json!({"atkPct": c.s3_atk}))),
                _ => {}
            }
        }
    });
    h.on_skill_spell.on_owned(owner, 0, false, |b, i, s| {
        if b.hook_owner() == Some(i)
            && s.id == S3
            && let Some(c) = b.actors()[i].unit_config::<Ines>().copied()
        {
            recall(b, i, c);
        }
    });
    h.on_attack.on_owned(owner, 0, false, |b, i, _, skill, _| {
        if b.hook_owner() != Some(i) {
            return;
        }
        if skill
            && let Some(c) = b.actors()[i].unit_config::<Ines>()
            && b.actors()[i].skill_definition().is_some_and(|s| s.id == S2)
        {
            b.add_dp(i, c.dp);
        }
    });
    h.on_attack_buffs
        .on_owned(owner, 0, false, |b, i, j, impact| {
            if b.hook_owner() != Some(i) {
                return;
            }
            let a = &b.actors()[i];
            if let Some(c) = a.unit_config::<Ines>().copied()
                && let Some(s) = a.skill_definition()
            {
                match s.id.as_str() {
                    S1 if impact.is_skill() => bleed(b, i, j, c),
                    S2 if a.active => steal_aspd(b, i, j, c),
                    _ => {}
                }
            }
        });
    h.on_before_skill_cleanup.on_owned(owner, 0, false, |b, i| {
        if b.hook_owner() != Some(i) {
            return;
        }
        if b.actors()[i].unit_config::<Ines>().is_some() {
            match b.actors()[i].skill_definition().map(|s| s.id.as_str()) {
                Some(S2) => clear_aspd(b, i),
                Some(S3) => b.actor_mut(i).remove("ines:s3"),
                _ => {}
            }
        }
    });
}
