use simcore_engine::engine::Cadence;
use super::*;
use serde_json::json;
use simcore_engine::engine::{
    AttackType, Battle, Buff, DamageEvent, DeathReason, Flag, HealOptions, hooks::Hooks,
};
use simcore_model::math::{atan2, cos, sin};
use std::f64::consts::PI;

const S1: &str = "skchr_hsgma2_1";
const S2: &str = "skchr_hsgma2_2";
const S3: &str = "skchr_hsgma2_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];
const EGO: &str = "talent:hsgma2:ego";
const REGEN: &str = "talent:hsgma2:egoRegen";
const BERSERK: &str = "talent:hsgma2:berserk";
const KARMA: &str = "hsgma2:karma";
const MODULE: &str = "hsgma2:moduleCounter";
const ASTX: &str = "hsgma2:astx";
const SHIELD: &str = "hsgma2:shield";
const DYING: &str = "skill:hsgma2:dying";

// Motion, radius and slow of the thrown shield, and the S2 cap.
const SHIELD_START: f64 = 1.2;
const SHIELD_TURN: f64 = 365.;
const SHIELD_SPEED: f64 = 90.;
const SHIELD_RADIUS: f64 = 1.;
const SHIELD_SLOW: f64 = 0.8;
const S2_CAP: f64 = 60.;
// Default range when the data gives none.
const X2: [[i32; 2]; 21] = [
    [2, -1],
    [2, 0],
    [2, 1],
    [1, -2],
    [1, -1],
    [1, 0],
    [1, 1],
    [1, 2],
    [0, -2],
    [0, -1],
    [0, 0],
    [0, 1],
    [0, 2],
    [-1, -2],
    [-1, -1],
    [-1, 0],
    [-1, 1],
    [-1, 2],
    [-2, -1],
    [-2, 0],
    [-2, 1],
];

#[derive(Clone, Copy, Debug)]
struct Hoshiguma {
    cap: f64,
    quiet: f64,
    regen: f64,
    high: f64,
    low: f64,
    res_start: f64,
    res_end: f64,
    atk_start: f64,
    atk_end: f64,
    extra: f64,
    module: f64,
    counter: f64,
    throw_scale: f64,
    shield_scale: f64,
    sluggish: f64,
    pulse_interval: f64,
    heal_ratio: f64,
    dying_duration: f64,
}

#[derive(Debug, Default)]
struct State {
    ego: Option<Ego>,
    overflow: bool,
    shield: Option<Shield>,
    dying: bool,
}

#[derive(Clone, Copy, Debug)]
struct Ego {
    pool: f64,
    last_hurt: f64,
}

#[derive(Clone, Copy, Debug)]
struct Shield {
    angle: f64,
    turned: f64,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let ego = &d["namedTalents"][0]["bb"];
    let berserk = &d["namedTalents"][1]["bb"];
    unit.profile.damage = DamageType::Phys;
    skill.attack.enabled = true;
    skill.attack.damage = Some(DamageType::Arts);
    match skill.id.as_str() {
        S1 => {
            skill.kind = SkillKind::Toggle;
            skill.rule = SkillTrigger::SpFull;
            push_mod(&mut skill.mods, "atkPct", n(bb, "atk", 0.));
            push_mod(&mut skill.mods, "defPct", n(bb, "def", 0.));
        }
        S2 => {
            skill.kind = SkillKind::Duration;
            skill.duration = S2_CAP;
        }
        S3 => {
            skill.kind = SkillKind::Duration;
            skill.range = grid(&d["skill"]["rangeGrid"]).or_else(|| Some(X2.to_vec()));
            skill.trigger_flying_in_skill_range = true;
            skill.attack.can_hit_fly = Some(true);
            skill.attack.hits = Some(2);
            skill.max_targets = Some(n(bb, "attack@max_target", 1.).floor().max(1.) as usize);
            push_mod(&mut skill.mods, "hpPct", n(bb, "max_hp", 0.));
            push_mod(&mut skill.mods, "atkPct", n(bb, "atk", 0.));
        }
        _ => return Err(format!("斩业星熊技能 {}", skill.id)),
    }
    if n(&d["traitBb"], "atk_scale", 0.) > 0. {
        // The counter buff comes before the bonds' buffs; this holds its place until install_module gives it
        // the observer.
        unit.talents.push(Talent::Permanent {
            key: MODULE.into(),
            mods: Vec::new(),
        });
    }
    unit.kit_config = Some(std::sync::Arc::new(Hoshiguma {
        cap: n(ego, "max_minus_hp_ratio", 2.),
        quiet: n(ego, "hsgma2_t_1[heal].interval", 5.),
        regen: n(
            ego,
            "hsgma2_t_1[heal].hp_recovery_per_sec_by_max_hp_ratio",
            0.,
        ),
        high: n(berserk, "max_hp_ratio", 1.),
        low: n(berserk, "min_hp_ratio", 0.3),
        res_start: n(berserk, "max_magic_resistance", 0.),
        res_end: n(berserk, "min_magic_resistance", 0.),
        atk_start: n(berserk, "max_atk", 0.),
        atk_end: n(berserk, "min_atk", 0.),
        extra: n(berserk, "atk", 0.),
        module: n(&d["traitBb"], "atk_scale", 0.),
        counter: n(bb, "atk_scale", 0.),
        throw_scale: n(bb, "attack@atk_scale", 1.),
        shield_scale: n(bb, "shield_atk_scale", 0.),
        sluggish: n(bb, "sluggish", 1.),
        pulse_interval: n(bb, "interval", 0.5).max(0.05),
        heal_ratio: n(bb, "heal_ratio", 0.),
        dying_duration: n(bb, "before_dead_duration", 11.),
    }));
    Ok(())
}

