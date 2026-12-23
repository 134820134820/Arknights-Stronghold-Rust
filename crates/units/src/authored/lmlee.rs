use super::*;
use serde_json::json;
use simcore_engine::engine::{
    Actor, Battle, Buff, DamageEvent, DeathReason, InjuryDodge, PushDirection, StatusEvent,
};
use std::rc::Rc;

const S2: &str = "skchr_lmlee_2";
const S3: &str = "skchr_lmlee_3";
pub(super) const SKILLS: &[&str] = &["skchr_lmlee_1", S2, S3];
const BURST_TAG: &str = "lmlee:burst";
const MARK_RADIUS: f64 = 1.;
const GUARD: &str = "lmlee:guard";
const OUTSIDE_DODGE: &str = "lmlee:outsideDodge";
const RING: [[i32; 2]; 9] = [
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
#[derive(Debug, Clone, Copy)]
struct Lee {
    pay: f64,
    stun: f64,
    self_aspd: f64,
    enemy_aspd: f64,
    alone: usize,
    module_atk: f64,
    cap: usize,
    guests: Option<Guests>,
    paper: Option<Paper>,
}

#[derive(Debug, Clone, Copy)]
struct Guests {
    dodge: f64,
    force: f64,
    push_probability: f64,
}
#[derive(Debug, Clone, Copy)]
struct Paper {
    taunt: f64,
    duration: f64,
    scale: f64,
    per_hit: f64,
    cap: usize,
}

#[derive(Debug)]
struct Mark {
    target: usize,
    hits: usize,
    atk: f64,
    blocked: bool,
}

#[derive(Debug, Default)]
struct Marks {
    cast: u64,
    active: Option<Mark>,
}

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    k: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t = &d["namedTalents"][0]["bb"];
    let guard = &d["namedTalents"][1]["bb"];
    let m = &d["moduleTalents"];
    let paper = if k.id == S2 {
        k.kind = instant_kind(k.charges);
        let aspd = n(bb, "attack_speed", 0.);
        if aspd != 0. {
            u.talents.push(Talent::Permanent {
                key: "skill:lmlee:s2passive".into(),
                mods: vec![("aspd".into(), aspd)],
            });
        }
        Some(Paper {
            taunt: n(bb, "taunt_level", 1.),
            duration: n(bb, "paper_duration", 5.),
            scale: n(bb, "default_atk_scale", 0.),
            per_hit: n(bb, "factor_atk_scale", 0.),
            cap: n(bb, "max_stack_cnt", 20.).max(1.) as usize,
        })
    } else {
        k.kind = SkillKind::Toggle;
        k.rule = SkillTrigger::SpFull;
        attack_bonus(k, bb);
        None
    };
    let guests = if k.id == S3 {
        push_mod(&mut k.mods, "defPct", n(bb, "def", 0.));
        push_mod(&mut k.mods, "taunt", n(bb, "taunt_level", 0.));
        k.range = Some(grid(&d["skill"]["rangeGrid"]).unwrap_or_else(|| RING.to_vec()));
        Some(Guests {
            dodge: n(bb, "prob", 0.),
            force: n(bb, "attack@force", 0.),
            push_probability: n(bb, "attack@prob_knockback", 1.),
        })
    } else {
        if paper.is_none() {
            push_mod(&mut k.mods, "dodgeArts", n(bb, "prob", 0.));
        }
        None
    };
    u.kit_config = Some(Rc::new(Lee {
        pay: n(guard, "extra_cost", 0.).abs(),
        stun: n(guard, "stun", 0.),
        self_aspd: n(t, "lmlee_t_1[self].attack_speed", 0.),
        enemy_aspd: n(t, "lmlee_t_1[enemy].attack_speed", 0.),
        alone: n(t, "cnt", 1.).max(1.) as usize,
        module_atk: n(m, "atk", 0.),
        cap: n(m, "max_stack_cnt", 5.).max(1.) as usize,
        guests,
        paper,
    }));
    Ok(())
}
// The attacker's position is checked when the damage lands.
fn outside_range(b: &Battle, target: usize, hit: &DamageEvent) -> bool {
    matches!(hit.kind, DamageType::Phys | DamageType::Arts)
        && hit
            .source
            .is_none_or(|source| !b.body_in_current_range(target, source))
}

fn mark_key(i: usize) -> String {
    format!("lmlee:mark:{}", i + 1)
}

fn drop_mark(b: &mut Battle, i: usize) -> Option<Mark> {
    let mark = b
        .actor_mut(i)
        .content_mut()
        .get_mut::<Marks>()?
        .active
        .take()?;
    b.actor_mut(mark.target).remove(&mark_key(i));
    Some(mark)
}

fn mark_attack(actor: &Actor) -> f64 {
    // Reading max HP first applies any pending max-HP change before ATK is read.
    actor.max_hp();
    actor.attack()
}

