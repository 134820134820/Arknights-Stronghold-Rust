use super::*;
use serde_json::json;
use simcore_engine::engine::{
    AttackType, Battle, Buff, Calculation, DamageEvent, DeathReason, HealOptions, hooks::Hooks,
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
    berserk: Option<f64>,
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
    elapsed: f64,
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
    if let Some(mut ego) = state.ego {
        if !a.alive || a.hidden {
            leave_ego(b, i);
        } else {
            let surplus = a.hp() - 1.;
            if surplus > 0. && ego.pool > 0. {
                let used = surplus.min(ego.pool);
                ego.pool -= used;
                a.set_current_hp(a.hp() - used);
            }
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

    let a = b.actor_mut(i);
    if c.high <= c.low
        || [c.res_start, c.res_end, c.atk_start, c.atk_end]
            .iter()
            .all(|&v| v == 0.)
    {
        return;
    }
    if !a.alive || a.hidden {
        a.remove(BERSERK);
        a.content_mut().get_or_default::<State>().berserk = None;
        return;
    }
    let f = ((c.high - a.hp_ratio()) / (c.high - c.low)).clamp(0., 1.);
    let state = a.content_mut().get_or_default::<State>();
    if state.berserk.is_some_and(|old| (old - f).abs() < 1e-4) {
        return;
    }
    let res = c.res_start + (c.res_end - c.res_start) * f;
    let atk =
        c.atk_start + (c.atk_end - c.atk_start) * f + if f >= 1. - 1e-9 { c.extra } else { 0. };
    if res == 0. && atk == 0. {
        state.berserk = None;
        a.remove(BERSERK);
    } else {
        state.berserk = Some(f);
        let mut mods = serde_json::Map::new();
        if res != 0. {
            mods.insert("resFlat".into(), json!(res));
        }
        if atk != 0. {
            mods.insert("atkPct".into(), json!(atk));
        }
        a.put(Buff::new(BERSERK, Value::Object(mods)));
    }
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
    let targets = touching(b, i, sh).collect::<Vec<_>>();
    for j in targets {
        b.status(i, j, Status::Sluggish, c.sluggish);
        if !b.actors()[j].alive {
            continue;
        }
        let mut hit = DamageEvent::new(
            Some(i),
            DamageType::Arts,
            b.actors()[i].s.atk * c.shield_scale,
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
    let mut hit = DamageEvent::new(Some(i), DamageType::Arts, a.s.atk * scale);
    hit.calculation = Calculation::Precomputed;
    hit.ignore_select = true;
    hit.is_skill = skill;
    hit.tags = if skill {
        vec!["skill", "counter"]
    } else {
        vec!["module", ASTX, "counter"]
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
        for i in 0..b.operator_count() {
            install_module(b, i);
        }
    });
    h.install_unit.on(0, false, install_module);
    h.on_deploy.on(0, false, |b, i, _| {
        if b.actors()[i].unit_config::<Hoshiguma>().is_some() {
            b.actor_mut(i).content_mut().insert(State::default());
            leave_ego(b, i);
        }
    });
    h.on_hp_damage.on(-50, false, |b, i, _, hp| {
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
        if let Some(ego) = &mut state.ego {
            ego.last_hurt = now;
            if ego.pool + hp.amount < cap {
                ego.pool += hp.amount;
                hp.amount = 0.;
            } else {
                state.overflow = true;
            }
        } else if hp.amount >= before {
            let over = hp.amount - before;
            if over < cap {
                hp.amount = (before - 1.).max(0.);
                enter_ego(b, i, over);
            } else {
                state.overflow = true;
            }
        }
    });
    h.on_fatal.on(-40, false, |b, i, _, amount, prevented| {
        let a = &b.actors()[i];
        let Some(c) = a.unit_config::<Hoshiguma>() else {
            return;
        };
        if *prevented {
            return;
        }
        let cap = c.cap * a.max_hp();
        let state = b.actor_mut(i).content_mut().get_or_default::<State>();
        let overflow = std::mem::take(&mut state.overflow);
        let pool = state.ego.map_or(0., |ego| ego.pool) + amount;
        if !state.dying && (overflow || pool >= cap) {
            return;
        }
        *prevented = true;
        if let Some(ego) = &mut state.ego {
            ego.pool = pool.min(cap);
        } else {
            enter_ego(b, i, pool.min(cap));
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
            if skill.id == S2 && state.is_none_or(|s| s.shield.is_none()) {
                profile.hits = 3;
                profile.attack_scale = c.throw_scale;
                // The target cap applies to the ordered list of enemies in range plus those she blocks.
                *targets = b.targets_filtered(i, false, false, true);
            } else if skill.id == S3 && state.is_some_and(|s| s.dying) {
                profile.hits = 4;
            }
        });
    h.on_skill_attack_performed.on(0, false, |b, i, _| {
        let a = &b.actors()[i];
        if !a.skill_definition().is_some_and(|skill| skill.id == S2)
            || a.content()
                .get::<State>()
                .is_some_and(|s| s.shield.is_some())
        {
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
            elapsed: 0.,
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
        sh.elapsed += dt;
        while sh.elapsed + 1e-9 >= c.pulse_interval {
            sh.elapsed -= c.pulse_interval;
            shield_pulse(b, i, sh, c);
            if !b.actors()[i].active {
                return;
            }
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
        for i in shelters(b, j) {
            let before = b.actors()[j].hp();
            if hp.amount >= before {
                let over = hp.amount - before;
                hp.amount = (before - 1.).max(0.);
                b.lose_hp(i, over, hit.credit, &["skill", "hsgma2:shoulder"]);
            }
        }
    });
    h.on_fatal.on(-40, false, |b, j, _, _, prevented| {
        if !*prevented && !shelters(b, j).is_empty() {
            *prevented = true;
        }
    });
    h.on_damage_output.on(-20, false, |b, j, hit, _| {
        let Some(i) = hit.source else { return };
        let a = &b.actors()[i];
        let Some(c) = a.unit_config::<Hoshiguma>() else {
            return;
        };
        let t = &b.actors()[j];
        if !a.active
            || c.module <= 0.
            || !hit.is_attack
            || hit.attack_type != AttackType::Normal
            || hit.tags.contains(&ASTX)
            || hit.kind == DamageType::Element
            || !t.is_enemy()
            || !t.alive
            || t.hp() <= 0.
        {
            return;
        }
        let mut extra = DamageEvent::new(Some(i), DamageType::Arts, a.s.atk * c.module);
        extra.attack_type = AttackType::Addition;
        extra.calculation = Calculation::Precomputed;
        extra.parent = Some(Box::new(hit.clone()));
        extra.tags = vec!["module", ASTX];
        b.deal_damage(j, extra);
    });
}