fn enter_ego(b: &mut Battle, i: usize, pool: f64) {
    let last_hurt = b.time();
    let a = b.actor_mut(i);
    a.content_mut().get_or_default::<State>().ego = Some(Ego {
        pool: pool.max(0.),
        last_hurt,
    });
    let mut buff = Buff::new(EGO, Value::Null);
    buff.flags = json!({"noHeal":true,"healFree":true});
    a.put(buff);
}

fn leave_ego(b: &mut Battle, i: usize) {
    let a = b.actor_mut(i);
    a.content_mut().get_or_default::<State>().ego = None;
    a.remove(EGO);
    a.remove(REGEN);
}

fn talents_tick(b: &mut Battle, i: usize, c: Hoshiguma) {
    let a = b.actor_mut(i);
    let state = a.content_mut().get_or_default::<State>();
    state.overflow = false;
    if let Some(ego) = state.ego {
        if !a.alive || a.hidden {
            leave_ego(b, i);
        } else {
            if ego.pool <= 1e-9 {
                leave_ego(b, i);
            } else {
                let want = c.regen > 0. && b.time() - ego.last_hurt >= c.quiet - 1e-9;
                let a = b.actor_mut(i);
                a.content_mut().get_or_default::<State>().ego = Some(ego);
                let has = a.buffs.iter().any(|buff| buff.key == REGEN);
                if want && !has {
                    a.put(Buff::new(REGEN, json!({"hpRegenRatio":c.regen})));
                } else if !want && has {
                    a.remove(REGEN);
                }
            }
        }
    }
}

fn spell_bonus(b: &mut Battle, i: usize) {
    if let Some(c) = b.actors()[i].unit_config::<Hoshiguma>().copied() {
        limit_bonus(b, i, c, false);
    }
}

fn low_attack(b: &mut Battle, i: usize) {
    let a = &b.actors()[i];
    let c = a.unit_config::<Hoshiguma>().unwrap();
    let on = a.hp_ratio() <= c.low && c.extra > 0.;
    b.hold_stats(i, "hsgma2:low", on.then_some([(simcore_engine::engine::Attr::AtkPct, c.extra)]));
}

fn limit_bonus(b: &mut Battle, i: usize, c: Hoshiguma, update_res: bool) {
    use simcore_engine::engine::Attr;
    let a = &b.actors()[i];
    if c.high <= c.low || !a.is_alive() || a.is_hidden() {
        return;
    }
    let f = ((c.high - a.hp_ratio()) / (c.high - c.low)).clamp(0., 1.);
    if update_res {
        let res = c.res_start + (c.res_end - c.res_start) * f;
        b.hold_stats(i, BERSERK, (res != 0.).then_some([(Attr::ResFlat, res)]));
    }
    let atk = c.atk_start + (c.atk_end - c.atk_start) * f;
    b.hold_stats(i, "hsgma2:atk", (atk != 0.).then_some([(Attr::AtkPct, atk)]));
}

fn shield_at(b: &Battle, i: usize, sh: Shield) -> (f64, f64) {
    let a = sh.angle + (sh.turned * PI) / 180.;
    let (x, y) = b.actors()[i].position();
    (x + SHIELD_START * cos(a), y + SHIELD_START * sin(a))
}

