//! 子代 grows for 14 seconds, then feeds on its target once per second.
use super::helpers::{elem, hurt};
use super::*;
use simcore_engine::engine::StatusEvent;
use simcore_model::grid::Tile;

pub const KEY: &str = "trap_039_dstnta";
const RADIUS: f64 = 1.;
const GROW: f64 = 14.;
const INTERVAL: f64 = 1.;
const OPENING: f64 = 0.833333 + 0.1;
const RECHARGE: f64 = 1.;
const YOUNG: &str = "dstnta:young";

/// The one it feeds on, and its next strike.
#[derive(Debug)]
struct Feeding {
    grown: f64,
    next: f64,
    target: Option<(usize, u32)>,
}

pub(super) fn read(_: AbilityInput<'_>) {}

fn record() -> Value {
    json!({
        "key": KEY, "name": "子代", "maxHp": 3000., "atk": 150., "def": 0., "res": 0., "aspd": 100., "bat": 1.,
        "applyWay": "NONE", "dmgType": "none", "motion": "WALK", "massLevel": 0., "moveSpeed": 0., "lpr": 0.,
        "notCountInTotal": true, "hooks": ["dstnta"], "ability": {"key": "dstnta", "kind": "dstnta"},
    })
}

pub(super) fn place(b: &mut Battle, tile: Tile) {
    if !b.actors().iter().any(|a| a.is_alive() && a.key() == KEY && a.tile() == tile) {
        b.spawn_enemy_device(record(), tile);
    }
}

fn prey(b: &Battle, i: usize) -> Option<(usize, u32)> {
    let (x, y) = b.actors()[i].position();
    let distance = |j: usize| (((b.actors()[j].x - x).powi(2) + (b.actors()[j].y - y).powi(2)) * 10.).floor();
    (0..b.actors().len())
        .filter(|&j| b.enemy_can_target(i, j, true) && b.actors()[j].overlaps_circle(x, y, RADIUS))
        .min_by(|&p, &q| {
            let deployed = |j: usize| b.actors()[j].deployment();
            distance(p).total_cmp(&distance(q)).then(deployed(p).cmp(&deployed(q)))
        })
        .map(|j| (j, b.actors()[j].deployment()))
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|b, i, _| {
        let grown = b.time() + GROW;
        let actor = b.actor_mut(i);
        let mut fixed = Buff::new("dstnta:fixed", Value::Null);
        fixed.flags = json!({"noMove": true, "unblockable": true, "noDisplace": true});
        fixed.persist = true;
        actor.put(fixed);
        let mut young = Buff::new(YOUNG, Value::Null);
        young.flags = json!({"stealth": true});
        young.persist = true;
        actor.put(young);
        actor.content_mut().insert(Feeding { grown, next: grown, target: None });
        install_status_rejection(b, i, 100, |a, status| {
            matches!(status, Status::Stun | Status::Freeze | Status::Levitate)
                && a.buffs().iter().any(|v| v.key == YOUNG)
        });
    }),
    tick: Some(|b, i, _| {
        let now = b.time();
        let a = &b.actors()[i];
        let Some(&Feeding { grown, next, target }) = a.content().get::<Feeding>() else { return };
        if now < grown - 1e-9 {
            return;
        }
        let free = a.can_cast_enemy_skill(now, true);
        b.actor_mut(i).remove(YOUNG);
        let interrupted = target.is_some_and(|(j, deployment)| {
            let a = &b.actors()[j];
            !free || !a.is_alive() || a.deployment() != deployment
        });
        if !interrupted && (now < next - 1e-9 || !free) {
            return;
        }
        let selected = if interrupted { None } else { prey(b, i) };
        let state = b.actor_mut(i).content_mut().get_mut::<Feeding>().unwrap();
        state.target = selected;
        let Some((j, _)) = selected else {
            if target.is_some() {
                state.next = now + RECHARGE;
            }
            return;
        };
        if target.is_none() {
            state.next = now + OPENING;
            return;
        }
        state.next = now + INTERVAL;
        let atk = b.actors()[i].attack();
        hurt(b, Some(i), j, atk, DamageType::Phys, DamagePath::Melee, AttackType::Normal);
        elem(b, i, j, atk, "neural");
        // It holds the one it feeds on.
        let mut status = StatusEvent::new(Status::Stun, INTERVAL);
        status.resist_applied = true;
        b.apply_status(Some(i), j, status);
    }),
    ..Hooks::EMPTY
};
