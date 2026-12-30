use super::helpers::{bound_leader, by_defense, elem, hurt};
use super::*;

type Tile = (i32, i32);

// Skill timings, target counts and radii.
const ROCKFALL_DELAY: f64 = 1.;
/// The damage comes once, this long after the attack put it on its target.
const ATTACK_DELAY: f64 = 0.4;
const ROCKFALL_TARGETS: [usize; 3] = [2, 4, 8];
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
    /// The skill key in the season data.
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

fn tidewater(b: &mut Battle, i: usize, skill: &Skill, event: f64) {
    let targets: Vec<_> = (0..b.actors().len())
        .filter(|&j| b.enemy_area_selectable(i, j))
        .map(|j| (j, b.actors()[j].deployment()))
        .collect();
    let (scale, element) = (skill.scale, skill.element);
    on_skill_event(b, i, skill.name, event, move |b| {
        for (j, deployment) in targets {
            let a = &b.actors()[j];
            if !a.is_alive() || a.deployment() != deployment {
                continue;
            }
            let atk = b.actors()[i].attack();
            hurt(b, Some(i), j, atk * scale, DamageType::Arts, DamagePath::Melee, AttackType::Normal);
            elem(b, i, j, b.actors()[i].attack() * element, "neural");
        }
    });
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
                        DamagePath::Ranged,
                        AttackType::Normal,
                    );
                }
            });
        }
    });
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
            || (skill.kind == Kind::Tentacle && state.tent >= phases.len())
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
        Kind::Tide => tidewater(b, i, &skill, event),
        Kind::Rockfall => rockfall(b, i, &skill, event),
        Kind::Tentacle => on_skill_event(b, i, skill.name, event, move |b| {
            let Some(state) = b.actor_mut(i).content_mut().get_mut::<Quintus>() else {
                return;
            };
            let spots = state.devices[slot].get(state.tent).cloned().unwrap_or_default();
            state.tent += 1;
            for spot in spots {
                super::dstnta::place(b, spot);
            }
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
            let mut order = by_defense(b, i, candidates);
            let taunt = |j: usize| b.actors()[j].enemy_target_priority().0;
            order.sort_by(|&p, &q| taunt(q).total_cmp(&taunt(p)));
            order.truncate(2);
            *targets = order;
        }
    }),
    prepare_strike: Some(|_, _, _, _, profile| profile.defer_hit = true),
    after_attack: Some(|b, i, ability, targets, volley| {
        let neural = ability.config::<Params>().map_or(0., |p| p.neural);
        for &(target, deployment) in targets {
            b.after_effect(ATTACK_DELAY, false, move |b| {
                let a = &b.actors()[target];
                if b.actors()[i].is_alive() && a.is_alive() && a.deployment() == deployment {
                    let hit = volley.damage(
                        DamageType::Phys, b.actors()[i].attack(),
                        DamagePath::Ranged,
                        AttackType::Normal,
                    );
                    b.deal_damage(target, hit);
                    if neural > 0. && b.actors()[target].is_alive() {
                        elem(b, i, target, b.actors()[i].attack() * neural, "neural");
                    }
                }
            });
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
