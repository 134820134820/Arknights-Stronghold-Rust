use super::*;
use pollution::Zone;

#[derive(Clone, Copy, Debug)]
pub(super) struct Params {
    melee: f64,
    max: f64,
    init: f64,
    life: f64,
    low: f64,
    high: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    let skill = &input.record["skill"];
    let over = input.overrides["skills"].as_array().and_then(|v| {
        v.iter()
            .rev()
            .find(|v| v["prefabKey"] == "PollutedRangedAtk")
    });
    let param = |k: &str| {
        over.and_then(|s| s["bb"][k].as_f64())
            .or_else(|| skill["bb"][k].as_f64())
            .unwrap_or(0.)
    };
    let max = input.record["sp"]["maxSp"]
        .as_f64()
        .filter(|n| *n > 0.)
        .or_else(|| skill["spCost"].as_f64())
        .unwrap_or(input.talent_or("Empty.sp", 2.))
        .max(1.);
    Params {
        melee: input.talent_or("Empty.attack@chuang_atk_scale", 1.),
        max,
        init: input.record["sp"]["initSp"]
            .as_f64()
            .unwrap_or(0.)
            .clamp(0., max),
        life: param("projectile_life_time"),
        low: param("polluted_damage_low"),
        high: param("polluted_damage_high"),
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, ability| spawn(battle.actor_mut(i), ability)),
    attack_profile: Some(profile),
    hit_out: Some(hit_out),
    after_attack: Some(after_attack),
    ..Hooks::EMPTY
};

#[derive(Debug, Default)]
struct Charge(f64);

fn spawn(actor: &mut Actor, ability: &EnemyAbility) {
    if let Some(&Params { init, .. }) = ability.config::<Params>() {
        actor.content_mut().insert(Charge(init));
    }
}

fn profile(_: &Actor, _: &EnemyAbility) -> EnemyAttackProfile {
    EnemyAttackProfile {
        ground_targets: true,
        ..EnemyAttackProfile::default()
    }
}

fn hit_out(
    battle: &mut Battle,
    i: usize,
    target: usize,
    ability: &EnemyAbility,
    event: &mut DamageEvent,
) {
    let actor = &battle.actors()[i];
    if event.is_attack
        && event.path == Some(AttackPath::Melee)
        && let Some(&Params { melee, max, .. }) = ability.config::<Params>()
        && actor.content().get::<Charge>().map_or(0., |sp| sp.0) < max
        && actor.blocker() == Some(target)
    {
        event.amount *= melee;
    }
}

/// Losing the target refunds the charged shot.
fn after_attack(battle: &mut Battle, i: usize, ability: &EnemyAbility, target: &[(usize, u32)]) {
    let Some(&Params {
        max,
        life,
        low,
        high,
        ..
    }) = ability.config::<Params>()
    else {
        return;
    };
    let sp = &mut battle.actors_mut()[i]
        .content_mut()
        .get_or_default::<Charge>()
        .0;
    if *sp < max {
        *sp = (*sp + 1.).min(max);
        return;
    }
    let Some(&(j, _)) = target.first() else {
        return;
    };
    *sp = 0.;
    let (x, y) = battle.actors()[j].position();
    battle.schedule_wave(
        1.,
        Zone {
            source: i,
            x,
            y,
            radius: 1.7,
            left: life,
            low,
            high,
        },
        false,
    );
}
