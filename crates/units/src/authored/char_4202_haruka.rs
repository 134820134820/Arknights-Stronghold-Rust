use simcore_engine::engine::First;
use simcore_engine::engine::Schedule;
use simcore_engine::engine::Cadence;
use super::*;
use serde_json::json;
use simcore_engine::engine::{
    AttackType, Battle, Buff, DamageEvent, Flag, HealFilter, RadiusOrder, SpGainOptions,
    SpSource, StatusEvent,
};
use std::collections::HashMap;

pub(super) const SKILLS: &[&str] = &["skchr_haruka_1", "skchr_haruka_2", "skchr_haruka_3"];
const BUBBLE: &str = "haruka:bubble";

#[derive(Clone, Copy, Debug)]
struct Haruka {
    mode: usize,
    shelter: f64,
    shelter_scale: f64,
    bubbles: usize,
    extra_bubbles: usize,
    delay: f64,
    heal: f64,
    prob: f64,
    sp: f64,
    first_atk: f64,
    endless_atk: f64,
    retaliate: f64,
    retaliate_count: usize,
    retaliate_radius: f64,
    float: f64,
    dot_scale: f64,
    dot_interval: f64,
}

#[derive(Clone, Copy, Debug)]
struct Bubble {
    seq: u64,
    attack: f64,
    breaking: bool,
}

#[derive(Debug, Default)]
struct Uses(u32);

#[derive(Debug, Default)]
struct FloatAttack(HashMap<usize, (f64, Schedule)>);

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let b = &d["skill"]["bb"];
    let t = &d["namedTalents"][0]["bb"];
    let t2 = &d["namedTalents"][1]["bb"];
    let tb = &d["traitBb"];
    let mode = SKILLS
        .iter()
        .position(|id| *id == s.id)
        .ok_or("invalid Haruka skill")?;
    u.profile.max_targets = n(tb, "attack@max_target", 1.).floor().max(1.) as usize;
    let heals = n(tb, "attack@max_target_heal", 1.).floor().max(1.) as usize;
    s.kind = SkillKind::Duration;
    s.ally_targets = Some(false);
    s.attack.damage = Some(DamageType::Heal);
    s.attack.heal_scale = Some(n(tb, "heal_scale", 0.75));
    s.attack.projectile = Some(Projectile::None);
    s.max_targets = Some(
        heals
            + if mode == 1 {
                n(b, "attack@max_target_heal_add", 0.).floor() as usize
            } else {
                0
            },
    );
    if mode == 0 {
        push_mod(&mut s.mods, "aspd", n(b, "attack_speed", 0.));
    }
    if mode == 2 {
        s.range = grid(&d["skill"]["rangeGrid"]);
        push_mod(&mut s.mods, "atkPct", n(b, "atk", 0.));
        bat_layered(&d["skill"], &mut s.mods, bat_mod(n(b, "base_attack_time", 0.), u.stats.bat, false));
    }
    u.install_owned_hooks = Some(install_haruka);
    u.kit_config = Some(std::sync::Arc::new(Haruka {
        mode,
        shelter: n(t, "damage_resistance", 0.3),
        shelter_scale: n(b, "damage_resistance_scale", 1.),
        bubbles: n(t, "max_target_shield", 1.).floor().max(1.) as usize,
        extra_bubbles: n(b, "max_target_shield_add", 0.).floor() as usize,
        delay: n(t, "interval", 0.5), // delay before a hit bubble breaks, s
        heal: n(t2, "heal_scale", 0.),
        prob: n(t2, "prob", 0.),
        sp: n(t2, "sp", 0.),
        first_atk: n(b, "haruka_s_2[first].atk", 0.),
        endless_atk: n(b, "atk", 0.),
        retaliate: n(b, "atk_scale_extra", 0.),
        retaliate_count: n(b, "max_target_extra", 0.).floor() as usize,
        retaliate_radius: n(b, "ability_range_radius", 1.7),
        float: n(b, "levitate_duration", 0.),
        dot_scale: n(b, "atk_scale", 0.),
        dot_interval: n(b, "interval", 1.).max(0.1),
    }));
    Ok(())
}

