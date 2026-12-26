use super::helpers::{elem_ignoring_select, taunt};
use super::*;
use simcore_engine::engine::BuffTicker;
use simcore_model::math::hypot;

const PARASITE: &str = "ab:parasite";
const ATTACHED: &str = "ab:parasiteAttached";
const INTERVAL: f64 = 0.2; // seconds between attachment checks
const SPREAD: f64 = 1000.; // element injury spread to each neighbour

#[derive(Clone, Copy, Debug)]
pub(super) struct Params {
    attack: f64,
    received: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        attack: input.talent_or("1.atk_scale", 0.),
        received: input.talent_or("1.ep_damage_scale", 1.),
    }
}

#[derive(Debug, Default)]
struct Parasite {
    host: Option<usize>,
    elapsed: f64,
}

#[derive(Clone, Copy, Debug)]
struct Infection {
    source: usize,
    params: Params,
}

#[derive(Debug)]
struct ParasiteHooks;

fn infection(actor: &Actor) -> Option<Infection> {
    actor
        .buffs()
        .iter()
        .any(|buff| buff.key == PARASITE)
        .then(|| actor.content().get::<Infection>().copied())
        .flatten()
}

// The attached parasite periodically damages its host.
fn pulse(battle: &mut Battle, target: usize, _: &Buff) {
    let Some(mark) = infection(&battle.actors()[target]) else {
        return;
    };
    let actor = &battle.actors()[mark.source];
    if actor.is_alive() {
        let mut hit = DamageEvent::new(
            Some(mark.source),
            DamageType::Arts,
            actor.attack() * mark.params.attack,
        );
        hit.can_dodge = false;
        hit.ignore_select = true;
        hit.tags = vec!["enemyAbility", "parasite"];
        battle.deal_damage(target, hit);
    }
}

// When an element bursts on the host, it spreads to the allies on the four adjacent tiles.
fn spread(battle: &mut Battle, target: usize, element: &str) {
    let Some(mark) = infection(&battle.actors()[target]) else {
        return;
    };
    let Some(element) = ["burn", "erosion", "neural", "apoptosis", "necrosis"]
        .into_iter()
        .find(|&name| name == element)
    else {
        return;
    };
    let (r, c) = battle.actors()[target].tile();
    let neighbours: Vec<_> = battle
        .actors()
        .iter()
        .enumerate()
        .filter_map(|(i, a)| {
            let (y, x) = a.tile();
            (i != target
                && a.is_alive()
                && a.is_default_ally()
                && !a.is_hidden()
                && (y - r).abs() + (x - c).abs() <= 1)
                .then_some(i)
        })
        .collect();
    for i in neighbours {
        elem_ignoring_select(battle, mark.source, i, SPREAD, element);
    }
}

// Installed once per battle; the hooks look up the host's current parasite buff.
fn install(battle: &mut Battle) {
    if battle.content().get::<ParasiteHooks>().is_some() {
        return;
    }
    battle.content_mut().insert(ParasiteHooks);
    battle
        .hooks_mut()
        .on_element_hit
        .on(20, false, |battle, target, damage| {
            if let Some(mark) = infection(&battle.actors()[target])
                && mark.params.received > 0.
            {
                damage.multiplier *= mark.params.received;
            }
        });
    battle
        .hooks_mut()
        .on_element_burst
        .on(50, false, |battle, _, _, target, element| {
            spread(battle, target, element);
        });
}

fn detach(battle: &mut Battle, source: usize) {
    let actor = battle.actor_mut(source);
    if let Some(host) = actor.content_mut().get_or_default::<Parasite>().host.take() {
        actor.remove(ATTACHED);
        battle.actor_mut(host).remove(PARASITE);
    }
}

// The parasite moves to its blocker's centre and stays attached until the block ends.
fn attach(battle: &mut Battle, source: usize, target: usize, params: Params) {
    install(battle);
    let (r, c) = battle.actors()[target].tile();
    let center = (c as f64, r as f64);
    let actor = battle.actor_mut(source);
    let (x, y) = actor.position();
    actor.step_toward(center, hypot(center.0 - x, center.1 - y));
    actor.clear_route();
    actor.content_mut().get_or_default::<Parasite>().host = Some(target);
    let mut bound = Buff::new(ATTACHED, Value::Null);
    bound.flags = json!({"noMove": true, "selfBound": true});
    actor.put(bound);
    let host = battle.actor_mut(target);
    host.content_mut().insert(Infection { source, params });
    let mut buff = Buff::new(PARASITE, Value::Null);
    buff.ticker = Some(BuffTicker {
        interval: 1., // seconds between hits on the host
        acc: 0.,
        data: 0.,
        tick: pulse,
    });
    host.put(buff);
}

pub(super) const HOOKS: Hooks = Hooks {
    // The parasite is a low-priority target and releases its host when it dies.
    spawn: Some(|battle, source, _| {
        taunt(battle.actor_mut(source), -1.);
        battle
            .hooks_mut()
            .on_death_context
            .on_owned(source, 50, false, |battle, unit, _, _, _| {
                if battle.hook_owner() == Some(unit) {
                    detach(battle, unit);
                }
            });
    }),
    tick_hidden: true,
    // It checks for a living blocker every 0.2 s.
    tick: Some(|battle, source, ability| {
        let dt = battle.dt();
        let Some(&params) = ability.config::<Params>() else {
            return;
        };
        let actor = battle.actor_mut(source);
        let state = actor.content_mut().get_or_default::<Parasite>();
        state.elapsed += dt;
        if state.elapsed < INTERVAL - 1e-9 {
            return;
        }
        state.elapsed -= INTERVAL;
        let previous = state.host;
        let blocker = (!actor.is_born()).then(|| actor.blocker()).flatten();
        let host = blocker.filter(|&i| battle.actors()[i].is_alive());
        if host != previous {
            detach(battle, source);
            if let Some(host) = host {
                attach(battle, source, host, params);
            }
        }
    }),
    ..Hooks::EMPTY
};
