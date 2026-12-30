// 闪灵.
use super::*;
use serde_json::json;
use simcore_engine::engine::Battle;

pub(super) const SKILLS: &[&str] = &["skchr_shining_1", "skchr_shining_2", "skchr_shining_3"];
const DEF: &str = "talent:shining:def";
const SKILL_DEF: &str = "skill:shining:def";
const BARRIER: &str = "shining:barrier";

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
    u.kit_config = Some(std::sync::Arc::new(Shining {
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
    let source = &b.actors()[i];
    let on = source.alive && !source.hidden && (!field || source.active);
    let allies = b.aura_allies(i, if field { SKILL_DEF } else { DEF }, on, |b, j| b.in_current_range(i, j));
    let all = 0..b.actors().len();
    b.lease_strongest_by(
        all,
        if field { SKILL_DEF } else { DEF },
        i,
        |b, j| {
            allies.contains(&j).then(|| match field {
                true => c.field_def,
                false => c.def + if b.low_ground(j) { c.ground_def } else { 0. },
            })
        },
        |_, _, def| if field { json!({"defPct": def}) } else { json!({"defFlat": def}) },
    );
}

fn grant_barrier(b: &mut Battle, i: usize, j: usize, c: Shining) {
    let shield = b.actors()[i].attack() * c.barrier;
    let duration = c.barrier_duration;
    if !b.actors()[j].alive || shield <= 0. || duration <= 0. {
        return;
    }
    // When a stronger shield takes priority, preserve the remaining absorption and expiry of the waiting shield.
    b.apply_strongest(j, BARRIER, duration, c.barrier_def,
        json!({"shield":shield,"defPct":c.barrier_def}), Some(i));
}

pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, i| {
        let Some(c) = b.actors()[i].unit_config::<Shining>().copied() else {
            return;
        };
        if c.def > 0. || c.ground_def > 0. {
            b.hold_aura_on(i, Watch::ALLIES, move |b| range_aura(b, i, c, false));
        }
        if c.field_def > 0. {
            b.hold_aura_on(i, Watch::ALLIES, move |b| range_aura(b, i, c, true));
        }
    });
    h.on_attack_heal.on(0, false, |b, i, j, skill, _, _| {
        if skill && let Some(c) = b.actors()[i].unit_config::<Shining>().copied() {
            grant_barrier(b, i, j, c);
        }
    });
    h.on_heal.modifier(None, 0, |b, i, j, amount, opts| {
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