fn config(b: &Battle, i: usize) -> Option<Haruka> {
    b.actors()[i].unit_config::<Haruka>().copied()
}

fn up(b: &Battle, i: usize) -> bool {
    b.actors()[i].alive && !b.actors()[i].hidden
}

// The lowest HP ratio among the allies without a bubble.
fn candidates(b: &Battle, i: usize, around: Option<usize>) -> Vec<usize> {
    let keys = b.actors()[i].range_keys();
    let mut out = Vec::new();
    for (j, a) in b.actors().iter().enumerate() {
        let (r, c) = a.tile();
        let inside = if let Some(center) = around {
            let (y, x) = b.actors()[center].tile();
            j != center && (y - r).abs().max((x - c).abs()) <= 1 // the 8 tiles around the centre
        } else {
            keys.contains(&((r * 21 + c) as u16))
        };
        if inside
            && !a.is_enemy()
            && a.alive
            && !a.hidden
            && !a.is_device()
            && !a.buffs().iter().any(|f| f.key == BUBBLE)
            && (i == j || !a.is_isolated())
        {
            out.push(j);
        }
    }
    b.sort_patients(HealFilter::HpRatio, &mut out);
    out
}

fn shelter(b: &mut Battle, i: usize, j: usize, c: Haruka) {
    let scale = if c.mode == 2 && b.actors()[i].active { c.shelter_scale } else { 1. };
    b.lease_protect([j], i, |_, _| Some(c.shelter * scale));
}

// The bubble keeps the ATK at the time it was granted for its delayed heal.
fn bubble(b: &mut Battle, i: usize, j: usize, c: Haruka) {
    let mut f = Buff::new(BUBBLE, Value::Null);
    f.source = Some(i);
    let state = Bubble {
        seq: b.actors()[j].assign_buff_seq(&mut f),
        attack: b.actors()[i].attack(),
        breaking: false,
    };
    let a = b.actor_mut(j);
    a.content_mut().insert(state);
    a.put(f);
    shelter(b, i, j, c);
}

fn grant(b: &mut Battle, i: usize, c: Haruka) {
    let count = c.bubbles
        + if c.mode == 1 && b.actors()[i].active {
            c.extra_bubbles
        } else {
            0
        };
    for j in candidates(b, i, None).into_iter().take(count) {
        bubble(b, i, j, c);
    }
}

// Rescale in place: the buff keeps its seq, so a pending break still finds it.
fn rescale(b: &mut Battle, i: usize, c: Haruka) {
    for j in 0..b.actors().len() {
        if b.actors()[j].buffs().iter().any(|f| f.key == BUBBLE && f.source == Some(i)) {
            shelter(b, i, j, c);
        }
    }
}

fn float_tick(b: &mut Battle, enemy: usize, f: &Buff) {
    let Some(i) = f.source else {
        return;
    };
    if !b.actors()[enemy].flag(Flag::Levitate) {
        b.actor_mut(enemy).remove_by_seq(f.seq);
        return;
    }
    let now = b.time();
    let Some(c) = config(b, i) else {
        return;
    };
    let alive = up(b, i);
    let atk = b.actors()[i].attack();
    let store = &mut b
        .actor_mut(enemy)
        .content_mut()
        .get_or_default::<FloatAttack>()
        .0;
    let Some((cached, clock)) = store.get_mut(&i) else { return };
    if !clock.due(now) { return; }
    if alive { *cached = atk; }
    let atk = *cached;
    let mut damage = DamageEvent::classified(
        alive.then_some(i), DamageType::Arts, atk * c.dot_scale,
        DamagePath::NotApplicable,
        AttackType::Normal,
    );
    damage.tags = vec!["skill", "dot", "haruka:float"];
    damage.is_skill = true;
    b.deal_damage(enemy, damage);
}

