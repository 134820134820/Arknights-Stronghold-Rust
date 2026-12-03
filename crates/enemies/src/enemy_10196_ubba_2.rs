use super::*;

const INTERVAL: f64 = 0.25;
const RADIUS: f64 = 1.7;

#[derive(Debug, Default)]
struct Elapsed(f64);

pub(super) fn read(input: AbilityInput<'_>) -> f64 {
    (1. - input.talent_or("Talent1.damage_resistance", 0.25)).max(0.)
}

fn aura_key(source: usize) -> String {
    format!("reg:ubba:{}", source + 1)
}

pub(super) const HOOKS: Hooks = Hooks {
    // enemy_ubba_damage_resistance (disableOverride 1, one per source) ends with its source.
    spawn: Some(|battle, i, _| super::helpers::drop_aura_on_departure(battle, i, aura_key)),
    tick: Some(tick),
    tick_hidden: true,
    ..Hooks::EMPTY
};

fn tick(battle: &mut Battle, source: usize, ability: &EnemyAbility) {
    let Some(&scale) = ability.config::<f64>() else {
        return;
    };
    let actor = battle.actor_mut(source);
    let elapsed = &mut actor.content_mut().get_or_default::<Elapsed>().0;
    *elapsed += DT;
    if *elapsed < INTERVAL - 1e-9 {
        return;
    }
    *elapsed -= INTERVAL;
    let (x, y) = actor.position();
    let mut aura = Buff::new(
        &aura_key(source),
        json!({"physTakenMul": scale, "artsTakenMul": scale}),
    );
    aura.left = INTERVAL + 0.1;
    for actor in battle.actors_mut() {
        if actor.is_enemy()
            && actor.is_alive()
            && !actor.is_hidden()
            && actor.body_near(x, y, RADIUS)
        {
            actor.put(aura.clone());
        }
    }
}
