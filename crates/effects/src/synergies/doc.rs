// Each member grants regeneration to
// allied operators and summons in its
// current attack range. Overlapping
// members contribute independently. An
// ally loses a contribution when it leaves
// that member's range or the member
// leaves the field. Recovery starts on
// entry and updates every 0.3 seconds
// using the member's current ATK and the
// player's layers. Healing restrictions
// still allow this passive HP recovery.
use super::*;
use simcore_engine::engine::{Attr, Battle, Buff};

const BOND: &str = "docShip";
const SHELTER: &str = "bond:doc:res";
/// Time between pulses from one member to one covered ally.
pub(crate) const AURA_TRIGGER: f64 = 0.3;

fn regen_key(member: usize) -> String {
    format!("bond:doc:regen:{}", member + 1)
}

#[derive(Debug)]
struct Doc {
    members: Vec<usize>,
    hp: (f64, f64),
    element: (f64, f64),
    shelter: Option<(f64, f64)>,
    /// (member, target, next trigger time, element recovery set at the last trigger): one aura buff per pair.
    pairs: Vec<(usize, usize, f64, f64)>,
    /// Frame buffers reused by aura_tick (no allocation per frame).
    spare: Vec<(usize, usize, f64, f64)>,
    due: Vec<usize>,
    targets: Vec<bool>,
}

pub(super) fn members(effects: &mut PlayerEffects) -> Option<&mut Vec<usize>> {
    Some(&mut effects.seat_state.get_mut::<Doc>()?.members)
}

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> Result<(), String> {
    let members: Vec<_> = ctx
        .definitions
        .iter()
        .enumerate()
        .filter(|(_, unit)| ctx.member(unit))
        .map(|(i, _)| i)
        .collect();
    if members.is_empty() {
        return Ok(());
    }
    let bb = params(ctx.buffs, "act3autochess_bond_eff_doc")
        .ok_or_else(|| unsupported("synergy definition", BOND))?;
    let power = meets_count(ctx.bond, ctx.def, n(&bb["power_bond_char_cnt"]));
    effects.seat_state.insert(Doc {
        members,
        hp: (n(&bb["heal_base"]), n(&bb["heal_per_stack"])),
        element: (n(&bb["ep_heal_base"]), n(&bb["ep_heal_per_stack"])),
        shelter: power.then(|| (n(&bb["damage_res_base"]), n(&bb["damage_res_per_stack"]))),
        pairs: Vec::new(),
        spare: Vec::new(),
        due: Vec::new(),
        targets: Vec::new(),
    });
    Ok(())
}

/// A deployed member covers its own seat's operators and summons
/// while they are on the field and within its current range.
fn covers(b: &Battle, seat: usize, i: usize, j: usize) -> bool {
    let (member, ally) = (&b.actors()[i], &b.actors()[j]);
    member.alive
        && !member.is_hidden()
        && b.field_slot(j) == seat
        && ally.alive
        && !ally.is_hidden()
        && (ally.is_operator() || ally.is_summon())
        && b.body_in_current_range(i, j)
}

/// One trigger of member i's aura on target j: set the HP and element recovery from the
/// member's current ATK and the layers, and (power tier) the shelter on an operator. Returns the EP rate per second.
fn trigger(b: &mut Battle, seat: usize, i: usize, j: usize) -> f64 {
    let effects = b.field_effects(seat);
    let Some(doc) = effects.seat_state.get::<Doc>() else {
        return 0.;
    };
    let layers = effects.layers.live(BOND);
    let at = |(base, per_layer): (f64, f64)| base + per_layer * layers;
    let (heal, element) = (at(doc.hp), at(doc.element));
    let shelter = doc.shelter.map_or(0., at);
    let power = b.actors()[i].attack();
    let rate = heal * power;
    if rate > 0. {
        let mut buff = Buff::stats(&regen_key(i), [(Attr::HpRegen, rate)]);
        buff.source = Some(i);
        b.actor_mut(j).put(buff);
    }
    if shelter > 0. && b.actors()[j].is_operator() {
        let mut buff = Buff::stats(SHELTER, [(Attr::DmgTakenMul, (1. - shelter).max(0.))]);
        buff.persist = true;
        b.actor_mut(j).put(buff);
    }
    (element * power).max(0.)
}