fn burst_mark(b: &mut Battle, i: usize, paper: Paper, departing: bool) {
    // Clear this mark before the first damage event can dispatch a nested death.
    let Some(mark) = drop_mark(b, i) else { return };
    let atk = if departing {
        mark.atk
    } else {
        mark_attack(&b.actors()[i])
    };
    let amount = atk * (paper.scale + mark.hits as f64 * paper.per_hit);
    if amount <= 0. {
        return;
    }
    for enemy in b.foes_overlapping_circle(b.actors()[mark.target].position(), MARK_RADIUS) {
        let mut hit = DamageEvent::new(Some(i), DamageType::Arts, amount);
        hit.is_skill = true;
        hit.tags = vec!["skill", BURST_TAG];
        b.deal_damage(enemy, hit);
    }
}

fn start_mark(b: &mut Battle, i: usize, paper: Paper) {
    let Some(target) = b
        .targets_filtered(i, false, false, false)
        .into_iter()
        .find(|&j| b.actors()[j].is_enemy() && b.actors()[j].alive)
    else {
        return;
    };
    burst_mark(b, i, paper, false);
    let atk = mark_attack(&b.actors()[i]);
    let state = b.actor_mut(i).content_mut().get_or_default::<Marks>();
    state.cast += 1;
    let cast = state.cast;
    state.active = Some(Mark {
        target,
        hits: 0,
        atk,
        blocked: false,
    });
    let mods = if paper.taunt != 0. {
        json!({"taunt": paper.taunt})
    } else {
        Value::Null
    };
    let mut buff = Buff::new(&mark_key(i), mods);
    buff.left = paper.duration + 0.1;
    buff.source = Some(i);
    b.actor_mut(target).put(buff);
    b.after_effect(paper.duration, false, move |b| {
        if b.actors()[i]
            .content
            .get::<Marks>()
            .is_some_and(|m| m.cast == cast)
        {
            burst_mark(b, i, paper, false);
        }
    });
}

fn mark_damaged(b: &mut Battle, target: usize, hit: &DamageEvent, _: f64) {
    let Some(i) = b.hook_owner() else { return };
    let Some(paper) = b.actors()[i].unit_config::<Lee>().and_then(|c| c.paper) else {
        return;
    };
    if hit
        .source
        .or(hit.credit)
        .is_none_or(|j| b.actors()[j].is_enemy())
        || hit.kind == DamageType::Element
        || hit.tags.contains(&"hpLoss")
        || hit.tags.contains(&BURST_TAG)
    {
        return;
    }
    if let Some(mark) = b
        .actor_mut(i)
        .content_mut()
        .get_mut::<Marks>()
        .and_then(|m| m.active.as_mut())
        && mark.target == target
    {
        mark.hits += 1;
        if mark.hits >= paper.cap {
            burst_mark(b, i, paper, false);
        }
    }
}

fn mark_tick(b: &mut Battle, _: f64) {
    let Some(i) = b.hook_owner() else { return };
    let a = &b.actors()[i];
    let Some(mark) = a.content.get::<Marks>().and_then(|m| m.active.as_ref()) else {
        return;
    };
    if !a.alive || a.hidden {
        return;
    }
    let atk = mark_attack(a);
    let blocked = b.actors()[mark.target].blocker() == Some(i);
    if let Some(mark) = b
        .actor_mut(i)
        .content_mut()
        .get_mut::<Marks>()
        .and_then(|m| m.active.as_mut())
    {
        mark.atk = atk;
        mark.blocked = blocked;
    }
}

