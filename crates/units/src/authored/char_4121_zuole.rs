use super::*;
use serde_json::json;
use simcore_engine::engine::{
    Battle, Buff, BuffTicker, DT, DamageEvent, Flag, HealOptions, SpGainOptions, SpSource,
};
use std::rc::Rc;

const S1: &str = "skchr_zuole_1";
const S2: &str = "skchr_zuole_2";
const S3: &str = "skchr_zuole_3";
const BERSERK: &str = "talent:zuole:berserk";
const PROTECT: &str = "protect";
const S2_BARRIER: &str = "skill:zuole:barrier2";
const S3_BARRIER: &str = "skill:zuole:barrier3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

#[derive(Debug)]
struct Zuole {
    full: f64,
    aspd: f64,
    rate: f64,
    sp: f64,
    sp_below: f64,
    sp_prob: [f64; 2],
    bonus: f64,
    protect_below: f64,
    protection: f64,
    revive: f64,
    atk_scale: f64,
    extra_below: [f64; 2],
    loss: f64,
    shield_scale: f64,
    shield_cap: f64,
    shield_decay: f64,
    shield_duration: f64,
    heal: f64,
    grid: Range,
    times: usize,
    last_bonus: f64,
    stun: f64,
}

#[derive(Debug, Default)]
struct State {
    berserk: Option<f64>,
    attack_hp: Option<f64>,
    slashing: bool,
    protection_after: f64,
    survived_deployment: Option<u32>,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let traits = &d["traitBb"];
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    match skill.id.as_str() {
        S1 => {
            skill.kind = instant_kind(skill.charges);
            skill.attack.enabled = true;
            skill.attack.attack_scale = Some(n(bb, "atk_scale", 1.));
        }
        S2 => {
            skill.kind = SkillKind::Duration;
            skill.attack.enabled = true;
            skill.attack.hit_all_blocked = Some(true);
            push_mod(&mut skill.mods, "atkPct", n(bb, "atk", 0.));
            push_mod(&mut skill.mods, "blockCnt", n(bb, "block_cnt", 0.));
        }
        _ => skill.kind = SkillKind::Instant,
    }
    unit.kit_config = Some(Rc::new(Zuole {
        full: n(t0, "min_hp_ratio", 0.3),
        aspd: n(t0, "min_attack_speed", 0.),
        rate: n(t0, "min_sp_recovery_per_sec", 0.),
        sp: n(t1, "sp", 0.),
        sp_below: n(t1, "hp_ratio", 0.5),
        sp_prob: [n(t1, "prob_1", 0.), n(t1, "prob_2", 0.)],
        bonus: n(t1, "atk_scale", 1.),
        protect_below: n(t0, "hp_ratio", 0.),
        protection: n(t0, "damage_resistance", 0.),
        revive: n(traits, "hp_ratio", 0.),
        atk_scale: n(bb, "atk_scale", 1.),
        extra_below: [
            n(bb, "hp_ratio_double", 0.8),
            n(bb, "hp_ratio_tripple", 0.5),
        ],
        loss: n(bb, "hp_ratio", 0.),
        shield_scale: n(
            bb,
            if skill.id == S2 {
                "scale"
            } else {
                "shield_scale"
            },
            0.,
        ),
        shield_cap: n(bb, "max_scale", 2.),
        shield_decay: n(bb, "shield_decrease", -200.),
        shield_duration: n(bb, "shield_duration", 15.),
        heal: n(traits, "value", 70.),
        grid: grid(&d["skill"]["rangeGrid"])
            .unwrap_or_else(|| vec![[0, 0], [0, 1], [0, 2], [0, 3]]),
        times: n(bb, "times", 7.).clamp(1., 100.) as usize,
        last_bonus: n(bb, "last_atk_bonus", 1.),
        stun: n(bb, "stun", 0.),
    }));
    Ok(())
}

