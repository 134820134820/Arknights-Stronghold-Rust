use super::*;

#[derive(Clone, Copy, Debug)]
pub(super) struct Params {
    scale: f64,
    radius: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        scale: input.talent_or("FirstAttack.attack@first_atk_scale", 1.5),
        radius: num(input.record, "radius", 0.),
    }
}

#[derive(Debug, Default)]
struct Snowball {
    thrown: bool,
    pending_hit: bool,
}

pub(super) const HOOKS: Hooks = Hooks {
    attack_profile: Some(|actor, ability| {
        let thrown = actor.content().get::<Snowball>().is_some_and(|s| s.thrown);
        let reach = ability.config::<Params>().unwrap().radius;
        EnemyAttackProfile {
            melee: thrown,
            radius: (!thrown && reach > 0.).then_some(reach),
            ..Default::default()
        }
    }),
    before_attack: Some(|battle, i, _| {
        let s = battle
            .actor_mut(i)
            .content_mut()
            .get_or_default::<Snowball>();
        s.pending_hit = !s.thrown;
    }),
    after_attack: Some(|battle, i, _, target| {
        if !target.is_empty() {
            battle
                .actor_mut(i)
                .content_mut()
                .get_or_default::<Snowball>()
                .thrown = true;
        }
    }),
    hit_out: Some(hit),
    ..Hooks::EMPTY
};

fn hit(
    battle: &mut Battle,
    source: usize,
    target: usize,
    ability: &EnemyAbility,
    event: &mut DamageEvent,
) {
    if !event.is_attack {
        return;
    }
    let Some(params) = ability.config::<Params>() else {
        return;
    };
    let state = battle
        .actor_mut(source)
        .content_mut()
        .get_or_default::<Snowball>();
    if !std::mem::take(&mut state.pending_hit) {
        return;
    }
    let scale = params.scale;
    // Prefab enemy_1388_wingnt Attack: RangedAttack _damageType 2 (MAGICAL), _atkScaleKey first_atk_scale, so the
    // 1.5 is the attack scale (before RES), not a multiplier after it.
    event.kind = DamageType::Arts;
    event.amount *= scale;
    let area: Vec<_> =
        helpers::area_allies_in_cross(battle, source, battle.actors()[target].tile())
            .filter(|&j| j != target)
            .collect();
    for j in area {
        let amount = battle.actors()[source].attack() * scale;
        helpers::enemy_hit(
            battle,
            Some(source),
            j,
            amount,
            DamageType::Arts,
            &["splash"],
        );
    }
}
