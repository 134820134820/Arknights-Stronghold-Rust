use super::*;
use simcore_engine::engine::{Buff, DEATH_IN_RANGE};
use std::cell::Cell;

#[derive(Clone, Debug)]
struct Drum {
    unit: usize,
    tag: String,
    sp: f64,
}

pub(super) fn apply(unit: usize, tag: &str, _: &str, p: &Value, effects: &mut PlayerEffects) {
    let sp = n(&p["sp"]);
    if sp > 0.0 {
        effects.add_seat_hook(Drum { unit, tag: tag.into(), sp });
    }
}

pub(super) fn install(hooks: &mut Hooks) {
    hooks.on_effect_setup.on(0, true, |b| start(b, Landing::Opening));
}

pub(super) fn start(b: &mut Battle, landing: Landing) {
    for (unit, drum) in landing.items::<Drum>(b, |drum| drum.unit) {
        cover(b, unit, &drum.tag, drum.sp, &shadow::ItemScope::default());
    }
}

pub(super) fn lend(b: &mut Battle, unit: usize, tag: &str, p: &Value, scope: &shadow::ItemScope) {
    let sp = n(&p["sp"]);
    if sp > 0. {
        cover(b, unit, tag, sp, scope);
    }
}

fn cover(b: &mut Battle, unit: usize, tag: &str, sp: f64, scope: &shadow::ItemScope) {
    let key = format!("{tag}:drum@{unit}");
    let attached = Cell::new(b.actors()[unit].attack_mode());
    scope.hold_at_frame_end(b, unit, move |b, scope| {
        let covers = |b: &Battle, j: usize| {
            let target = &b.actors()[j];
            j != unit
                && b.actors()[unit].alive
                && target.alive
                && !target.is_trap_or_item()
                && b.in_garrison_range(unit, j, false)
        };
        let buff = || {
            let mut buff = Buff::new(&key, Value::Null).valued(sp).in_group(DEATH_IN_RANGE);
            buff.source = Some(unit);
            // The fall is answered after the fallen unit's other buffs are gone.
            buff.persist = true;
            buff
        };
        let all = 0..b.actors().len();
        let mode = b.actors()[unit].attack_mode();
        if attached.replace(mode) != mode {
            b.lease_aura(all.clone(), &key, None, Some(unit), |_, _| false, buff);
        }
        for j in all.clone().filter(|&j| covers(b, j)) {
            scope.track(j, &key);
        }
        b.lease_aura(all, &key, None, Some(unit), covers, buff);
    });
}
