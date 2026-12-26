use super::helpers::{bound_leader, by_defense, elem, hurt};
use super::*;
use simcore_engine::engine::{AttackPath, DamageEvent, StatusEvent};
use simcore_model::math::hypot;

type Tile = (i32, i32);

// Skill timings, target counts and radii.
const ROCKFALL_DELAY: f64 = 1.;
/// The damage comes once, this long after the attack put it on its target.
const ATTACK_DELAY: f64 = 0.4;
const ROCKFALL_TARGETS: [usize; 3] = [2, 4, 8];
const TENTACLE_RADIUS: f64 = 1.;
/// From the tentacle's coming to its first strike.
const TENTACLE_GROW: f64 = 14.;
const TENTACLE_ATTACK: f64 = 150.;
const TENTACLE_STRIKES: usize = 5;
/// Counted from the cast's start, whatever becomes of the cast.
const DOOM_DELAY: f64 = 4.;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Tide,
    Rockfall,
    Tentacle,
    Doom,
}

/// Every skill by its key, with the stage it belongs to.
const SKILLS: [(&str, usize, Kind); 10] = [
    ("Tidewater", 0, Kind::Tide),
    ("Rockfall", 0, Kind::Rockfall),
    ("SummonTentac", 0, Kind::Tentacle),
    ("TidewaterG1", 1, Kind::Tide),
    ("RockfallG1", 1, Kind::Rockfall),
    ("SummonTentacG1", 1, Kind::Tentacle),
    ("TidewaterG2", 2, Kind::Tide),
    ("RockfallG2", 2, Kind::Rockfall),
    ("SummonTentacG2", 2, Kind::Tentacle),
    ("Doom", 2, Kind::Doom),
];

impl Kind {
    /// It needs no target, and no stun ends its cast.
    fn own(self) -> bool {
        matches!(self, Self::Tentacle | Self::Doom)
    }

    /// The cast and its clip's event.
    fn cast(self) -> (Cast, f64) {
        let swing = |clip| Cast::AttackSpeed { clip, max_scale: Some(1.) };
        match self {
            Self::Tide => (swing(50. / 30.), 10. / 30.),
            Self::Rockfall => (swing(3.), 28. / 30.),
            Self::Tentacle => (swing(2.), 20. / 30.),
            Self::Doom => (Cast::Clip(134. / 30.), 49. / 30.),
        }
    }
}

#[derive(Clone, Debug)]
struct Skill {
    stage: usize,
    kind: Kind,
    initial: f64,
    cooldown: f64,
    priority: f64,
    scale: f64,
    element: f64,
    branch: String,
    /// The season prefabKey.
    name: &'static str,
}

#[derive(Clone, Debug)]
pub(super) struct Params {
    skills: Vec<Skill>,
    thresholds: [f64; 2],
    intervals: [f64; 2],
    attack_bonus: [f64; 2],
    neural: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    let mut skills = Vec::new();
    for (name, stage, kind) in SKILLS {
        let skill = input.skill(name);
        if skill.is_null() {
            continue;
        }
        let bb = &skill["bb"];
        skills.push(Skill {
            stage,
            kind,
            initial: num(skill, "initCooldown", 0.),
            cooldown: num(skill, "cooldown", 0.),
            priority: num(skill, "priority", 0.),
            scale: if kind == Kind::Doom {
                num(bb, "value", 0.).abs()
            } else {
                num(bb, "atk_scale", 0.)
            },
            element: num(bb, "ep_damage_ratio", 0.),
            branch: skill["bbStr"]["branch_id"]
                .as_str()
                .unwrap_or("dslily_dstnta")
                .into(),
            name,
        });
    }
    Params {
        skills,
        thresholds: [
            input.talent_or("growup1.hp_ratio", 1.),
            2. * input.talent_or("growup2.hp_ratio", 1.),
        ],
        intervals: [
            input.talent_or("growup1.interval", f64::INFINITY),
            input.talent_or("growup2.interval", f64::INFINITY),
        ],
        attack_bonus: [
            input.talent_or("atkup1.atk", 0.),
            input.talent_or("atkup2.atk", 0.),
        ],
        neural: input.talent_or("epdamage.attack@ep_damage_ratio", 0.),
    }
}

#[derive(Debug)]
struct Quintus {
    stage: usize,
    stage_at: f64,
    /// Tentacle branches already called.
    tent: usize,
    devices: Vec<Vec<Vec<Tile>>>,
}

// Checks the current growth stage's HP threshold once per HP change.
fn check_growth(b: &mut Battle, i: usize, ability: &EnemyAbility) {
    let Some(p) = ability.config::<Params>() else {
        return;
    };
    let now = b.time();
    let a = b.actor_mut(i);
    let hp = a.effective_hp_ratio();
    if hp > 0.
        && let Some(q) = a.content().get::<Quintus>()
        && q.stage < 2
        && 1. - hp > p.thresholds[q.stage] + 1e-9
    {
        grow(a, p, now);
    }
}

