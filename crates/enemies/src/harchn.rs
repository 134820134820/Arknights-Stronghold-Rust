use super::*;

#[derive(Clone, Copy, Debug)]
enum SummonClock {
    Cooldown { initial: f64, repeat: f64 },
    Sp(f64),
    Disabled,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Params {
    clock: SummonClock,
    summon_count: usize,
    split: deathrattle_split::Split,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    let skill = match input.overrides["skills"].as_array() {
        Some(skills) => skills.iter().rfind(|s| s["prefabKey"] == "SummonToken"),
        None => Some(&input.record["skill"]),
    };
    let (clock, summon_count) = skill.map_or((SummonClock::Disabled, 0), |skill| {
        let repeat = num(skill, "cooldown", 0.0);
        let sp = num(skill, "spCost", 0.0);
        let clock = if repeat > 0.0 {
            SummonClock::Cooldown {
                initial: num(skill, "initCooldown", 0.0),
                repeat,
            }
        } else if sp > 0.0 {
            SummonClock::Sp(sp)
        } else {
            SummonClock::Disabled
        };
        (clock, count(finite_or(&skill["bb"]["cnt"], 1.0)))
    });
    Params {
        clock,
        summon_count,
        split: deathrattle_split::Split::from_input(&input),
    }
}

fn count(value: f64) -> usize {
    value.floor().clamp(0.0, 20.0) as usize
}

#[derive(Debug, Default)]
struct Clock(f64);

fn spawn(actor: &mut Actor, ability: &EnemyAbility) {
    if let Some(Params {
        clock: SummonClock::Cooldown { initial, .. },
        ..
    }) = ability.config::<Params>()
    {
        actor.content_mut().insert(Clock(*initial));
    }
}

fn before_tick(actor: &mut Actor, ability: &EnemyAbility) {
    // The JS cooldown still elapses while the spider cannot cast.
    if ability
        .config::<Params>()
        .is_some_and(|p| matches!(p.clock, SummonClock::Cooldown { .. }))
    {
        actor.content_mut().get_or_default::<Clock>().0 -= DT;
    }
}

fn tick(battle: &mut Battle, i: usize, ability: &EnemyAbility) {
    let Some(&params) = ability.config::<Params>() else {
        return;
    };
    let now = battle.time();
    let actor = battle.actor_mut(i);
    if actor.flag(Flag::Silence) || actor.flag(Flag::Stun) || now < actor.unbalance_until() - 1e-9 {
        return;
    }
    let time = &mut actor.content_mut().get_or_default::<Clock>().0;
    match params.clock {
        SummonClock::Cooldown { repeat, .. } if *time <= 1e-9 => *time = repeat.max(DT),
        SummonClock::Sp(cost) => {
            *time += DT;
            if *time + 1e-9 < cost {
                return;
            }
            *time = 0.0;
        }
        _ => return,
    }
    let (x, y) = battle.passable_center(i);
    for _ in 0..params.summon_count {
        battle.spawn_child_at(i, x, y, WaveChildSpawn::default());
    }
}

fn death(battle: &mut Battle, i: usize, ability: &EnemyAbility, _: Option<usize>) {
    let Some(&params) = ability.config::<Params>() else {
        return;
    };
    params.split.death(battle, i);
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, ability| spawn(battle.actor_mut(i), ability)),
    before_tick: Some(before_tick),
    tick: Some(tick),
    death: Some(death),
    requires_child: true,
    ..Hooks::EMPTY
};