fn touching(b: &Battle, i: usize, sh: Shield) -> impl Iterator<Item = usize> + '_ {
    let (x, y) = shield_at(b, i, sh);
    (0..b.actors().len()).filter(move |&j| {
        b.can_target_with_profile(i, j) && b.actors()[j].overlaps_circle(x, y, SHIELD_RADIUS)
    })
}

fn shield_pulse(b: &mut Battle, i: usize, sh: Shield, c: Hoshiguma) {
    let inside = touching(b, i, sh).collect::<Vec<_>>();
    let clock = Cadence::immediate(c.pulse_interval);
    for j in b.pulse_targets(i, SHIELD, b.time(), &inside, clock) {
        b.status(i, j, Status::Sluggish, c.sluggish);
        if !b.actors()[j].alive {
            continue;
        }
        let mut hit = DamageEvent::classified(
            Some(i),
            DamageType::Arts,
            b.actors()[i].s.atk * c.shield_scale,
            DamagePath::NotApplicable,
            AttackType::Normal,
        );
        hit.is_skill = true;
        hit.tags = vec!["skill", "hsgma2:shield"];
        let dealt = b.deal_damage(j, hit);
        if dealt > 0. && b.actors()[i].alive {
            b.heal_with_options(
                i,
                i,
                dealt * c.heal_ratio,
                HealOptions {
                    ignore_heal_free: true,
                    ..HealOptions::SELF
                },
            );
        }
    }
}

fn counter(b: &mut Battle, i: usize, buff: &Buff, hit: &DamageEvent, _: f64, _: bool) {
    let a = &b.actors()[i];
    let Some(c) = a.unit_config::<Hoshiguma>() else {
        return;
    };
    let Some(j) = hit.source else { return };
    if !a.alive
        || !b.actors()[j].is_enemy()
        || !b.actors()[j].alive
        || hit.kind == DamageType::Element
        || hit.tags.contains(&"hpLoss")
    {
        return;
    }
    let skill = buff.key == KARMA;
    if !skill && !a.active {
        return;
    }
    let scale = if skill { c.counter } else { c.module };
    let mut hit = DamageEvent::classified(
        Some(i), DamageType::Arts, a.s.atk * scale,
        DamagePath::NotApplicable,
        AttackType::Normal,
    );
    hit.ignore_select = true;
    hit.is_skill = skill;
    hit.tags = if skill {
        ["skill", "counter"].into()
    } else {
        ["module", ASTX, "counter"].into()
    };
    b.deal_damage(j, hit);
}

fn shelters(b: &Battle, target: usize) -> Vec<usize> {
    let t = &b.actors()[target];
    if !t.is_operator() || !t.alive {
        return Vec::new();
    }
    (0..b.actors().len())
        .filter(|&i| {
            let a = &b.actors()[i];
            i != target
                && a.alive
                && !a.hidden
                && a.content().get::<State>().is_some_and(|s| s.dying)
                && b.range_tiles_of(i).any(|tile| tile == t.tile())
        })
        .collect()
}

fn install_module(b: &mut Battle, i: usize) {
    let a = &b.actors()[i];
    let held = a.buffs.iter().find(|buff| buff.key == MODULE);
    if a.unit_config::<Hoshiguma>().is_some_and(|c| c.module > 0.)
        && held.is_none_or(|buff| buff.injury.observe.is_none())
    {
        let mut buff = Buff::new(MODULE, Value::Null);
        buff.persist = true;
        buff.injury.observe = Some(counter);
        if let Some(held) = held {
            buff.seq = held.seq; // the instance configure placed
        }
        b.actor_mut(i).put(buff);
    }
}