/// Each member pulses immediately when an ally enters
/// range, then every 0.3 s for as long as that pair
/// stays in range. Leaving the field also ends coverage.
/// Shelter lasts until the last covering pair is gone.
/// Before passive recovery each frame, update coverage,
/// remove expired pairs in their previous order, then remove
/// any unsupported shelters. Resolve due pulses in the new
/// pair order before applying each pair's elemental recovery.
/// Pairs are ordered by member index and then target index,
/// so the previous and current coverage lists can be
/// compared in one pass. Reuse both buffers between frames.
fn aura_tick(b: &mut Battle, seat: usize, start: usize) -> bool {
    let Some(doc) = b.field_effects_mut(seat).seat_state.get_mut::<Doc>() else {
        return false;
    };
    let held = std::mem::take(&mut doc.pairs);
    let mut pairs = std::mem::take(&mut doc.spare);
    let mut due = std::mem::take(&mut doc.due);
    let mut targets = std::mem::take(&mut doc.targets);
    pairs.clear();
    due.clear();
    let now = b.time();
    let Some(doc) = b.field_effects(seat).seat_state.get::<Doc>() else {
        return false;
    };
    let actors = b.actors().len();
    let mut h = 0;
    for &local in &doc.members {
        let i = start + local;
        let member = &b.actors()[i];
        if !member.alive || member.is_hidden() {
            continue;
        }
        for j in 0..actors {
            if !covers(b, seat, i, j) {
                continue;
            }
            while h < held.len() && (held[h].0, held[h].1) < (i, j) {
                h += 1;
            }
            match held.get(h) {
                Some(&(hi, hj, next, ep)) if hi == i && hj == j => {
                    if now + 1e-9 < next {
                        pairs.push((i, j, next, ep));
                    } else {
                        due.push(pairs.len());
                        pairs.push((i, j, next + AURA_TRIGGER, ep));
                    }
                }
                _ => {
                    due.push(pairs.len());
                    pairs.push((i, j, now + AURA_TRIGGER, 0.));
                }
            }
        }
    }
    // Pairs that ended lose that member's recovery buff.
    let mut k = 0;
    for &(i, j, _, _) in &held {
        while k < pairs.len() && (pairs[k].0, pairs[k].1) < (i, j) {
            k += 1;
        }
        if !(k < pairs.len() && pairs[k].0 == i && pairs[k].1 == j) {
            b.actor_mut(j).remove(&regen_key(i));
        }
    }
    // Targets no pair covers lose the shelter (a second removal of the same key is a no-op).
    targets.clear();
    targets.resize(actors, false);
    for &(_, j, _, _) in &pairs {
        targets[j] = true;
    }
    for &(_, j, _, _) in &held {
        if !targets[j] {
            b.actor_mut(j).remove(SHELTER);
        }
    }
    for &k in &due {
        let (i, j, _, _) = pairs[k];
        pairs[k].3 = trigger(b, seat, i, j);
    }
    // Each covering pair restores elemental health at its last
    // rate times the frame duration. The regular regeneration
    // step already accounts for HP recovery over the same frame.
    for &(_, j, _, ep) in &pairs {
        if ep > 0. {
            b.heal_element(j, ep * simcore_engine::engine::DT, None);
        }
    }
    if let Some(doc) = b.field_effects_mut(seat).seat_state.get_mut::<Doc>() {
        doc.pairs = pairs;
        doc.spare = held;
        doc.due = due;
        doc.targets = targets;
    }
    true
}

pub(super) fn install_hooks(h: &mut Hooks) {
    h.on_effect_setup.on(0, true, |b| {
        let members: Vec<_> = b
            .player_effect_rosters()
            .enumerate()
            .filter(|(_, (effects, _))| effects.seat_state.get::<Doc>().is_some())
            .map(|(seat, (_, roster))| (seat, roster.start))
            .collect();
        for (seat, start) in members {
            // A per-frame timer: timers run at the start of each frame, before the passive recovery.
            b.every_effect(simcore_engine::engine::DT, true, move |b| aura_tick(b, seat, start));
        }
    });
}
