use super::*;
use simcore_engine::engine::{Battle, DamageEvent, hooks::Subscription};
use simcore_model::combat::DamageType;
use std::{collections::BTreeMap, rc::Rc};

/// One copy of the item (own or lent). The cap and the step come from its blackboard.
#[derive(Debug)]
struct Supplement {
    carrier: usize,
    tag: Rc<str>,
    add: f64,
    cap: f64,
}

/// Each copy keeps its own counter on the carrier.
/// Keep the count across disposal and re-lending of the same copy.
#[derive(Debug, Default)]
struct CarrierCount(BTreeMap<(usize, Rc<str>), f64>);

pub(super) fn apply(carrier: usize, tag: &str, _: &str, p: &Value, effects: &mut PlayerEffects) {
    if add_copy(carrier, tag, p, effects).is_some() {
        effects.add_seat_hook(DamageRegistration(carrier, DamageProc::Supplement));
    }
}

fn add_copy(carrier: usize, tag: &str, p: &Value, effects: &mut PlayerEffects) -> Option<usize> {
    let add = n(&p["temp_stack_count_add"]).floor();
    let cap = n(&p["temp_stack_count_max"]).floor();
    if !(add > 0. && cap > 0.) {
        return None;
    }
    let index = effects.seat_hooks::<Supplement>().len();
    effects.add_seat_hook(Supplement {
        carrier,
        tag: tag.into(),
        add,
        cap,
    });
    Some(index)
}

pub(super) fn lend(b: &mut Battle, carrier: usize, tag: &str, p: &Value) -> Option<Subscription> {
    let (effects, local) = b.owner_effects_mut(carrier)?;
    add_copy(local, tag, p, effects)?;
    ensure_listener(b);
    None
}

/// Each copy counts its carrier's outgoing hits before the target resolves dodge, block or shields, so a hit
/// that a shield absorbs in full counts too.
#[derive(Debug, Default)]
struct Listening;

pub(super) fn ensure_listener(b: &mut Battle) {
    if b.content().get::<Listening>().is_some() {
        return;
    }
    b.content_mut().insert(Listening);
    b.hooks_mut().on_damage_output.from_actor(|b, i| b.owner_effects(i).is_some_and(|(effects, local)| {
            effects.seat_hooks::<Supplement>().iter().any(|item| item.carrier == local)
        }), 0, false, output);
}

fn output(b: &mut Battle, _target: usize, hit: &mut DamageEvent, _amount: &mut f64) {
    let Some(carrier) = hit.source else { return };
    // Elemental buildup and direct HP loss do not count.
    if hit.kind == DamageType::Element || hit.tags.contains(&"hpLoss") {
        return;
    }
    let mut from = 0;
    loop {
        let Some((effects, local)) = b.owner_effects(carrier) else {
            return;
        };
        let Some(items) = effects.seat_state.get::<Vec<Supplement>>() else {
            return;
        };
        let Some(k) = (from..items.len()).find(|&k| items[k].carrier == local) else {
            return;
        };
        damaged(b, carrier, k);
        from = k + 1;
    }
}

/// Temporary layers granted by a lent copy last beyond the loan.
pub(super) fn dispose(carrier: usize, tag: &str, effects: &mut PlayerEffects) {
    let Some(items) = effects.seat_state.get_mut::<Vec<Supplement>>() else {
        return;
    };
    if let Some(index) = items
        .iter()
        .position(|item| item.carrier == carrier && item.tag.as_ref() == tag)
    {
        items.remove(index);
    }
}

/// Each outgoing damage event grants temp_stack_count_add
/// temporary layers to every bond of the carrier,
/// up to temp_stack_count_max in total from this effect.
/// Killing blows, hits later absorbed by shields
/// and damage triggered by other items all count.
/// Once the cap is reached, further hits grant nothing.
fn damaged(b: &mut Battle, source: usize, index: usize) {
    let seat = b.field_slot(source);
    let Some((effects, local)) = b.owner_effects_mut(source) else {
        return;
    };
    let Some((tag, add, cap)) = effects
        .seat_state
        .get::<Vec<Supplement>>()
        .and_then(|items| items.get(index))
        .map(|item| (Rc::clone(&item.tag), item.add, item.cap))
    else {
        return;
    };
    let count = effects
        .seat_state
        .get_or_default::<CarrierCount>()
        .0
        .entry((local, tag))
        .or_default();
    let next = (*count + add).min(cap);
    if next <= *count {
        return;
    }
    let delta = next - *count;
    *count = next;
    let bonds = b.actors()[source].bonds.clone();
    for bond in &bonds {
        b.gain_temp_layers_at(seat, bond, delta, Some(source));
    }
}
