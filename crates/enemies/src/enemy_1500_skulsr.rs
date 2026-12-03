use super::*;
use simcore_engine::engine::StatusEvent;

const GRENADE_SCALE: f64 = 0.26;

#[derive(Debug)]
pub(super) struct Params {
    ratio: f64,
    attack: f64,
    defense_down: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        ratio: input.talent_or("atkup.hp_ratio", 0.5),
        attack: input.talent_or("atkup.atk", 0.),
        defense_down: -input.talent_or("defdown.def", 0.),
    }
}

#[derive(Debug)]
struct Enraged;

fn reduce_defense(battle: &mut Battle, i: usize, j: usize, amount: f64) {
    if amount != 0. && battle.actors()[j].is_alive() {
        let mut event = StatusEvent::new(Status::DefDown, 5.);
        event.value = Some(amount);
        battle.apply_status(Some(i), j, event);
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    attack_profile: Some(|_, _| EnemyAttackProfile {
        no_air_targets: true,
        ..Default::default()
    }),
    prepare_strike: Some(|battle, i, _, _, profile| {
        let actor = battle.actor_mut(i);
        let grenade = actor.blocker().is_none();
        actor.content_mut().insert(flking::Splash(grenade));
        profile.attack_scale = if grenade { GRENADE_SCALE } else { 1. };
    }),
    hit_out: Some(|battle, i, target, ability, hit| {
        let actor = &battle.actors()[i];
        if !hit.is_attack || !actor.content().get::<flking::Splash>().is_some_and(|s| s.0) {
            return;
        }
        let (r, c) = battle.actors()[target].tile();
        let down = ability.config::<Params>().unwrap().defense_down;
        let nearby: Vec<_> = (0..battle.actors().len())
            .filter(|&j| {
                let (y, x) = battle.actors()[j].tile();
                j != target
                    && (y - r).abs().max((x - c).abs()) <= 1
                    && battle.enemy_area_selectable(i, j)
            })
            .collect();
        for j in nearby {
            // splashAttack re-reads ATK after any retaliation on the preceding target.
            let damage = battle.actors()[i].attack() * GRENADE_SCALE;
            let mut event = DamageEvent::new(Some(i), hit.kind, damage);
            event.can_dodge = false;
            event.is_skill = true;
            event.tags = vec!["enemyAbility", "splash"];
            battle.deal_damage(j, event);
            reduce_defense(battle, i, j, down);
        }
    }),
    dealt: Some(|battle, i, j, ability, _, _| {
        if battle.actors()[i]
            .content()
            .get::<flking::Splash>()
            .is_some_and(|s| s.0)
        {
            reduce_defense(
                battle,
                i,
                j,
                ability.config::<Params>().unwrap().defense_down,
            );
        }
    }),
    taken: Some(|battle, i, ability, _, _| {
        let p = ability.config::<Params>().unwrap();
        let actor = battle.actor_mut(i);
        if actor.content().get::<Enraged>().is_none() && actor.effective_hp_ratio() < p.ratio {
            actor.content_mut().insert(Enraged);
            let mut buff = Buff::new("ab:lowhp", json!({"atkPct": p.attack}));
            buff.persist = true;
            actor.put(buff);
        }
    }),
    ..Hooks::EMPTY
};
