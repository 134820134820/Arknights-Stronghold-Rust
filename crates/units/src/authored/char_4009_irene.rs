use super::*;
use simcore_engine::engine::{SpGainOptions, SpSource};
use serde_json::json;
use simcore_engine::engine::{
    Battle, Buff, DamageEvent, DeathReason, hooks::Hooks,
};

const S1: &str = "skchr_irene_1";
const S2: &str = "skchr_irene_2";
const S3: &str = "skchr_irene_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];
const TIDE: [[i32; 2]; 8] = [
    [1, 0],
    [1, 1],
    [0, 0],
    [0, 1],
    [0, 2],
    [0, 3],
    [-1, 0],
    [-1, 1],
];
const JUDGMENT: [[i32; 2]; 13] = [
    [2, 0],
    [1, -1],
    [1, 0],
    [1, 1],
    [0, -2],
    [0, -1],
    [0, 0],
    [0, 1],
    [0, 2],
    [-1, -1],
    [-1, 0],
    [-1, 1],
    [-2, 0],
];
const PENETRATION: &str = "irene:penetration";
const SEAMONSTER: &str = "talent:irene:seamonster";

#[derive(Debug)]
struct Irene {
    scale: f64,
    levitate: f64,
    cut_targets: usize,
    cut_mass: f64,
    bombard_scale: f64,
    bombard_interval: f64,
    bombard_count: usize,
    probability: f64,
    penetration: f64,
    kill_sp: f64,
    skill_mul: f64,
    sword: Mods,
    grid: Range,
    rising_wind: bool,
}

#[derive(Debug, Default)]
struct Deployment {
    charge: bool,
    air_kill: bool,
    /// The attack whose first strike was S1's.
    wind: Option<u32>,
    cast_elapsed: f64,
    bombards: usize,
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
    let scale = n(bb, "atk_scale", 1.);
    if skill.id == S1 {
        skill.kind = instant_kind(skill.charges);
        skill.attack.enabled = true;
        skill.attack.hits = Some(2);
        skill.attack.attack_scale = Some(scale);
    } else if skill.id == S2 {
        skill.kind = instant_kind(skill.charges);
        skill.trigger_allies = false;
        skill.ally_targets = Some(false);
    } else {
        skill.duration = 3.5;
        skill.ally_targets = Some(true);
        skill.attack.no_attack = true;
    }
    let sword: Mods = [
        ("aspd", n(t1, "attack_speed", 0.)),
        ("atkPct", n(t1, "atk", 0.)),
    ]
    .into_iter()
    .filter(|(_, value)| *value != 0.)
    .map(|(key, value)| (key.into(), value))
    .collect();
    if !sword.is_empty() {
        unit.talents.push(Talent::Permanent {
            key: "talent:irene:sword".into(),
            mods: sword.clone(),
        });
    }
    let fixed_pen = n(tb, "def_penetrate_fixed", 0.);
    if fixed_pen != 0. {
        unit.talents.push(Talent::Permanent {
            key: "trait:irene:pierce".into(),
            mods: vec![("defIgnoreFlat".into(), fixed_pen)],
        });
    }
    unit.kit_config = Some(std::sync::Arc::new(Irene {
        scale,
        levitate: n(bb, "levitate", 0.),
        cut_targets: n(bb, "max_target", 1.).floor().max(1.) as usize,
        cut_mass: n(bb, "value", 3.),
        bombard_scale: n(bb, "multi_atk_scale", 1.),
        bombard_interval: n(bb, "multi_hit_interval", 0.3).max(0.05),
        bombard_count: n(bb, "multi_times", 10.).floor().max(0.) as usize,
        probability: n(t0, "prob", 0.),
        penetration: n(t0, "def_penetrate", 0.),
        kill_sp: n(t0, "sp", 0.),
        skill_mul: n(tb, "damage_scale", 1.),
        sword,
        grid: grid(&d["skill"]["rangeGrid"]).unwrap_or_else(|| {
            if skill.id == S2 {
                TIDE.to_vec()
            } else {
                JUDGMENT.to_vec()
            }
        }),
        rising_wind: skill.id == S1,
    }));
    Ok(())
}

