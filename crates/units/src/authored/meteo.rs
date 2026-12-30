use super::*;
use simcore_engine::engine::Payload;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff};
use simcore_model::projectile_flight::flight;
use std::{cell::Cell, rc::Rc};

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
    unit.kit_config = Some(std::sync::Arc::new(BlastContent {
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

// S2: the best target in range at the cast's start, then on the strike a bomb thrown at it. A target dead by
// then takes the bomb with it.
fn throw_bomb(battle: &mut Battle, i: usize) {
    let Some(primary) = battle.spell_targets(i).first().copied().filter(|&j| battle.actors()[j].alive) else {
        return;
    };
    let Some(config) = battle.actors()[i].unit_config::<BlastContent>().copied() else {
        return;
    };
    let Some(b) = config.burst else { return };
    let proc = config.probability > 0.0 && battle.rng_draw() < config.probability;
    let from = battle.actors()[i].position();
    let speed = flight("projectile_meteo_s2").speed;
    let shell = battle.payload(i);
    let bonus = proc.then(|| bonus_scale(battle, i, config));
    let stopped = Rc::new(Cell::new(false));
    let landed = stopped.clone();
    let shot = battle.projectile_from(i, from, primary, speed, true, move |battle, _, x, y| {
        if !landed.replace(true) {
            let victims = battle.foes_overlapping_circle((x, y), b.radius);
            blast(battle, shell, config, b, &victims, bonus);
        }
    });
    battle.cast_waits_for_shot(i, shot);
    hold_bomb(battle, shell, stopped, move |battle| blast(battle, shell, config, b, &[primary], bonus));
}

fn hold_bomb(battle: &mut Battle, shell: Payload, stopped: Rc<Cell<bool>>, hit: impl FnOnce(&mut Battle) + 'static) {
    battle.after_effect(battle.dt(), false, move |battle| {
        if stopped.get() {
            return;
        }
        if shell.source(battle).is_some_and(|i| battle.actors()[i].can_act()) {
            hold_bomb(battle, shell, stopped, hit);
        } else {
            stopped.set(true);
            hit(battle);
        }
    });
}

fn blast(battle: &mut Battle, shell: Payload, config: BlastContent, b: Burst, victims: &[usize], bonus: Option<f64>) {
    let factor = bonus.map_or(1., |cached| {
        shell.source(battle).map_or(cached, |i| bonus_scale(battle, i, config))
    });
    let amount = shell.attack(battle) * b.scale * factor;
    for &j in victims {
        let mut hit = shell.hit(battle, DamageType::Phys, amount, DamagePath::Ranged, AttackType::Normal);
        hit.is_skill = true;
        if b.def != 0.0 && b.duration > 0.0 && battle.actors()[j].alive {
            let i = hit.credit.unwrap();
            let mut buff = Buff::new(&format!("meteo:def:{}", i + 1), json!({"defFlat": b.def}));
            buff.left = b.duration;
            buff.source = hit.source;
            battle.actor_mut(j).put(buff);
        }
        battle.deal_damage(j, hit);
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
            .from_unit(i, 0, false, |b, source, target, damage| {
                if damage.is_attack() && b.actors()[target].is_enemy() {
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
                throw_bomb(b, i);
            }
        });
    }
}
