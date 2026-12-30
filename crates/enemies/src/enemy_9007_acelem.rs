use super::helpers::elem_ignoring_select;
use super::*;
use simcore_model::math::hypot;

const PARASITE: &str = "ab:parasite";
const ATTACHED: &str = "ab:parasiteAttached";
const INTERVAL: f64 = 0.2;
const SETTLE: &str = "Parasitic";
const SETTLE_CLIP: f64 = 1.2;
const REBORN: &str = "Reborn";
const REBORN_CLIP: f64 = 1.;
const SPREAD: f64 = 1000.;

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
    elapsed: Beat,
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
        let mut hit = DamageEvent::classified(
            Some(mark.source),
            DamageType::Arts,
            actor.attack() * mark.params.attack,
            DamagePath::NotApplicable,
            AttackType::Buff,
        );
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
    let Some(element) = ["burn", "erosion", "neural", "apoptosis"]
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
    *actor.content_mut().get_or_default::<Parasite>() = Parasite { host: Some(target), elapsed: Beat::default() };
    let mut bound = Buff::new(ATTACHED, Value::Null);
    bound.flags = json!({"noMove": true, "selfBound": true});
    actor.put(bound);
    let host = battle.actor_mut(target);
    host.content_mut().insert(Infection { source, params });
    let mut buff = Buff::new(PARASITE, Value::Null);
    buff.ticker = Some(Cadence::delayed(1.).ticker(0., pulse));
    host.put(buff);
}

pub(super) const HOOKS: Hooks = Hooks {
    // The parasite is a low-priority target and releases its host when it dies.
    spawn: Some(|battle, source, _| {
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
    tick: Some(|battle, source, _| {
        let dt = battle.dt();
        let actor = battle.actor_mut(source);
        tick_skill(actor, SETTLE, 0.);
        tick_skill(actor, REBORN, 0.);
        let blocker = actor.blocker();
        let state = actor.content_mut().get_or_default::<Parasite>();
        let Some(host) = state.host else {
            return;
        };
        if !state.elapsed.advance(dt, Cadence::delayed(INTERVAL)) {
            return;
        }
        if blocker != Some(host) || !battle.actors()[host].is_alive() {
            detach(battle, source);
            let actor = battle.actor_mut(source);
            let seconds = Cast::Clip(REBORN_CLIP).seconds(actor);
            begin_skill(actor, REBORN, 0., seconds);
        }
    }),
    attack_turn: Some(|battle, source, ability, _| {
        let &params = ability.config::<Params>()?;
        let actor = &battle.actors()[source];
        let host = actor.blocker()?;
        if actor.content().get::<Parasite>().is_some_and(|p| p.host.is_some())
            || !skill_ready(actor, SETTLE)
            || skill_casting(actor, REBORN)
            || !actor.can_cast_enemy_skill(battle.time(), false)
        {
            return None;
        }
        let deployment = battle.actors()[host].deployment();
        let actor = battle.actor_mut(source);
        let seconds = Cast::Clip(SETTLE_CLIP).seconds(actor);
        begin_skill(actor, SETTLE, 0., seconds);
        on_skill_event(battle, source, SETTLE, seconds, move |battle| {
            let target = &battle.actors()[host];
            if target.is_alive() && target.deployment() == deployment {
                attach(battle, source, host, params);
            }
        });
        Some(seconds)
    }),
    ..Hooks::EMPTY
};