pub(super) fn install(h: &mut Hooks) {
    // The counter buff is permanent: units hold it from the roster setup on, even undeployed.
    h.on_roster_setup.on(0, false, |b| {
        for i in b.initial_roster() {
            install_module(b, i);
        }
    });
    h.install_unit.on(0, false, install_module);
    h.install_unit.on(0, false, |b, i| {
        let Some(c) = b.actors()[i].unit_config::<Hoshiguma>().copied() else { return };
        recheck_on_deploy(b, i, BERSERK, 0.25, move |b, i| limit_bonus(b, i, c, true));
        if c.extra > 0. {
            recheck_on_deploy(b, i, "hsgma2:low", 0.1, low_attack);
        }
    });
    h.on_before_attack_launch.on(0, false, |b, i, _, _| spell_bonus(b, i));
    h.on_skill_spell.on(0, false, |b, i, _| spell_bonus(b, i));
    h.on_deploy.on(0, false, |b, i, _| {
        if b.actors()[i].unit_config::<Hoshiguma>().is_some() {
            b.actor_mut(i).content_mut().insert(State::default());
            low_attack(b, i);
            leave_ego(b, i);
        }
    });
    h.on_hp_delta.for_kit::<Hoshiguma>(0, |b, i, delta| {
        let a = &b.actors()[i];
        let Some(c) = a.unit_config::<Hoshiguma>() else {
            return;
        };
        if !a.alive {
            return;
        }
        let cap = c.cap * a.max_hp();
        let before = a.hp();
        let now = b.time();
        let state = b.actor_mut(i).content_mut().get_or_default::<State>();
        if *delta > 0. {
            if let Some(ego) = &mut state.ego {
                let used = delta.min(ego.pool);
                ego.pool -= used;
                *delta -= used;
                if ego.pool <= 1e-9 {
                    leave_ego(b, i);
                }
            }
            return;
        }
        if *delta == 0. {
            return;
        }
        if before + *delta > 0. && state.ego.is_none() {
            return;
        }
        let excess = if before > 1. { -*delta - before } else { -*delta };
        let pool = state.ego.map_or(0., |ego| ego.pool) + excess;
        if pool >= cap {
            state.overflow = true;
        } else {
            *delta = 1. - before;
            if let Some(ego) = &mut state.ego {
                ego.pool = pool;
                ego.last_hurt = now;
            } else {
                enter_ego(b, i, pool);
            }
        }
    });
    h.on_fatal.on(fatal_order::DAMAGE, false, |b, i, _, amount, outcome| {
        let a = &b.actors()[i];
        let Some(c) = a.unit_config::<Hoshiguma>() else {
            return;
        };
        let cap = c.cap * a.max_hp();
        let state = b.actor_mut(i).content_mut().get_or_default::<State>();
        let overflow = std::mem::take(&mut state.overflow);
        let pool = state.ego.map_or(0., |ego| ego.pool) + amount;
        if !state.dying && (overflow || pool >= cap) {
            return;
        }
        *outcome = Fatal::Averted;
        if let Some(ego) = &mut state.ego {
            ego.pool = pool.min(cap);
        } else {
            enter_ego(b, i, pool.min(cap));
        }
    });
    h.on_fatal.on(fatal_order::CLAMP_MINUS_HP, false, |b, i, _, _, outcome| {
        let a = &b.actors()[i];
        let Some(c) = a.unit_config::<Hoshiguma>() else { return };
        if *outcome == Fatal::Held && a.flag(Flag::Undeadable) {
            let limit = (c.cap * a.max_hp() - 1.).max(0.);
            let state = b.actor_mut(i).content_mut().get_or_default::<State>();
            if let Some(ego) = &mut state.ego {
                ego.pool = limit;
            } else {
                enter_ego(b, i, limit);
            }
        }
    });
    on_kit_tick::<Hoshiguma>(h, |b, _, slots| {
        for &i in slots {
            if let Some(c) = b.actors()[i].unit_config::<Hoshiguma>().copied() {
                talents_tick(b, i, c);
            }
        }
    });
    h.on_skill_open.on(0, false, |b, i, skill| {
        if skill.id == S1 {
            let mut buff = Buff::new(KARMA, Value::Null);
            buff.injury.observe = Some(counter);
            b.actor_mut(i).put(buff);
        }
    });
    h.on_before_attack
        .on(0, false, |b, i, targets, _, profile| {
            let a = &b.actors()[i];
            let Some(c) = a.unit_config::<Hoshiguma>() else {
                return;
            };
            let Some(skill) = a.skill_definition().filter(|_| a.active) else {
                return;
            };
            let state = a.content().get::<State>();
            if skill.id == S2 && state.is_some_and(|s| s.shield.is_some()) {
                profile.hits = 3;
                profile.attack_scale = c.throw_scale;
                // The target cap applies to the ordered list of enemies in range plus those she blocks.
                *targets = b.targets_filtered(i, false, false, true);
            } else if skill.id == S3 && state.is_some_and(|s| s.dying) {
                profile.hits = 4;
            }
        });
    h.on_skill_spell.on(0, false, |b, i, skill| {
        let a = &b.actors()[i];
        if skill.id != S2 {
            return;
        }
        let Some(c) = a.unit_config::<Hoshiguma>().copied() else {
            return;
        };
        let (r, col) = a.tile();
        let (fr, fc) = a.front_tile();
        let sh = Shield {
            angle: atan2(f64::from(fr - r), f64::from(fc - col)),
            turned: 0.,
        };
        b.actor_mut(i)
            .content_mut()
            .get_or_default::<State>()
            .shield = Some(sh);
        shield_pulse(b, i, sh, c);
    });
    h.on_skill_tick.on_kit::<Hoshiguma>(|b, i, skill| {
        let dt = b.dt();
        if skill.id != S2 {
            return;
        }
        let a = &b.actors()[i];
        let Some(c) = a.unit_config::<Hoshiguma>().copied() else {
            return;
        };
        let Some(mut sh) = a.content().get::<State>().and_then(|s| s.shield) else {
            return;
        };
        shield_pulse(b, i, sh, c);
        if !b.actors()[i].active {
            return;
        }
        let speed = if touching(b, i, sh).next().is_some() {
            1. - SHIELD_SLOW
        } else {
            1.
        };
        sh.turned += SHIELD_SPEED * speed * dt;
        b.actor_mut(i)
            .content_mut()
            .get_or_default::<State>()
            .shield = Some(sh);
        if sh.turned >= SHIELD_TURN - 1e-9 {
            b.end_skill(i);
        }
    });
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        let a = b.actor_mut(i);
        if a.unit_config::<Hoshiguma>().is_some() {
            a.remove(KARMA);
            a.content_mut().get_or_default::<State>().shield = None;
            b.stop_pulses(i, SHIELD);
        }
    });
    h.on_skill_stopped.on(0, false, |b, i| {
        let a = b.actor_mut(i);
        let Some(c) = a.unit_config::<Hoshiguma>().copied() else {
            return;
        };
        if !a.skill_definition().is_some_and(|skill| skill.id == S3) || !a.alive || a.hidden {
            return;
        }
        let state = a.content_mut().get_or_default::<State>();
        if state.dying {
            return;
        }
        state.dying = true;
        a.resume_skill_without_events();
        a.set_skill_time_left(Some(c.dying_duration));
        let mut buff = Buff::new(DYING, Value::Null);
        buff.left = c.dying_duration;
        buff.flags = json!({"noSp":true,"silence":true});
        a.put(buff);
    });
    h.on_skill_end.on(0, false, |b, i, _| {
        let a = b.actor_mut(i);
        if a.unit_config::<Hoshiguma>().is_none() {
            return;
        }
        let dying = std::mem::take(&mut a.content_mut().get_or_default::<State>().dying);
        if dying {
            a.remove(DYING);
            if a.alive && !a.hidden {
                b.retreat(i, DeathReason::Retreat, false, true);
            }
        }
    });
    h.on_hp_damage.on(-60, false, |b, j, hit, hp| {
        let over = hp.amount - b.actors()[j].hp();
        if over >= 0. {
            if let Some(&i) = shelters(b, j).first() {
                b.lose_hp(i, over, hit.credit, &["skill", "hsgma2:shoulder"]);
            }
        }
    });
    h.on_fatal.on(fatal_order::UNDEADABLE, false, |b, j, _, _, outcome| {
        if !shelters(b, j).is_empty() {
            outcome.hold();
        }
    });
    h.on_damage_output.from_kit::<Hoshiguma>(-20, false, |b, j, hit, _| {
        let Some(i) = hit.source else { return };
        let a = &b.actors()[i];
        let Some(c) = a.unit_config::<Hoshiguma>() else {
            return;
        };
        let t = &b.actors()[j];
        if !a.active
            || c.module <= 0.
            || !hit.is_attack()
            || hit.attack_type != AttackType::Normal
            || hit.tags.contains(&ASTX)
            || hit.kind == DamageType::Element
            || !t.is_enemy()
            || !t.alive
            || t.hp() <= 0.
        {
            return;
        }
        let mut extra = DamageEvent::classified(
            Some(i), DamageType::Arts, a.s.atk * c.module,
            DamagePath::NotApplicable,
            AttackType::Addition,
        );
        extra.parent_attack = Some(hit.is_attack());
        extra.tags = vec!["module", ASTX];
        b.deal_damage(j, extra);
    });
}
