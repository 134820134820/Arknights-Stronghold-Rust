use super::*;
use simcore_engine::engine::DamageEvent;

#[derive(Debug)]
pub(super) struct Pollution {
    damage: f64,
    sp_multiplier: f64,
}

#[derive(Default, Debug)]
struct Aura {
    elapsed: f64,
    active: bool,
    pulse: bool,
}

#[derive(Debug)]
struct LastPulse(f64);

pub(super) fn read(input: AbilityInput<'_>) -> Pollution {
    Pollution {
        damage: input.talent_or("OrigAura.damage", 0.),
        sp_multiplier: (1. + input.talent_or("OrigAura.sp_recover_ratio", 0.)).max(0.),
    }
}

fn activate(battle: &mut Battle, enemy: usize) -> bool {
    let infected = battle.terrain_at_actor(enemy) == Some("infection");
    let state = battle
        .actor_mut(enemy)
        .content_mut()
        .get_or_default::<Aura>();
    state.active |= infected;
    state.active
}

fn tick(battle: &mut Battle, enemy: usize, ability: &EnemyAbility) {
    let state = battle
        .actor_mut(enemy)
        .content_mut()
        .get_or_default::<Aura>();
    state.elapsed += DT;
    if state.elapsed < 0.25 - 1e-9 {
        return;
    }
    state.elapsed -= 0.25;
    if battle.actors()[enemy].is_born() || !activate(battle, enemy) {
        return;
    }
    let state = battle
        .actor_mut(enemy)
        .content_mut()
        .get_or_default::<Aura>();
    state.pulse = !state.pulse;
    let pulse = !state.pulse;
    let now = battle.time();
    let (x, y) = battle.actors()[enemy].position();
    let p = ability.config::<Pollution>().unwrap();
    for j in pollution::targets(battle, x, y, 1.2) {
        let a = battle.actor_mut(j);
        let mut buff = Buff::new("ab:originium", json!({"spRecoveryMul":p.sp_multiplier}));
        buff.left = 0.25 + 0.1;
        a.put(buff);
        if pulse
            && p.damage > 0.
            && a.content()
                .get::<LastPulse>()
                .is_none_or(|t| now - t.0 >= 0.5 - 1e-6)
        {
            a.content_mut().insert(LastPulse(now));
            let mut hit = DamageEvent::periodic(p.damage, Some(enemy));
            hit.tags = vec!["dot", "pollution"];
            battle.deal_damage(j, hit);
        }
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    hit_out: Some(|battle, enemy, _, _, event| {
        if event.is_attack && activate(battle, enemy) {
            event.kind = DamageType::Arts;
        }
    }),
    tick: Some(tick),
    tick_hidden: true,
    ..Hooks::EMPTY
};