fn grow(actor: &mut Actor, p: &Params, now: f64) {
    let Some(q) = actor.content_mut().get_mut::<Quintus>() else {
        return;
    };
    let bonus = p.attack_bonus[q.stage];
    q.stage += 1;
    q.stage_at = now;
    let stage = q.stage;
    let mut buff = Buff::new("boss:grow", json!({"atkPct":bonus}));
    buff.persist = true;
    actor.put(buff);
    switch_mode(actor, stage);
}

// Tidewater hits every ally on the map with arts damage and neural element.
fn tidewater(b: &mut Battle, i: usize, skill: &Skill) {
    let targets: Vec<_> = (0..b.actors().len())
        .filter(|&j| b.enemy_area_selectable(i, j))
        .collect();
    for j in targets {
        let atk = b.actors()[i].attack();
        hurt(b, Some(i), j, atk * skill.scale, DamageType::Arts);
        elem(b, i, j, b.actors()[i].attack() * skill.element, "neural");
    }
}

fn rockfall(b: &mut Battle, i: usize, skill: &Skill, event: f64) {
    let candidates = (0..b.actors().len())
        .filter(|&j| b.enemy_can_target(i, j, true))
        .collect();
    // Targets are locked as the cast begins. The one-second delay only starts at the
    // attack event, so an interruption after that point cannot cancel the rocks.
    let targets: Vec<_> = by_defense(b, i, candidates)
        .into_iter()
        .take(ROCKFALL_TARGETS[skill.stage])
        .map(|j| (j, b.actors()[j].deployment()))
        .collect();
    let scale = skill.scale;
    on_skill_event(b, i, skill.name, event, move |b| {
        for (target, deployment) in targets {
            let a = &b.actors()[target];
            if !a.is_alive() || a.deployment() != deployment {
                continue;
            }
            b.after_effect(ROCKFALL_DELAY, false, move |b| {
                let a = &b.actors()[target];
                if b.actors()[i].is_alive() && a.is_alive() && a.deployment() == deployment {
                    hurt(
                        b,
                        Some(i),
                        target,
                        b.actors()[i].attack() * scale,
                        DamageType::Phys,
                    );
                }
            });
        }
    });
}

// Without preset spots, a tentacle rises on the tile of a random targetable ally.
fn summon_tentacle(b: &mut Battle, i: usize, mut spots: Vec<Tile>) {
    if spots.is_empty() {
        let options: Vec<_> = (0..b.actors().len())
            .filter(|&j| b.enemy_can_target(i, j, true))
            .collect();
        if !options.is_empty() {
            let j = options[(b.rng_draw() * options.len() as f64) as usize];
            spots.push(b.actors()[j].tile());
        }
    }
    for (r, c) in spots {
        let (x, y) = (f64::from(c), f64::from(r));
        let distance = move |a: &Actor| hypot(a.x - x, a.y - y);
        // Each strike on this tile shares the lock from the previous strike.
        let selected = std::rc::Rc::new(std::cell::Cell::new(None::<usize>));
        for k in 0..TENTACLE_STRIKES {
            let selected = selected.clone();
            b.after_effect(TENTACLE_GROW + k as f64, false, move |b| {
                if !b.actors()[i].is_alive() {
                    return;
                }
                let target = selected
                    .get()
                    .filter(|&j: &usize| {
                        let a = &b.actors()[j];
                        a.is_alive() && !a.is_hidden() && distance(a) <= TENTACLE_RADIUS + 1e-9
                    })
                    .or_else(|| {
                        (0..b.actors().len())
                            .filter(|&j| {
                                b.enemy_can_target(i, j, true)
                                    && b.actors()[j].body_near(x, y, TENTACLE_RADIUS)
                            })
                            .min_by(|&a, &b_idx| {
                                let actors = b.actors();
                                distance(&actors[a])
                                    .total_cmp(&distance(&actors[b_idx]))
                                    .then(actors[a].deployment().cmp(&actors[b_idx].deployment()))
                            })
                    });
                selected.set(target);
                if let Some(target) = target {
                    hurt(b, Some(i), target, TENTACLE_ATTACK, DamageType::Phys);
                    elem(b, i, target, TENTACLE_ATTACK, "neural");
                    let mut status = StatusEvent::new(Status::Stun, 1.);
                    status.resist_applied = true;
                    b.apply_status(Some(i), target, status);
                }
            });
        }
    }
}

fn doom(b: &mut Battle, i: usize, amount: f64) {
    b.after_effect(DOOM_DELAY, false, move |b| {
        if b.actors()[i].is_alive() {
            b.lose_boss_life(amount);
        }
    });
}