// Levitates the enemy; the first damage comes after a short delay.
fn levitate(b: &mut Battle, i: usize, enemy: usize, c: Haruka) {
    let a = &b.actors()[enemy];
    if !a.alive
        || a.flag(Flag::Invulnerable)
        || a.flag(Flag::Untargetable)
        || !b.apply_status(Some(i), enemy, StatusEvent::new(Status::Levitate, c.float))
    {
        return;
    }
    let mut f = Buff::new(&format!("haruka:float#{}", i + 1), Value::Null);
    f.source = Some(i);
    f.left = c.float + 0.05;
    f.ticker = Some(Cadence::delayed(b.dt()).ticker(0., float_tick));
    let clock = Cadence::new(c.dot_interval, First::After(0.5)).starting(b.time());
    let atk = b.actors()[i].attack();
    b.actor_mut(enemy)
        .content_mut()
        .get_or_default::<FloatAttack>()
        .0
        .insert(i, (atk, clock));
    b.actor_mut(enemy).put(f);
}

fn install_haruka(b: &mut Battle, unit: usize) {
    let mode = config(b, unit).unwrap().mode;
    let h = b.hooks_mut();
    // 浮光泡影: grant a bubble after an attack, or at the end of the tick if no attack target was found.
    h.on_attack.on_owned(unit, 0, false, |b, i, _, _, _| {
        if b.hook_owner() != Some(i) {
            return;
        }
        if let Some(c) = config(b, i).filter(|_| up(b, i)) {
            // S3 heals on a fixed pre-delay, and shields on the event of the same clip.
            let wait = b.owner_action_after_strike(i);
            if wait > 0. {
                let seq = b.actors()[i].deployment();
                b.after_effect(wait, false, move |b| {
                    if up(b, i) && b.actors()[i].deployment() == seq {
                        grant(b, i, c);
                    }
                });
            } else {
                grant(b, i, c);
            }
        }
    });
    h.on_tick.on_owned(unit, 0, false, |b, _| {
        let i = b.hook_owner().unwrap();
        let a = &b.actors()[i];
        if config(b, i).is_some_and(|_| {
            a.can_act()
                && !a.flag(Flag::Disarm)
                && a.attack_ready()
                && b.had_attack_target(i) == Some(false)
        }) {
            if !candidates(b, i, None).is_empty() {
                b.begin_owner_action(i, |b, i| {
                    if let Some(c) = config(b, i) {
                        grant(b, i, c);
                    }
                });
            }
        }
    });
    // Damage from an enemy or an element burst schedules one break per bubble, and breaks only that instance.
    h.on_damaged
        .from_owned_sources(unit, |b, _, i| b.actors()[i].is_enemy(), 0, false, |b, source, j, kind, amount, _, _| {
            let Some(src) = source.filter(|&src| b.actors()[src].is_enemy()) else {
                return;
            };
            if b.actors()[j].is_enemy() || amount <= 0. || kind == DamageType::Element {
                return;
            }
            let a = &b.actors()[j];
            let Some(f) = a.buffs().iter().find(|f| f.key == BUBBLE) else {
                return;
            };
            let i = b.hook_owner().unwrap();
            if f.source != Some(i) {
                return;
            }
            let Some(c) = config(b, i) else {
                return;
            };
            let Some(state) = a
                .content()
                .get::<Bubble>()
                .copied()
                .filter(|s| s.seq == f.seq)
            else {
                return;
            };
            if c.mode == 2 && up(b, i) && b.actors()[i].active {
                levitate(b, i, src, c);
            }
            if state.breaking {
                return;
            }
            b.actor_mut(j).content_mut().insert(Bubble {
                breaking: true,
                ..state
            });
            b.after_effect(c.delay, false, move |b| {
                if !b.actors()[j].alive || !b.actors()[j].buffs().iter().any(|f| f.seq == state.seq)
                {
                    return;
                }
                b.actor_mut(j).remove_by_seq(state.seq);
                b.lease_protect([j], i, |_, _| None);
                if c.heal > 0. {
                    let attack = if up(b, i) { b.actors()[i].attack() } else { state.attack };
                    b.heal(i, j, attack * c.heal, false);
                    if c.prob > 0. && c.sp > 0. && b.rng_draw() < c.prob {
                        b.gain_skill_points(j, c.sp, SpSource::Talent, SpGainOptions::default());
                    }
                }
                if c.mode == 0
                    && up(b, i)
                    && b.actors()[i].active
                    && let Some(k) = candidates(b, i, Some(j)).first().copied()
                {
                    bubble(b, i, k, c);
                }
            });
        });
    // S2 counts its uses per deployment; S3 rescales all bubbles already held.
    h.on_deploy.on_owned(unit, 0, false, |b, i, _| {
        if b.hook_owner() == Some(i) {
            b.actor_mut(i).content_mut().insert(Uses::default());
        }
    });
    h.on_skill_open.on_owned(unit, 0, false, |b, i, _| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let Some(c) = config(b, i) else {
            return;
        };
        if c.mode == 1 {
            let a = b.actor_mut(i);
            let uses = &mut a.content_mut().get_or_default::<Uses>().0;
            *uses += 1;
            let atk = if *uses >= 2 {
                c.endless_atk
            } else {
                c.first_atk
            };
            if atk != 0. {
                a.put(Buff::new("haruka:s2:atk", json!({"atkPct": atk})));
            }
        } else if c.mode == 2 {
            rescale(b, i, c);
        }
    });
    h.on_skill_tick.for_unit(unit, |b, i, skill| {
        if config(b, i).is_some_and(|c| c.mode == 1)
            && b.actors()[i]
                .content()
                .get::<Uses>()
                .is_some_and(|u| u.0 >= 2)
        {
            b.hold_active_skill_time(i, skill.duration);
        }
    });
    h.on_skill_end.on_owned(unit, 0, false, |b, i, _| {
        if b.hook_owner() != Some(i) {
            return;
        }
        if let Some(c) = config(b, i) {
            if c.mode == 1 {
                b.actor_mut(i).remove("haruka:s2:atk");
            } else if c.mode == 2 {
                rescale(b, i, c);
            }
        }
    });
    if mode == 1 {
        // 幽隙栖萤: the splash is taken from the heal amount before HP is restored.
        h.on_heal
            .modifier(unit, -1000, |b, source, j, amount, opts| {
                let i = b.hook_owner().unwrap();
                if source != Some(i) {
                    return;
                }
                let Some(c) = config(b, i)
                    .filter(|c| c.mode == 1 && b.actors()[i].active && c.retaliate > 0.)
                else {
                    return;
                };
                // A self-recovery effect (汲取者之喙's lifesteal) is not one of her heals.
                if opts.regen || opts.self_heal || *amount <= 0. {
                    return;
                }
                let mut foes = b.ordered_overlapping_foes(
                    b.actors()[j].position(),
                    c.retaliate_radius,
                    &[],
                    RadiusOrder::Nearest,
                );
                foes.sort_by_key(|&e| ((-b.enemy_hatred(e) * 10.).floor() as i64, b.actors()[e].deployment()));
                for enemy in foes.into_iter().take(c.retaliate_count) {
                    let mut damage =
                        DamageEvent::classified(
                            Some(i), DamageType::Arts, *amount * c.retaliate,
                            DamagePath::NotApplicable,
                            AttackType::Normal,
                        );
                    damage.is_skill = true;
                    damage.tags = vec!["skill", "haruka:s2"];
                    b.deal_damage(enemy, damage);
                }
            });
    }
}
