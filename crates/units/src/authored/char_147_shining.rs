// 闪灵.
use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, Flag};
use std::rc::Rc;

pub(super) const SKILLS: &[&str] = &["skchr_shining_1", "skchr_shining_2", "skchr_shining_3"];
const DEF: &str = "talent:shining:def";
const SKILL_DEF: &str = "skill:shining:def";
const BARRIER: &str = "shining:barrier";
const BARRIER_DEF: &str = "shining:barrierDef";

#[derive(Clone, Copy, Debug)]
struct Shining {
    def: f64,
    ground_def: f64,
    field_def: f64,
    barrier: f64,
    barrier_def: f64,
    barrier_duration: f64,
    heal_scale: f64,
    heal_hp: Option<f64>,
}

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let talents = &d["namedTalents"];
    let module = &d["moduleTalents"];
    let trait_bb = &d["traitBb"];
    s.trigger_heal = Some(true);
    match s.id.as_str() {
        "skchr_shining_2" => {
            s.kind = instant_kind(s.charges);
            s.attack.enabled = true;
            s.attack.heal_scale = Some(1.);
        }
        _ => {
            push_mod(&mut s.mods, "atkPct", n(bb, "atk", 0.));
            if s.id == SKILLS[0] {
                push_mod(&mut s.mods, "aspd", n(bb, "attack_speed", 0.));
            }
        }
    }
    // 法典 ASPD and the module bonuses (ATK with S2, SP with S3) are added when the talents are installed,
    // before the bonds' buffs.
    for (key, attribute, value) in [
        (
            "talent:shining:aspd",
            "aspd",
            n(&talents[1]["bb"], "attack_speed", 0.),
        ),
        (
            "talent:shining:s2",
            "atkPct",
            if s.id == SKILLS[1] {
                n(module, "atk", 0.)
            } else {
                0.
            },
        ),
        (
            "talent:shining:s3",
            "spRecoveryFlat",
            if s.id == SKILLS[2] {
                n(module, "sp_recovery_per_sec", 0.)
            } else {
                0.
            },
        ),
    ] {
        if value.is_finite() && value != 0. {
            u.talents.push(Talent::Permanent {
                key: key.into(),
                mods: vec![(attribute.into(), value)],
            });
        }
    }
    u.kit_config = Some(Rc::new(Shining {
        def: n(&talents[0]["bb"], "def", 0.),
        ground_def: n(&talents[0]["bb"], "def_lowland", 0.),
        field_def: if s.id == SKILLS[2] {
            n(bb, "def", 0.)
        } else {
            0.
        },
        barrier: n(bb, "atk_scale", 0.),
        barrier_def: n(bb, "def", 0.),
        barrier_duration: n(bb, "duration", 0.),
        heal_scale: n(trait_bb, "heal_scale", 1.),
        heal_hp: num(&trait_bb["hp_ratio"]),
    }));
    Ok(())
}

fn range_aura(b: &mut Battle, i: usize, c: Shining, field: bool) {
    let key = if field { SKILL_DEF } else { DEF };
    let strength = |c: &Shining| {
        if field {
            c.field_def
        } else {
            c.def + c.ground_def
        }
    };
    let tiles = b.actors()[i].range_keys().to_vec();
    for j in 0..b.actors().len() {
        let ally = &b.actors()[j];
        let (r, col) = ally.tile();
        if !ally.alive
            || ally.hidden
            || ally.is_enemy()
            || ally.device
            || j != i && ally.flag(Flag::Isolated)
            || !tiles.contains(&((r * 21 + col) as u16))
        {
            continue;
        }
        if ally.buffs().iter().any(|buff| {
            buff.key == key
                && buff.left > 0.05
                && buff.source.is_some_and(|source| {
                    source != i
                        && b.actors()[source].alive
                        && b.actors()[source]
                            .unit_config::<Shining>()
                            .is_some_and(|old| strength(old) > strength(&c))
                })
        }) {
            continue;
        }
        let mods = if field {
            json!({"defPct": c.field_def})
        } else {
            json!({"defFlat": c.def + if b.low_ground(j) { c.ground_def } else { 0. }})
        };
        let mut buff = Buff::new(key, mods);
        buff.left = 0.25; // lifetime of each aura refresh, in seconds
        buff.source = Some(i);
        b.actor_mut(j).put(buff);
    }
}

fn sync_barrier(b: &mut Battle, j: usize, _: &Buff) {
    if !b.actors()[j].buffs().iter().any(|buff| buff.key == BARRIER) {
        b.actor_mut(j).remove(BARRIER_DEF);
    }
}

fn grant_barrier(b: &mut Battle, i: usize, j: usize, c: Shining) {
    let shield = b.actors()[i].attack() * c.barrier;
    let duration = c.barrier_duration;
    if !b.actors()[j].alive || shield <= 0. || duration <= 0. {
        return;
    }
    let mut buff = Buff::new(BARRIER, Value::Null);
    buff.set_absorption(shield);
    buff.left = duration;
    buff.source = Some(i);
    buff.on_injury_remove = Some(sync_barrier);
    buff.on_expire = Some(sync_barrier);
    buff.independent_limit = Some(99); // separate barriers held at once
    let a = b.actor_mut(j);
    a.put(buff);
    let mut def = Buff::new(BARRIER_DEF, json!({"defPct": c.barrier_def}));
    // A refreshed DEF buff keeps its first source and the longer time: a second 闪灵's barrier on the same
    // ally only extends the DEF buff of the first.
    let held = a.buffs().iter().find(|buff| buff.key == BARRIER_DEF);
    def.left = held.map_or(duration, |buff| duration.max(buff.left));
    def.source = held.map_or(Some(i), |buff| buff.source);
    a.put(def);
}

pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, i| {
        let Some(c) = b.actors()[i].unit_config::<Shining>().copied() else {
            return;
        };
        if c.def > 0. || c.ground_def > 0. {
            b.every_owned_effect(i, 0.2, true, move |b| {
                if b.actors()[i].alive && !b.actors()[i].hidden {
                    range_aura(b, i, c, false);
                }
                true
            });
        }
        if c.field_def > 0. {
            b.every_owned_effect(i, 0.2, true, move |b| {
                if b.actors()[i].alive && !b.actors()[i].hidden && b.actors()[i].active {
                    range_aura(b, i, c, true);
                }
                true
            });
        }
    });
    h.on_attack_heal.on(0, false, |b, i, j, skill, _, _| {
        if skill && let Some(c) = b.actors()[i].unit_config::<Shining>().copied() {
            grant_barrier(b, i, j, c);
        }
    });
    h.on_heal.on(0, false, |b, i, j, amount, opts| {
        let Some(i) = i else { return };
        if !opts.regen
            && let Some(c) = b.actors()[i].unit_config::<Shining>()
            && c.heal_scale != 1.
            && c.heal_hp.map_or_else(
                || b.low_ground(j),
                |hp| b.actors()[j].hp_ratio() <= hp + 1e-9,
            )
        {
            *amount *= c.heal_scale;
        }
    });
}