// Casts the ready skill of highest priority; a random draw is consumed only to break a tie.
fn attack_turn(b: &mut Battle, i: usize, p: &Params, own_only: bool) -> Option<f64> {
    let actor = &b.actors()[i];
    if !actor.can_cast_enemy_skill(b.time(), false) {
        return None;
    }
    let state = actor.content().get::<Quintus>()?;
    let mut ready = Vec::new();
    let mut priority = f64::NEG_INFINITY;
    for (slot, skill) in p.skills.iter().enumerate() {
        let phases = &state.devices[slot];
        if skill.stage != state.stage
            || !skill_timer_out(actor, skill.name, skill.initial)
            || (own_only && !skill.kind.own())
            || (!phases.is_empty() && state.tent >= phases.len())
            || !can_cast_skill(actor, b.time(), skill.name)
        {
            continue;
        }
        if skill.priority > priority {
            ready.clear();
            priority = skill.priority;
        }
        if skill.priority == priority {
            ready.push(slot);
        }
    }
    let &slot = if ready.len() > 1 {
        ready.get((b.rng_draw() * ready.len() as f64) as usize)?
    } else {
        ready.first()?
    };
    let skill = p.skills[slot].clone();
    let (cast, event) = skill.kind.cast();
    let (seconds, event) = (cast.seconds(&b.actors()[i]), cast.at(&b.actors()[i], event));
    begin_skill_cast(b.actor_mut(i), skill.name, skill.cooldown, seconds, skill.kind.own());
    match skill.kind {
        Kind::Tide => on_skill_event(b, i, skill.name, event, move |b| tidewater(b, i, &skill)),
        Kind::Rockfall => rockfall(b, i, &skill, event),
        Kind::Tentacle => on_skill_event(b, i, skill.name, event, move |b| {
            let Some(state) = b.actor_mut(i).content_mut().get_mut::<Quintus>() else {
                return;
            };
            let spots = state.devices[slot].get(state.tent).cloned().unwrap_or_default();
            state.tent += 1;
            summon_tentacle(b, i, spots);
        }),
        Kind::Doom => doom(b, i, skill.scale),
    }
    Some(seconds)
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|b, i, ability| {
        let Some(p) = ability.config::<Params>() else {
            return;
        };
        let now = b.time();
        let state = Quintus {
            stage: 0,
            stage_at: now,
            tent: 0,
            devices: p
                .skills
                .iter()
                .map(|s| {
                    if s.kind == Kind::Tentacle {
                        b.boss_device_branch(&s.branch)
                    } else {
                        Vec::new()
                    }
                })
                .collect(),
        };
        let a = b.actor_mut(i);
        bound_leader(a);
        a.content_mut().insert(state);
        install_modifier_check(b, i, ability, check_growth);
    }),
    attack_profile: Some(|_, _| EnemyAttackProfile {
        max_targets: Some(2),
        ..Default::default()
    }),
    // The attack takes its targets as it begins, highest defence first.
    lock_targets: Some(|b, i, _, targets| {
        let range = b.actors()[i]
            .enemy_definition()
            .map_or(0., |def| def.range_radius);
        let candidates = b.enemy_skill_targets(i, if range > 0. { range } else { 99. });
        if !candidates.is_empty() {
            *targets = by_defense(b, i, candidates).into_iter().take(2).collect();
        }
    }),
    prepare_strike: Some(|_, _, _, _, profile| profile.defer_hit = true),
    after_attack: Some(|b, i, _, targets| {
        let volley = b.actors()[i].attack_count();
        for &(target, deployment) in targets {
            b.after_effect(ATTACK_DELAY, false, move |b| {
                let a = &b.actors()[target];
                if b.actors()[i].is_alive() && a.is_alive() && a.deployment() == deployment {
                    let mut hit = DamageEvent::new(Some(i), DamageType::Phys, b.actors()[i].attack());
                    hit.is_attack = true;
                    hit.path = Some(AttackPath::Ranged);
                    hit.source_attack = Some(volley);
                    b.deal_damage(target, hit);
                }
            });
        }
    }),
    dealt: Some(|b, i, target, ability, _, _| {
        if let Some(p) = ability.config::<Params>() {
            elem(b, i, target, b.actors()[i].attack() * p.neural, "neural");
        }
    }),
    attack_turn: Some(|b, i, ability, own| attack_turn(b, i, ability.config::<Params>()?, own)),
    tick_hidden: true,
    tick: Some(|b, i, ability| {
        let Some(p) = ability.config::<Params>() else {
            return;
        };
        let now = b.time();
        let a = b.actor_mut(i);
        // The growth countdown is independent of damage.
        if let Some(q) = a.content().get::<Quintus>()
            && q.stage < 2
            && now - q.stage_at >= p.intervals[q.stage]
        {
            grow(a, p, now);
        }
        let stage = a.enemy_mode();
        for skill in &p.skills {
            // The skills of G1 and G2 run in their own stage alone.
            tick_mode_skill(a, skill.name, skill.initial, skill.stage == stage, skill.stage > 0);
        }
    }),
    ..Hooks::EMPTY
};
