use super::helpers::{area_allies_in_cross, hurt};
use super::*;
use simcore_engine::engine::BuffTicker;

const DRIFT: usize = 0;
const STORM: usize = 1;
const CLIPS: [f64; 2] = [70. / 30., 40. / 30.]; // cast lengths of drift and storm
/// Mark is cast once, 1 s after entry at the earliest, and ignores silence. The cast lasts 2.333333 s.
const MARK: &str = "Mark";
const MARK_INITIAL: f64 = 1.;
const MARK_COOLDOWN: f64 = 9999.;
const MARK_CLIP: f64 = 70. / 30.;

#[derive(Clone, Debug)]
pub(super) struct Params {
    skills: [Value; 2],
    shield: f64,
    defense: f64,
    threshold: f64,
    damage_scale: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        skills: ["DriftSand", "SandStorm"].map(|key| input.skill(key).clone()),
        shield: input.talent_or("shield.dynamic", 0.),
        defense: input.talent_or("defup.def", 0.),
        threshold: input.talent_or("enrage.hp_ratio", 0.5),
        damage_scale: input.talent_or("enrage.damage_scale", 1.),
    }
}

#[derive(Debug)]
struct Sand {
    left: [f64; 2],
}

fn storm_tick(battle: &mut Battle, target: usize, buff: &Buff) {
    let Some(ticker) = buff.ticker else { return };
    let source = ticker.data as usize;
    let Some(params) = battle.actors()[source]
        .enemy_ability()
        .and_then(|ability| ability.config::<Params>())
    else {
        return;
    };
    let mut hit = DamageEvent::new(
        Some(source),
        DamageType::Arts,
        num(&params.skills[STORM]["bb"], "damage", 0.),
    );
    hit.can_dodge = false;
    hit.ignore_select = true;
    hit.tags = vec!["enemyAbility", "sandStorm"];
    battle.deal_damage(target, hit);
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, ability| {
        let Some(params) = ability.config::<Params>() else {
            return;
        };
        helpers::low_hp_buff(battle, i, params.threshold, "dmgDealtMul", params.damage_scale);
        let actor = battle.actor_mut(i);
        actor.content_mut().insert(Sand {
            left: params.skills.each_ref().map(|s| num(s, "initCooldown", 0.)),
        });
        if params.shield > 0. {
            let mut buff = Buff::new("ab:sandDef", json!({"defFlat": params.defense}));
            buff.persist = true;
            buff.set_absorption(params.shield);
            buff.injury.shield_types = Some(&[DamageType::Arts]);
            buff.injury.scripted_barrier = true;
            actor.put(buff);
        }
    }),
    tick_hidden: true,
    tick: Some(|battle, i, _| {
        let dt = battle.dt();
        let actor = battle.actor_mut(i);
        tick_skill(actor, MARK, MARK_INITIAL);
        // The sand shield used up switches it to its other mode for good
        if !actor.buffs().iter().any(|buff| buff.key == "ab:sandDef") {
            actor.switch_enemy_mode(1);
        }
        if let Some(sand) = battle.actor_mut(i).content_mut().get_mut::<Sand>() {
            for left in &mut sand.left {
                *left -= dt;
            }
        }
    }),
    attack_turn: Some(|battle, i, ability, _| {
        let params = ability.config::<Params>()?;
        let actor = &battle.actors()[i];
        let sand = actor.content().get::<Sand>()?;
        if !actor.can_cast_enemy_skill(battle.time(), false) {
            return None;
        }
        let now = battle.time();
        // Mark (priority 1) goes before DriftSand and SandStorm (priority 0) once, on a ready attack with a target
        // on the field. It takes that attack and deals no damage.
        if skill_ready(actor, MARK)
            && can_cast_skill(actor, now, MARK)
            && (0..battle.actors().len()).any(|j| battle.enemy_can_target(i, j, true))
        {
            let e = battle.actor_mut(i);
            let seconds = Cast::Clip(MARK_CLIP).seconds(e);
            begin_skill(e, MARK, MARK_COOLDOWN, seconds);
            return Some(seconds);
        }
        let ready = |slot: usize| {
            !params.skills[slot].is_null()
                && sand.left[slot] <= 1e-9
                && can_cast_skill(actor, now, params.skills[slot]["prefabKey"].as_str().unwrap_or_default())
        };
        let drift = ready(DRIFT);
        let storm = ready(STORM);
        if !drift && !storm {
            return None;
        }
        let targets: Vec<_> = (0..battle.actors().len())
            .filter(|&j| battle.enemy_can_target(i, j, true))
            .collect();
        if targets.is_empty() {
            return None;
        }
        let slot = match (drift, storm) {
            (true, true) => {
                let drift_priority = num(&params.skills[DRIFT], "priority", 0.);
                let storm_priority = num(&params.skills[STORM], "priority", 0.);
                if drift_priority > storm_priority
                    || (drift_priority == storm_priority && battle.rng_draw() < 0.5)
                {
                    DRIFT
                } else {
                    STORM
                }
            }
            (true, false) => DRIFT,
            _ => STORM,
        };
        let target = targets.into_iter().min_by(|&a, &b| {
            let a = &battle.actors()[a];
            let b = &battle.actors()[b];
            let hp = a.max_hp().total_cmp(&b.max_hp());
            let (ta, sa) = a.enemy_target_priority();
            let (tb, sb) = b.enemy_target_priority();
            (if slot == DRIFT { hp.reverse() } else { hp })
                .then_with(|| tb.total_cmp(&ta))
                .then_with(|| sb.cmp(&sa))
        })?;
        let skill = &params.skills[slot];
        let clip = CLIPS[slot];
        battle.actor_mut(i).content_mut().get_mut::<Sand>()?.left[slot] =
            (num(skill, "cooldown", 0.) + clip).max(CLIP_FRAME);
        let bb = &skill["bb"];
        if slot == DRIFT {
            let center = battle.actors()[target].tile();
            let area: Vec<_> = area_allies_in_cross(battle, i, center).collect();
            for ally in area {
                hurt(
                    battle,
                    Some(i),
                    ally,
                    num(bb, "damage", 0.),
                    DamageType::Phys,
                );
            }
        } else {
            let (x, y) = battle.actors()[target].position();
            // The shot hits everything in a 3x3 box, whatever the target's size.
            let area: Vec<_> = (0..battle.actors().len())
                .filter(|&j| {
                    battle.actors()[j].overlaps_box(x, y, 1.5, 1.5)
                        && battle.enemy_area_selectable(i, j)
                })
                .collect();
            for ally in area {
                let mut buff = Buff::new("ab:sandStorm", json!({"atkPct": num(bb, "atk", 0.)}));
                buff.left = num(bb, "duration", 0.);
                buff.ticker = Some(BuffTicker {
                    interval: 1.,
                    acc: 0.,
                    data: i as f64,
                    tick: storm_tick,
                });
                battle.actor_mut(ally).put(buff);
            }
        }
        Some(clip)
    }),
    ..Hooks::EMPTY
};