fn berserk(b: &mut Battle, i: usize) {
    let a = &b.actors()[i];
    let Some(c) = a.unit_config::<Zuole>() else {
        return;
    };
    if c.full >= 1. || (c.aspd <= 0. && c.rate <= 0.) {
        return;
    }
    let fraction = (a.is_alive() && !a.is_hidden())
        .then(|| ((1. - a.hp_ratio()) / (1. - c.full)).clamp(0., 1.));
    let (aspd, rate) = (c.aspd, c.rate);
    let a = b.actor_mut(i);
    let last = &mut a.content_mut().get_or_default::<State>().berserk;
    let prior = std::mem::replace(last, fraction);
    if let Some(f) = fraction {
        if prior.is_some_and(|old| (old - f).abs() < 1e-9) {
            return;
        }
        if f > 0. {
            a.put(Buff::new(
                BERSERK,
                json!({"aspd":aspd*f,"spRecoveryFlat":rate*f}),
            ));
        } else {
            a.remove(BERSERK);
        }
    }
}

fn protect(b: &mut Battle, i: usize) {
    let a = &b.actors()[i];
    let Some(c) = a.unit_config::<Zuole>() else {
        return;
    };
    let value = c.protection;
    if value > 0.
        && value < 1.
        && a.is_alive()
        && !a.is_hidden()
        && a.hp_ratio() < c.protect_below
        && a.content()
            .get::<State>()
            .is_none_or(|s| b.time() >= s.protection_after - 1e-9)
    {
        b.apply_strongest(
            i,
            PROTECT,
            DT * 1.5,
            value,
            json!({"physTakenMul":1.-value,"artsTakenMul":1.-value}),
            Some(i),
        );
    }
}

fn decay(b: &mut Battle, i: usize, buff: &Buff) {
    if b.actors()[i].active {
        return;
    }
    let Some(config) = b.actors()[i].unit_config::<Zuole>() else {
        return;
    };
    let change = config.shield_decay;
    let remaining = buff.absorption() + change;
    if remaining > 0. {
        let mut updated = buff.clone();
        updated.set_absorption(remaining);
        b.actor_mut(i).put(updated);
    } else {
        b.actor_mut(i).remove_by_seq(buff.seq);
    }
}

fn barrier(b: &mut Battle, i: usize, key: &str, extra: f64, max_ratio: f64, duration: f64) {
    let a = &b.actors()[i];
    let old = a.buffs().iter().find(|buff| buff.key == key);
    let amount = (old.map_or(0., Buff::absorption) + extra).min(a.max_hp() * max_ratio);
    if amount <= 0. {
        return;
    }
    let mut buff = old.cloned().unwrap_or_else(|| Buff::new(key, Value::Null));
    buff.set_absorption(amount);
    buff.left = duration;
    if key == S2_BARRIER && buff.ticker.is_none() {
        buff.ticker = Some(BuffTicker {
            interval: 1.,
            acc: 0.,
            data: 0.,
            tick: decay,
        });
    }
    b.actor_mut(i).put(buff);
}

fn slash(b: &mut Battle, i: usize, target: usize, amount: f64) {
    let mut hit = DamageEvent::new(Some(i), DamageType::Phys, amount);
    hit.is_skill = true;
    hit.tags.push("skill");
    b.deal_damage(target, hit);
}

// Frames of the seven S3 blows in a fixed two-second clip; the skill's spell is the first.
// Only the blows themselves convert healing to barrier, never unrelated attacks in between.
const S3_FRAMES: [u32; 7] = [6, 15, 18, 21, 24, 27, 36];

fn slash_round(b: &mut Battle, i: usize, last: bool) {
    let Some(config) = b.actors()[i]
        .unit_content()
        .and_then(|u| u.kit_config.clone())
    else {
        return;
    };
    let Some(c) = config.downcast_ref::<Zuole>() else {
        return;
    };
    b.actor_mut(i)
        .content_mut()
        .get_or_default::<State>()
        .slashing = true;
    // At most three enemies, in target priority order.
    let mut foes = b.grid_targets_unsorted(i, &c.grid, false);
    b.sort_enemy_targets(i, &mut foes, None);
    let amount = b.actors()[i].attack() * c.atk_scale * if last { c.last_bonus } else { 1. };
    for target in foes.into_iter().take(3) {
        if b.actors()[target].is_alive() {
            slash(b, i, target, amount);
            if last && c.stun > 0. && b.actors()[target].is_alive() {
                b.status(i, target, Status::Stun, c.stun);
            }
        }
    }
    b.actor_mut(i)
        .content_mut()
        .get_or_default::<State>()
        .slashing = false;
}

