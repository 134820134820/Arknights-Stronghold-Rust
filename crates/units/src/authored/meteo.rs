use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff};
use std::rc::Rc;

pub(super) const SKILLS: &[&str] = &["skchr_meteo_1", "skchr_meteo_2"];
const S2: &str = "skchr_meteo_2";

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let tb = &d["traitBb"];
    let t = &d["namedTalents"][0]["bb"];
    let val = |key, default| n(bb, key, default);
    skill.kind = instant_kind(skill.charges);
    let burst = skill.id == S2;
    if !burst {
        skill.attack.enabled = true;
        skill.attack.attack_scale = Some(val("atk_scale", 1.0));
        skill.attack.splash_radius = Some(2.0);
    }
    let bonus = n(t, "atk", 0.0);
    unit.kit_config = Some(Rc::new(BlastContent {
        probability: n(t, "prob", 0.0),
        bonus,
        // The next-attack bonus adds to other percentage ATK
        // bonuses.
        bonus_layer: crate::layers::passive_layer_mod(d, "天赋 1", "atk", Some(bonus))
            .map(|(key, _)| key),
        burst: burst.then(|| Burst {
            scale: val("atk_scale", 1.0),
            def: val("def", 0.0),
            duration: val("duration", 0.0),
            radius: 1.2, // S2's blast radius
        }),
    }));
    let pierce = n(tb, "def_penetrate_fixed", 0.0);
    if pierce != 0.0 {
        unit.talents.push(Talent::Permanent {
            key: "meteo:pierce".into(),
            mods: vec![("defIgnoreFlat".into(), pierce)],
        });
    }
    unit.install_owned_hooks = Some(install_owned);
    Ok(())
}

#[derive(Clone, Copy, Debug)]
struct BlastContent {
    probability: f64,
    bonus: f64,
    bonus_layer: Option<&'static str>,
    burst: Option<Burst>,
}

#[derive(Clone, Copy, Debug)]
struct Burst {
    scale: f64,
    def: f64,
    duration: f64,
    radius: f64,
}

// S2: the best target in range is taken when the cast starts. When the spell fires, every enemy within the
// splash radius of it is hit, with one talent roll for the whole burst (the burst is not an attack), then
// DEF is cut. If the target is dead by then, there is no burst.
fn burst(battle: &mut Battle, i: usize) {
    let Some(config) = battle.actors()[i].unit_config::<BlastContent>().copied() else {
        return;
    };
    let Some(b) = config.burst else { return };
    let Some(primary) = battle.spell_targets(i).first().copied().filter(|&j| battle.actors()[j].alive) else {
        return;
    };
    let (x, y) = (battle.actors()[primary].x, battle.actors()[primary].y);
    let victims = battle.foes_overlapping_circle((x, y), b.radius);
    let proc = config.probability > 0.0 && battle.rng_draw() < config.probability;
    let amount = battle.actors()[i].s.atk
        * b.scale
        * if proc {
            bonus_scale(battle, i, config)
        } else {
            1.0
        };
    for &j in &victims {
        battle.damage_non_attack(i, j, DamageType::Phys, amount);
    }
    if b.def != 0.0 && b.duration > 0.0 {
        for &j in &victims {
            if battle.actors()[j].alive {
                let mut buff = Buff::new("meteo:def", json!({"defFlat": b.def}));
                buff.left = b.duration;
                buff.source = Some(i);
                battle.actor_mut(j).put(buff);
            }
        }
    }
}

#[derive(Debug, Default)]
struct BlastRoll(Option<f64>);

// The proc's factor on an ATK-based amount: (ATK with the bonus in its layer) / ATK.
fn bonus_scale(battle: &Battle, i: usize, config: BlastContent) -> f64 {
    let a = &battle.actors()[i];
    match config.bonus_layer {
        Some("atkPct") if a.s.atk > 0.0 => a.atk_with_multiplier(config.bonus) / a.s.atk,
        _ => 1.0 + config.bonus,
    }
}

// Damage instances from one impact share the draw, including its splash.
fn clear_roll(battle: &mut Battle, source: usize) {
    if let Some(roll) = battle
        .actor_mut(source)
        .content_mut()
        .get_mut::<BlastRoll>()
    {
        roll.0 = None;
    }
}

fn scale_attack(battle: &mut Battle, source: usize, amount: &mut f64) {
    let actor = &battle.actors()[source];
    let Some(config) = actor.unit_config::<BlastContent>().copied() else {
        return;
    };
    let scale = if let Some(scale) = actor.content.get::<BlastRoll>().and_then(|roll| roll.0) {
        scale
    } else {
        let scale = if config.probability > 0.0
            && config.bonus > 0.0
            && battle.rng_draw() < config.probability
        {
            bonus_scale(battle, source, config)
        } else {
            1.0
        };
        battle
            .actor_mut(source)
            .content_mut()
            .get_or_default::<BlastRoll>()
            .0 = Some(scale);
        scale
    };
    *amount *= scale;
}

fn install_owned(b: &mut Battle, i: usize) {
    let c = *b.actors()[i].unit_config::<BlastContent>().unwrap();
    let hooks = b.hooks_mut();
    if c.probability > 0. && c.bonus > 0. {
        hooks.on_attack_begin.on_owned(i, 0, false, |b, source| {
            if b.hook_owner() == Some(source) {
                clear_roll(b, source);
            }
        });
        hooks
            .on_damage_hit
            .on_owned(i, 0, false, |b, target, damage| {
                if let Some(source) = damage.source.filter(|&source| {
                    b.hook_owner() == Some(source)
                        && damage.is_attack
                        && b.actors()[target].is_enemy()
                }) {
                    scale_attack(b, source, &mut damage.amount);
                }
            });
    }
    if c.burst.is_some() {
        hooks.on_skill_open.on_owned(i, 0, false, |b, i, k| {
            if b.hook_owner() == Some(i) && k.id == S2 {
                let primary = b.current_range_targets(i, true, false, None, 1);
                b.set_spell_targets(i, primary);
            }
        });
        hooks.on_skill_spell.on_owned(i, 0, false, |b, i, k| {
            if b.hook_owner() == Some(i) && k.id == S2 {
                burst(b, i);
            }
        });
    }
}
