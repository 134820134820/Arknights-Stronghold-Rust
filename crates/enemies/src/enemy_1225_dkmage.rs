use super::helpers::{area_allies, elem, hurt};
use super::*;
use simcore_model::math::hypot;

const REBIRTH_OFFSET: f64 = 0.1;

#[derive(Clone, Debug)]
pub(super) struct Params {
    ratio: f64,
    jumps: usize,
    scale: f64,
    delay: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        ratio: input.talent_or("epdamage.attack@ep_damage_ratio", 0.),
        jumps: (input.talent_or("epdamage.attack@max_target", 4.) - 1.)
            .ceil()
            .clamp(0., 8.) as usize, // at most eight bounces
        scale: input.talent_or("epdamage.attack@chain.atk_scale", 0.85),
        delay: input.talent_or("deathrattle.delay", 1.),
    }
}

// The bounce radius is fixed: neither range scaling nor the skill data changes it.
const BOUNCE_RADIUS: f64 = 1.7;
fn nearest_ally(
    battle: &Battle,
    source: usize,
    from: usize,
    seen: &[usize],
) -> Option<usize> {
    let (x, y) = battle.actors()[from].position();
    let mut best = None;
    let mut distance = f64::INFINITY;
    for target in area_allies(battle, source, x, y, BOUNCE_RADIUS).filter(|i| !seen.contains(i)) {
        let (tx, ty) = battle.actors()[target].position();
        let candidate = hypot(tx - x, ty - y);
        if candidate < distance - 1e-9 {
            best = Some(target);
            distance = candidate;
        }
    }
    best
}

pub(super) const HOOKS: Hooks = Hooks {
    requires_child: true,
    // The attack deals element injury to its target, then bounces; damage and injury both fall off per bounce.
    dealt: Some(|battle, source, target, ability, _, _| {
        let Some(p) = ability.config::<Params>() else {
            return;
        };
        elem(
            battle,
            source,
            target,
            battle.actors()[source].attack() * p.ratio,
            "apoptosis",
        );
        let mut seen = vec![target];
        let mut previous = target;
        let mut scale = p.scale;
        for _ in 0..p.jumps {
            let Some(next) = nearest_ally(battle, source, previous, &seen) else {
                break;
            };
            seen.push(next);
            let amount = battle.actors()[source].attack() * scale;
            hurt(battle, Some(source), next, amount, DamageType::Arts);
            let element = battle.actors()[source].attack() * p.ratio * scale;
            elem(battle, source, next, element, "apoptosis");
            previous = next;
            scale *= p.scale;
        }
    }),
    // After a delay, a defeated mage is replaced on the tile where it fell.
    death: Some(|battle, source, ability, _| {
        if let Some(p) = ability.config::<Params>() {
            battle.replace_on_tile(source, p.delay, 1, REBIRTH_OFFSET);
        }
    }),
    ..Hooks::EMPTY
};