fn roll_sp(b: &mut Battle, i: usize, c: &Zuole) -> bool {
    c.sp > 0. && b.rng_draw() < c.sp_prob[usize::from(b.actors()[i].hp_ratio() < c.sp_below)]
}

pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, i| {
        if b.actors()[i].unit_config::<Zuole>().is_none() {
            return;
        }
        b.hooks_mut().on_tick.on_owned(i, 0, false, |b, _| {
            let i = b.hook_owner().unwrap();
            // Both HP-based bonuses update periodically, so they also follow silent HP costs.
            berserk(b, i);
            protect(b, i);
        });
    });
    h.on_deploy.on(0, false, |b, i, _| {
        if b.actors()[i].unit_config::<Zuole>().is_some() {
            b.actor_mut(i)
                .content_mut()
                .get_or_default::<State>()
                .berserk = None;
            berserk(b, i);
        }
    });
    h.on_damage_hit
        .on(0, false, |b, i, _| protect(b, i));
    h.on_skill_open.on(0, false, |b, i, skill| {
        let Some(c) = b.actors()[i]
            .unit_content()
            .and_then(|u| u.kit_config.clone())
        else {
            return;
        };
        let Some(c) = c.downcast_ref::<Zuole>() else {
            return;
        };
        match skill.id.as_str() {
            S1 => {
                let hp = b.actors()[i].hp_ratio();
                b.actor_mut(i)
                    .content_mut()
                    .get_or_default::<State>()
                    .attack_hp = Some(hp);
            }
            S2 => {
                // The cost is a share of the current HP.
                let hp = b.actors()[i].current_hp();
                b.pay_nonlethal_hp_cost(i, hp * c.loss);
                barrier(
                    b,
                    i,
                    S2_BARRIER,
                    b.actors()[i].max_hp() * c.shield_scale,
                    c.shield_cap,
                    f64::INFINITY,
                );
                let now = b.time();
                let actor = b.actor_mut(i);
                actor
                    .content_mut()
                    .get_or_default::<State>()
                    .protection_after = now + 0.1;
                if actor
                    .buffs()
                    .iter()
                    .any(|buff| buff.key == PROTECT && buff.source == Some(i))
                {
                    actor.remove(PROTECT);
                }
            }
            _ => {}
        }
    });
    // S3's slashes begin at the spell point; its buff holds from the start of the cast.
    h.on_skill_spell.on(0, false, |b, i, skill| {
        if skill.id != S3 {
            return;
        }
        let a = &b.actors()[i];
        let Some(count) = a.unit_config::<Zuole>().map(|c| c.times) else {
            return;
        };
        let (cast, deployment) = (a.skill_casts(), a.deployment());
        slash_round(b, i, count == 1);
        for (index, frame) in S3_FRAMES.into_iter().take(count).enumerate().skip(1) {
            let delay = f64::from(frame - S3_FRAMES[0]) * simcore_engine::engine::DT;
            b.after_effect(delay, false, move |b| {
                let a = &b.actors()[i];
                if a.alive
                    && !a.hidden
                    && a.active
                    && a.skill_casts() == cast
                    && a.deployment() == deployment
                {
                    slash_round(b, i, index + 1 == count);
                }
            });
        }
    });
    h.on_attack_hit.on(0, false, |b, i, target, hit| {
        if !hit.is_skill() {
            return;
        }
        let hp = b
            .actor_mut(i)
            .content_mut()
            .get_mut::<State>()
            .and_then(|state| state.attack_hp.take());
        if let Some(hp) = hp
            && let Some(config) = b.actors()[i].unit_config::<Zuole>()
        {
            let extra = config
                .extra_below
                .iter()
                .filter(|&&limit| hp < limit)
                .count();
            let scale = config.atk_scale;
            if extra == 0 {
                return;
            }
            // The extra S1 slashes keep the original target and come 0.1 s apart, whatever the animation speed.
            let owner = &b.actors()[i];
            let (deployment, swing) = (owner.deployment(), owner.attack_count());
            let victim = b.actors()[target].deployment();
            let mut frames = 0usize;
            b.every_owned_effect(i, DT, false, move |b| {
                let a = &b.actors()[i];
                let e = &b.actors()[target];
                if !a.is_alive()
                    || a.is_hidden()
                    || a.deployment() != deployment
                    || a.attack_count() != swing
                    || a.flag(Flag::Stun)
                    || !e.is_alive()
                    || e.is_hidden()
                    || e.deployment() != victim
                {
                    return false;
                }
                frames += 1;
                if frames.is_multiple_of(3) {
                    slash(b, i, target, a.attack() * scale);
                }
                frames < extra * 3
            });
        }
    });
    h.on_damage_calculate.on(0, false, |b, j, hit| {
        let Some(i) = hit.source else { return };
        let Some(c) = b.actors()[i]
            .unit_content()
            .and_then(|u| u.kit_config.clone())
        else {
            return;
        };
        let Some(c) = c.downcast_ref::<Zuole>().filter(|c| c.bonus != 1.) else {
            return;
        };
        if b.actors()[j].is_enemy() && hit.kind != DamageType::Element && roll_sp(b, i, c) {
            b.gain_skill_points(i, c.sp, SpSource::Talent, SpGainOptions::default());
            hit.amount *= c.bonus;
        }
    });
    // 守正自明 and the S3 barrier run before the 武者 trait heal (priority -10), so the roll uses the HP from
    // before that heal.
    h.on_damage_output.on(0, false, |b, j, hit, amount| {
        let Some(i) = hit.source else { return };
        let Some(c) = b.actors()[i]
            .unit_content()
            .and_then(|u| u.kit_config.clone())
        else {
            return;
        };
        let Some(c) = c.downcast_ref::<Zuole>() else {
            return;
        };
        if !b.actors()[j].is_enemy()
            || *amount <= 0.
            || hit.kind == DamageType::Element
            || hit.tags.contains(&"hpLoss")
        {
            return;
        }
        if c.bonus == 1. && roll_sp(b, i, c) {
            b.gain_skill_points(i, c.sp, SpSource::Talent, SpGainOptions::default());
        }
        if b.actors()[i]
            .content()
            .get::<State>()
            .is_some_and(|s| s.slashing)
        {
            barrier(
                b,
                i,
                S3_BARRIER,
                c.heal * c.shield_scale,
                c.shield_cap,
                c.shield_duration,
            );
        }
    });
    // Only the 武者 trait's self-heal is replaced during S3; other heals are unchanged.
    h.on_heal.on(0, false, |b, i, j, amount, opts| {
        let Some(i) = i else { return };
        if i == j
            && opts.self_heal
            && opts.tags.is_none()
            && b.actors()[i]
                .content()
                .get::<State>()
                .is_some_and(|s| s.slashing)
        {
            *amount = 0.;
        }
    });
    h.on_fatal.on(-60, false, |b, i, _, _, prevented| {
        let a = &b.actors()[i];
        let Some(c) = a.unit_config::<Zuole>() else {
            return;
        };
        if *prevented || c.revive <= 0. || a.flag(Flag::Undying) {
            return;
        }
        let deployment = a.deployment();
        let heal = a.max_hp() * c.revive;
        let state = b.actor_mut(i).content_mut().get_or_default::<State>();
        if state.survived_deployment == Some(deployment) {
            return;
        }
        state.survived_deployment = Some(deployment);
        *prevented = true;
        b.heal_with_options(
            i,
            i,
            heal,
            HealOptions {
                ignore_heal_free: true,
                tags: Some(&["trait"]),
                ..HealOptions::SELF
            },
        );
    });
}