fn sword_bonus(battle: &mut Battle, unit: usize) {
    let actor = &battle.actors()[unit];
    let Some(config) = actor.unit_config::<Irene>() else {
        return;
    };
    if config.sword.is_empty() {
        return;
    }
    let wanted = actor.alive
        && !actor.hidden
        && battle.actors().iter().any(|enemy| {
            enemy.alive
                && !enemy.hidden
                && enemy
                    .enemy_definition()
                    .is_some_and(|d| d.tags.iter().any(|tag| tag == "seamonster"))
        });
    let present = actor.buffs.iter().any(|buff| buff.key == SEAMONSTER);
    if wanted && !present {
        let mods = Value::Object(
            config
                .sword
                .iter()
                .map(|(key, value)| (key.clone(), json!(value)))
                .collect(),
        );
        battle.actor_mut(unit).put(Buff::new(SEAMONSTER, mods));
    } else if !wanted && present {
        battle.actor_mut(unit).remove(SEAMONSTER);
    }
}

fn skill_damage(
    b: &mut Battle,
    unit: usize,
    target: usize,
    amount: f64,
    splash: bool,
) {
    let mut damage = DamageEvent::new(Some(unit), DamageType::Phys, amount);
    damage.is_skill = true;
    damage.is_attack = false;
    damage.tags.push("skill");
    if splash {
        damage.off_target = true;
    }
    b.deal_damage(target, damage);
}

