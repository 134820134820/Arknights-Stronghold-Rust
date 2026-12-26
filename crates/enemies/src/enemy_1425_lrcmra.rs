use super::*;
use simcore_engine::engine::DamageEvent;

#[derive(Clone, Debug)]
pub(super) struct Pollution {
    damage: f64,
    sp_multiplier: f64,
}

#[derive(Default, Debug)]
struct Aura {
    elapsed: f64,
    active: bool,
    pulse: bool,
    /// Seconds since the ground was last looked at.
    looked: f64,
}

/// The cast that changes the chimera: it neither attacks nor moves throughout, and takes its other form as the cast
/// ends, finished or not.
const CHANGE: &str = "triggerAnim";
const CHANGE_CLIP: f64 = 56. / 30.;
/// It looks at the ground this often.
const LOOK: f64 = 0.5;

#[derive(Debug)]
struct LastPulse(f64);

pub(super) fn read(input: AbilityInput<'_>) -> Pollution {
    Pollution {
        damage: input.talent_or("OrigAura.damage", 0.),
        sp_multiplier: (1. + input.talent_or("OrigAura.sp_recover_ratio", 0.)).max(0.),
    }
}

fn active(actor: &Actor) -> bool {
    actor.content().get::<Aura>().is_some_and(|state| state.active)
}

/// Its first originium changes the chimera for good.
fn change(battle: &mut Battle, enemy: usize) {
    let (now, dt) = (battle.time(), battle.dt());
    let actor = battle.actor_mut(enemy);
    tick_skill(actor, CHANGE, 0.);
    if active(actor) || actor.is_born() {
        return;
    }
    if cast_serial(actor, CHANGE) > 0 {
        if !skill_casting(actor, CHANGE) {
            actor.content_mut().get_or_default::<Aura>().active = true;
            actor.switch_enemy_mode(1);
        }
        return;
    }
    let state = actor.content_mut().get_or_default::<Aura>();
    state.looked += dt;
    if state.looked < LOOK - 1e-9 {
        return;
    }
    state.looked -= LOOK;
    if battle.terrain_at_actor(enemy) != Some("infection") {
        return;
    }
    let actor = battle.actor_mut(enemy);
    if !actor.can_cast_enemy_skill(now, false) {
        return;
    }
    interrupt_casts(actor);
    let cast = Cast::Clip(CHANGE_CLIP).seconds(actor);
    begin_skill(actor, CHANGE, 0., cast);
    let mut hold = Buff::new("ab:chimeraChange", Value::Null);
    hold.flags = json!({"disarm": true, "noMove": true});
    hold_during_cast(actor, CHANGE, hold);
}

fn tick(battle: &mut Battle, enemy: usize, ability: &EnemyAbility) {
    change(battle, enemy);
    let dt = battle.dt();
    let state = battle
        .actor_mut(enemy)
        .content_mut()
        .get_or_default::<Aura>();
    state.elapsed += dt;
    if state.elapsed < 0.25 - 1e-9 {
        return;
    }
    state.elapsed -= 0.25;
    if battle.actors()[enemy].is_born() || !active(&battle.actors()[enemy]) {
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
        if event.is_attack && active(&battle.actors()[enemy]) {
            event.kind = DamageType::Arts;
        }
    }),
    spawn: Some(|battle, enemy, ability| {
        let speed = ability.config::<Pollution>().unwrap().sp_multiplier;
        battle.hold_aura_on(enemy, Watch::ANYONE | Watch::PLACES, move |b| {
            let e = &b.actors()[enemy];
            let on = e.is_alive() && !e.is_born() && active(e);
            let (x, y) = b.actors()[enemy].position();
            let targets = if on { pollution::targets(b, x, y, 1.2) } else { Vec::new() };
            b.lease_on(&targets, "ab:originium", enemy, speed - 1., || {
                json!({"spRecoveryMul": speed})
            });
        });
    }),
    tick: Some(tick),
    tick_hidden: true,
    ..Hooks::EMPTY
};
