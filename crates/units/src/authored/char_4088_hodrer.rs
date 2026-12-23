use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, BuffTicker, DamageEvent, Flag, HealOptions};
use std::{collections::BTreeSet, rc::Rc};

const S1: &str = "skchr_hodrer_1";
const S2: &str = "skchr_hodrer_2";
const S3: &str = "skchr_hodrer_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

#[derive(Debug)]
struct Hodrer {
    heal: f64,
    stun: f64,
    chance: f64,
    first_stun: f64,
    held: f64,
    free: f64,
    blocked: f64,
    protect: f64,
    boost: f64,
    area: Range,
    smoke: f64,
    loss: f64,
}

#[derive(Debug, Default)]
struct Tracks {
    first_stun: BTreeSet<usize>,
    marks: Option<BTreeSet<usize>>,
    activation: u32,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    let tb = &d["traitBb"];
    let mut mods = Vec::new();
    let heal_scale = n(tb, "heal_scale", 1.);
    if heal_scale != 1. {
        unit.talents.push(Talent::Permanent {
            key: "trait:hodrer:heal".into(),
            mods: vec![("healingTakenMul".into(), heal_scale)],
        });
    }
    match skill.id.as_str() {
        S1 => {
            skill.kind = instant_kind(skill.charges);
            skill.attack.enabled = true;
            skill.attack.attack_scale = Some(n(bb, "atk_scale", 1.));
        }
        S2 => {
            skill.kind = SkillKind::Toggle;
            bat_layered(
                &d["skill"],
                &mut mods,
                bat_mod(n(bb, "base_attack_time", 0.), unit.stats.bat, false),
            );
            push_mod(&mut mods, "blockCnt", n(bb, "block_cnt", 0.));
            let atk = n(bb, "atk", 0.);
            if atk != 0. {
                unit.talents.push(Talent::Permanent {
                    key: "skill:hodrer:s2passive".into(),
                    mods: vec![("atkPct".into(), atk)],
                });
            }
        }
        _ => {
            push_mod(&mut mods, "hpPct", n(bb, "max_hp", 0.));
            push_mod(&mut mods, "atkPct", n(bb, "atk", 0.));
            skill.range_extend = Some(n(bb, "ability_range_forward_extend", 0.) as i32);
        }
    }
    skill.mods.extend(mods);
    unit.kit_config = Some(Rc::new(Hodrer {
        heal: match skill.id.as_str() {
            S1 => n(bb, "hp_ratio", 0.),
            S3 => n(bb, "attack@hp_ratio", 0.),
            _ => 0.,
        },
        stun: n(bb, "attack@stun", 0.),
        chance: n(bb, "attack@buff_prob", 0.),
        first_stun: n(&d["moduleTalents"], "stun", 0.),
        held: n(t0, "atk_scale", 1.),
        free: n(t0, "atk_scale_2", 1.),
        blocked: n(tb, "damage_scale", 1.),
        protect: n(t1, "damage_resistance", 0.),
        boost: n(t1, "damage_scale", 1.),
        area: grid(&d["namedTalents"][1]["rangeGrid"]).unwrap_or_else(|| vec![[0, -1], [0, 0]]),
        smoke: n(bb, "attack@damage", 0.),
        loss: n(bb, "attack@value", 0.),
    }));
    Ok(())
}

fn aura(b: &mut Battle, i: usize) {
    let source = &b.actors()[i];
    let Some(c) = source.unit_config::<Hodrer>() else {
        return;
    };
    if !source.alive || source.hidden || !(c.protect > 0. || c.boost != 1.) {
        return;
    }
    let (protect, boost) = (c.protect, c.boost);
    let targets: Vec<_> = (0..b.actors().len())
        .filter(|&j| {
            let a = &b.actors()[j];
            a.alive
                && !a.hidden
                && !a.is_enemy()
                && !a.is_device()
                && (i == j || !a.flag(Flag::Isolated))
                && b.inside_range(i, j, &c.area)
        })
        .collect();
    for j in targets {
        if protect > 0. {
            b.apply_strongest(
                j,
                "protect",
                0.25 + 0.1,
                protect,
                json!({"physTakenMul":1. - protect,"artsTakenMul":1. - protect}),
                Some(i),
            );
        }
        if boost != 1. {
            b.apply_strongest(
                j,
                "talent:hodrer:dmgUp",
                0.25 + 0.1,
                boost,
                json!({"physDealtMul":boost}),
                Some(i),
            );
        }
    }
}

fn smoke_key(i: usize) -> String {
    format!("skill:hodrer:smoke:{}", i + 1)
}