pub(super) fn install(hooks: &mut Hooks) {
    hooks.on_deploy.on(0, false, |b, unit, _| {
        if b.actors()[unit].unit_config::<Irene>().is_some() {
            b.actor_mut(unit)
                .content_mut()
                .insert(Deployment::default());
            sword_bonus(b, unit);
        }
    });
    hooks.on_battle_start.on(0, false, |b| {
        for i in 0..b.operator_count() {
            sword_bonus(b, i);
        }
    });
    on_kit_tick::<Irene>(hooks, |b, _, slots| {
        for &i in slots {
            sword_bonus(b, i);
        }
    });
    hooks.on_damage_hit.on(0, false, |b, target, damage| {
        // Her attacks can also hit allies, but this effect works on enemies only.
        if !b.actors()[target].is_enemy() {
            return;
        }
        let Some(unit) = damage.source else { return };
        let actor = &b.actors()[unit];
        let Some(config) = actor.unit_config::<Irene>() else {
            return;
        };
        let (probability, penetration) = (config.probability, config.penetration);
        if damage.is_skill {
            damage.multiplier *= config.skill_mul;
        }
        if damage.kind != DamageType::Phys || penetration <= 0. {
            return;
        }
        if actor
            .content()
            .get::<Deployment>()
            .is_some_and(|state| state.charge)
            || b.actors()[target].is_flying()
            || (probability > 0. && b.rng_draw() < probability)
        {
            b.actor_mut(unit)
                .content_mut()
                .get_or_default::<Deployment>()
                .charge = true;
            damage.def_ignore_pct += penetration;
            damage.tags.push(PENETRATION);
        }
    });
    hooks.on_damage_taken.on(0, false, |b, _, damage, _| {
        if let Some(unit) = damage.source.filter(|_| damage.tags.contains(&PENETRATION)) {
            b.actor_mut(unit)
                .content_mut()
                .get_or_default::<Deployment>()
                .charge = false;
        }
    });
    hooks
        .on_death_context
        .on(0, false, |b, target, reason, killer, _| {
            if reason != DeathReason::Killed
                || !b.actors()[target].is_enemy()
                || !b.actors()[target].is_flying()
            {
                return;
            }
            let Some(unit) = killer else { return };
            let a = &b.actors()[unit];
            let Some(sp) = a.unit_config::<Irene>().map(|c| c.kill_sp).filter(|&sp| sp > 0.) else {
                return;
            };
            if a.active {
                b.actor_mut(unit)
                    .content_mut()
                    .get_or_default::<Deployment>()
                    .air_kill = true;
            } else if a
                .content()
                .get::<Deployment>()
                .is_some_and(|state| state.wind == Some(a.attack_count()))
            {
                // S1's second strike comes after the skill was spent on the first.
                b.gain_skill_points(unit, sp, SpSource::Talent, SpGainOptions::IGNORE_LOCK);
            }
        });
    hooks.on_skill_end.on(0, false, |b, unit, _| {
        let actor = b.actor_mut(unit);
        let Some(sp) = actor.unit_config::<Irene>().map(|c| c.kill_sp) else {
            return;
        };
        if std::mem::take(&mut actor.content_mut().get_or_default::<Deployment>().air_kill)
            && actor.alive
        {
            b.gain_skill_points(unit, sp, SpSource::Talent, SpGainOptions::default());
        }
    });
    hooks.on_main_attack_hit.on(0, false, |b, unit, target, hit| {
        let actor = &b.actors()[unit];
        let Some(c) = actor.unit_config::<Irene>() else {
            return;
        };
        if !c.rising_wind
            || !hit.is_skill()
            || !b.actors()[target].is_enemy()
            || !b.actors()[target].alive
        {
            return;
        }
        // The hook follows the first of the two strikes, which levitates.
        let span = c.levitate;
        b.actor_mut(unit)
            .content_mut()
            .get_or_default::<Deployment>()
            .wind = hit.source_attack();
        b.status(unit, target, Status::Levitate, span);
    });
    hooks
        .on_before_skill_activate
        .on(0, false, |b, unit, skill, cancel| {
            if skill.id == S2
                && let Some(c) = b.actors()[unit].unit_config::<Irene>()
            {
                *cancel |= !b
                    .side_units_in_grid(unit, Some(&c.grid), Some(true), 0, false)
                    .into_iter()
                    .any(|target| !b.actors()[target].is_flying());
            }
        });
    // S2 and the opening strike of S3 choose their targets at the start of the cast. The strike lands at the
    // spell point on those still alive.
    hooks.on_skill_open.on(0, false, |b, unit, skill| {
        let Some(c) = b.actors()[unit].unit_config::<Irene>() else {
            return;
        };
        if skill.id == S2 {
            let targets = b.grid_targets(unit, &c.grid, true).into_iter().take(c.cut_targets).collect();
            b.set_spell_targets(unit, targets);
        } else if skill.id == S3 {
            // The opening strike of S3 also hits allied targets, after the enemies.
            let mut targets = b.grid_targets_unsorted(unit, &c.grid, true);
            targets.extend(b.ally_targets_in_grid(unit, &c.grid));
            b.set_spell_targets(unit, targets);
            let state = b
                .actor_mut(unit)
                .content_mut()
                .get_or_default::<Deployment>();
            state.cast_elapsed = 0.;
            state.bombards = 0;
        }
    });
    hooks.on_skill_spell.on(0, false, |b, unit, skill| {
        let targets = b.spell_targets(unit);
        if skill.id == S2
            && let Some(c) = b.actors()[unit].unit_config::<Irene>()
        {
            let (scale, span, max_mass) = (c.scale, c.levitate, c.cut_mass);
            for target in targets {
                if !b.actors()[target].alive {
                    continue;
                }
                skill_damage(
                    b,
                    unit,
                    target,
                    b.actors()[unit].attack() * scale,
                    false,
                );
                if b.actors()[target].mass() <= max_mass {
                    b.status(unit, target, Status::Levitate, span);
                }
            }
            return;
        }
        if skill.id != S3 {
            return;
        }
        let Some(c) = b.actors()[unit].unit_config::<Irene>() else {
            return;
        };
        let (scale, span) = (c.scale, c.levitate);
        for target in targets {
            if !b.actors()[target].alive {
                continue;
            }
            skill_damage(
                b,
                unit,
                target,
                b.actors()[unit].attack() * scale,
                false,
            );
            b.status(unit, target, Status::Levitate, span);
        }
    });
    hooks.on_skill_tick.on_kit::<Irene>(|b, unit, skill| {
        let dt = b.dt();
        if skill.id != S3 {
            return;
        }
        let Some(c) = b.actors()[unit].unit_config::<Irene>() else {
            return;
        };
        let (interval, count, scale, grid) = (
            c.bombard_interval,
            c.bombard_count,
            c.bombard_scale,
            c.grid.clone(),
        );
        let state = b
            .actor_mut(unit)
            .content_mut()
            .get_or_default::<Deployment>();
        state.cast_elapsed += dt;
        let due = (((state.cast_elapsed + 1e-9) / interval).floor() as usize).min(count);
        let pending = due.saturating_sub(state.bombards);
        state.bombards = due;
        for _ in 0..pending {
            let mut candidates = b.grid_targets_unsorted(unit, &grid, false);
            if candidates.is_empty() {
                candidates = b.ally_targets_in_grid(unit, &grid);
            }
            if candidates.is_empty() {
                continue;
            }
            let centre = candidates[(b.rng_draw() * candidates.len() as f64).floor() as usize];
            let (cx, cy) = b.actors()[centre].position();
            let mut foes = b.foes_overlapping_circle((cx, cy), 1.1); // S3 splash radius 1.1
            foes.extend(b.ally_targets_in_radius(unit, (cx, cy), 1.1));
            for target in foes {
                skill_damage(
                    b,
                    unit,
                    target,
                    b.actors()[unit].attack() * scale,
                    target != centre,
                );
            }
            if !b.actors()[unit].alive || !b.actors()[unit].active {
                break;
            }
        }
    });
}