fn mark_death(b: &mut Battle, unit: usize, reason: DeathReason, _: Option<usize>, _: bool) {
    let Some(i) = b.hook_owner() else { return };
    let a = &b.actors()[i];
    let Some(paper) = a.unit_config::<Lee>().and_then(|c| c.paper) else {
        return;
    };
    let Some(mark) = a.content.get::<Marks>().and_then(|m| m.active.as_ref()) else {
        return;
    };
    if unit == mark.target || unit == i {
        if reason == DeathReason::Killed || (unit == i && mark.blocked) {
            burst_mark(b, i, paper, unit == i);
        } else {
            drop_mark(b, i);
        }
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.on_skill_open.on(0, false, |b, i, skill| {
        if skill.id == S2
            && let Some(paper) = b.actors()[i].unit_config::<Lee>().and_then(|c| c.paper)
        {
            start_mark(b, i, paper);
        }
    });
    h.on_skill_open.on(0, false, |b, i, skill| {
        if skill.id != S3 {
            return;
        }
        let Some(guests) = b.actors()[i].unit_config::<Lee>().and_then(|c| c.guests) else {
            return;
        };
        let mut buff = Buff::new(OUTSIDE_DODGE, Value::Null);
        buff.injury.dodge = Some(InjuryDodge {
            matches: outside_range,
            probability: Some(guests.dodge),
            consume_on_success: false,
        });
        b.actor_mut(i).put(buff);
    });
    h.on_skill_end.on(0, false, |b, i, _| {
        if b.actors()[i]
            .unit_config::<Lee>()
            .is_some_and(|c| c.guests.is_some())
        {
            b.actor_mut(i).remove(OUTSIDE_DODGE);
        }
    });
    // One roll per skill hit decides whether all the other enemies are pushed.
    h.on_attack_hit.on(0, false, |b, i, target, impact| {
        if !impact.is_skill() {
            return;
        }
        let Some(guests) = b.actors()[i].unit_config::<Lee>().and_then(|c| c.guests) else {
            return;
        };
        let chance = guests.push_probability;
        if chance <= 0. || (chance < 1. && b.rng_draw() >= chance) {
            return;
        }
        for enemy in b.range_targets_in_index_order(i, false) {
            if enemy != target {
                b.push_enemy(i, enemy, guests.force, PushDirection::Away, false);
            }
        }
    });
    h.install_unit.on(0, false, |b, i| {
        let Some(config) = b.actors()[i].unit_config::<Lee>().copied() else {
            return;
        };
        b.hooks_mut().on_tick.on_owned(i, 0, false, |b, _| {
            let i = b.hook_owner().unwrap();
            let a = &b.actors()[i];
            let c = *a.unit_config::<Lee>().unwrap();
            let own = "talent:lmlee:self";
            let blocked: Vec<_> = a
                .blocked_enemies()
                .iter()
                .copied()
                .filter(|&j| b.actors()[j].alive)
                .collect();
            if !a.alive || blocked.is_empty() {
                if a.buffs.iter().any(|f| f.key == own) {
                    b.actor_mut(i).remove(own);
                }
                return;
            }
            let k = if b
                .side_units_in_grid(i, Some(&RING), Some(true), 0, false)
                .len()
                == c.alone
            {
                2.
            } else {
                1.
            };
            if c.self_aspd != 0.
                && !a
                    .buffs
                    .iter()
                    .any(|f| f.key == own && f.mods()["aspd"] == c.self_aspd * k)
            {
                b.actor_mut(i)
                    .put(Buff::new(own, json!({"aspd":c.self_aspd*k})));
            }
            if c.enemy_aspd != 0. {
                for j in blocked {
                    let mut f = Buff::new(
                        &format!("talent:lmlee:foe:{}", i + 1),
                        json!({"aspd":c.enemy_aspd*k}),
                    );
                    f.left = 0.1;
                    f.source = Some(i);
                    b.actor_mut(j).put(f);
                }
            }
        });
        if config.paper.is_some() {
            let hooks = b.hooks_mut();
            hooks.on_damage_taken.on_owned(i, -20, false, mark_damaged);
            hooks.on_tick.on_owned(i, 0, false, mark_tick);
            hooks.on_death_context.on_owned(i, 5, false, mark_death);
        }
    });
    h.on_merchant_pay.on(10, false, |b, i, cost, cancel| {
        let a = &b.actors()[i];
        let Some(c) = a.unit_config::<Lee>() else {
            return;
        };
        if !*cancel
            && c.pay > 0.
            && b.available_dp(i) + 1e-9 >= c.pay
            && !a.buffs.iter().any(|f| f.key == GUARD)
        {
            *cost = c.pay;
            b.actor_mut(i).put(Buff::new(GUARD, Value::Null));
        }
    });
    h.on_before_status.on(0, false, |b, source, i, status| {
        let a = &b.actors()[i];
        let Some(c) = a.unit_config::<Lee>().copied() else {
            return;
        };
        if status.cancel
            || !matches!(status.status, Status::Stun | Status::Freeze)
            || !a.buffs.iter().any(|f| f.key == GUARD)
        {
            return;
        }
        status.cancel = true;
        b.actor_mut(i).remove(GUARD);
        if c.stun > 0.
            && let Some(j) = source
            && b.actors()[j].is_enemy()
            && b.actors()[j].alive
        {
            b.apply_status(Some(i), j, StatusEvent::new(Status::Stun, c.stun));
        }
    });
    h.on_merchant_pay.on(-10, false, |b, i, cost, cancel| {
        let a = &b.actors()[i];
        let Some(c) = a.unit_config::<Lee>().copied() else {
            return;
        };
        if *cancel || c.module_atk <= 0. || b.available_dp(i) < cost.max(0.) {
            return;
        }
        let key = "trait:lmlee:merY";
        let n = a
            .buffs
            .iter()
            .find(|f| f.key == key)
            .map_or(1, |f| f.stacks + 1);
        let mut f = Buff::new(key, json!({"atkPct":c.module_atk}));
        f.stacks = n.min(c.cap);
        b.actor_mut(i).put(f);
    });
}