fn mark(b: &mut Battle, i: usize, j: usize) {
    let Some(damage) = b.actors()[i].unit_config::<Hodrer>().map(|c| c.smoke) else {
        return;
    };
    if !b.actors()[j].alive || b.actors()[j].flag(Flag::Invulnerable) {
        return;
    }
    let state = b.actor_mut(i).content_mut().get_or_default::<Tracks>();
    if !state.marks.as_mut().is_some_and(|set| set.insert(j)) {
        return;
    }
    let mut buff = Buff::new(&smoke_key(i), Value::Null);
    buff.source = Some(i);
    buff.ticker = Some(BuffTicker {
        interval: 1.,
        acc: 0.,
        data: damage,
        tick: |b, j, buff| {
            if let Some(tick) = buff.ticker.filter(|t| t.data > 0.) {
                let hit = DamageEvent::periodic(tick.data, buff.source);
                b.deal_damage(j, hit);
            }
        },
    });
    b.actor_mut(j).put(buff);
}

pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, i| {
        if b.actors()[i]
            .unit_config::<Hodrer>()
            .is_some_and(|c| c.protect > 0. || c.boost != 1.)
        {
            b.every_owned_effect(i, 0.25, false, move |b| {
                aura(b, i);
                true
            });
        }
    });
    h.on_battle_start.on(0, false, |b| {
        for i in 0..b.operator_count() {
            aura(b, i);
        }
    });
    h.on_deploy.on(0, false, |b, i, _| {
        if b.actors()[i].unit_config::<Hodrer>().is_some() {
            b.actor_mut(i)
                .content_mut()
                .get_or_default::<Tracks>()
                .first_stun
                .clear();
            aura(b, i);
        }
    });
    h.on_attack.on(0, false, |b, i, _, is_skill, _| {
        let a = &b.actors()[i];
        if let Some(c) = a.unit_config::<Hodrer>().filter(|c| c.heal > 0.)
            && (is_skill || a.active)
        {
            b.heal_with_options(i, i, a.max_hp() * c.heal, HealOptions::SELF);
        }
    });
    h.on_skill_open.on(0, false, |b, i, skill| {
        if skill.id != S3 {
            return;
        }
        let loss = b.actors()[i].unit_config::<Hodrer>().unwrap().loss;
        let state = b.actor_mut(i).content_mut().get_or_default::<Tracks>();
        state.activation += 1;
        state.marks = Some(BTreeSet::new());
        let activation = state.activation;
        b.every_owned_effect(i, 1., false, move |b| {
            let a = &b.actors()[i];
            if !a.alive
                || a.hidden
                || !a.active
                || !a
                    .content()
                    .get::<Tracks>()
                    .is_some_and(|s| s.activation == activation && s.marks.is_some())
            {
                return false;
            }
            b.apply_skipped_loss(i, loss, Some(i), &["hodrer:smoke"]);
            true
        });
    });
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        let Some(state) = b.actor_mut(i).content_mut().get_mut::<Tracks>() else {
            return;
        };
        if let Some(marks) = state.marks.take() {
            let key = smoke_key(i);
            for j in marks {
                b.actor_mut(j).remove(&key);
            }
        }
    });
    h.on_damage_hit.on(10, false, |b, j, hit| {
        let Some(i) = hit.source else { return };
        if let Some(c) = b.actors()[i].unit_config::<Hodrer>()
            && b.actors()[j].is_enemy()
        {
            let a = &b.actors()[i];
            let (stun, chance, first, held, free, blocked) =
                (c.stun, c.chance, c.first_stun, c.held, c.free, c.blocked);
            let active = a.active;
            let id = a
                .unit_content()
                .and_then(|d| d.skill.as_ref())
                .map(|s| s.id.as_str())
                .unwrap_or("");
            let s2 = active && id == S2;
            let s3 = active && id == S3;
            if b.actors()[j].blocker() == Some(i) {
                hit.multiplier *= blocked;
            }
            if hit.is_attack && !hit.cancel {
                if s2 || (s3 && b.actors()[j].alive && b.rng_draw() < chance) {
                    b.status(i, j, Status::Stun, stun);
                }
                if first > 0.
                    && b.actors()[j].alive
                    && b.actors()[j].blocker() == Some(i)
                    && b.actor_mut(i)
                        .content_mut()
                        .get_or_default::<Tracks>()
                        .first_stun
                        .insert(j)
                {
                    b.status(i, j, Status::Stun, first);
                }
                hit.amount *= if b.actors()[j]
                    .buffs()
                    .iter()
                    .any(|x| matches!(x.key.as_str(), "stun" | "bind"))
                {
                    held
                } else {
                    free
                };
            }
            if s3 {
                mark(b, i, j);
            }
        } else if b.actors()[i].is_enemy() {
            mark(b, j, i);
        }
    });
}
