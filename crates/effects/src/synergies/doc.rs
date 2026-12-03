use super::*;
use simcore_engine::engine::{Battle, Buff};

const BOND: &str = "docShip";
const SHELTER: &str = "bond:doc:res";
/// Prefab `_buffs[0].triggerInterval` of act3autochess_bond_doc_ability.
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
    /// (member, target, next trigger time, EP_RECOVERY_PER_SEC written at the last trigger): one aura buff per pair.
    pairs: Vec<(usize, usize, f64, f64)>,
    /// Frame buffers reused by aura_tick (no allocation per frame).
    spare: Vec<(usize, usize, f64, f64)>,
    due: Vec<usize>,
    targets: Vec<bool>,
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

/// Whether member i covers target j now: the member on the field, j an allied operator or summon of this seat on
/// the field, inside the member's current range (the prefab's TargetValidator, advanced options off).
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

/// One trigger of member i's [aura] on target j: rewrite HP_RECOVERY_PER_SEC and EP_RECOVERY_PER_SEC from the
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
        let mut buff = Buff::new(&regen_key(i), json!({"hpRegen": rate}));
        buff.source = Some(i);
        b.actor_mut(j).put(buff);
    }
    if shelter > 0. && b.actors()[j].is_operator() {
        let mut buff = Buff::new(SHELTER, json!({"dmgTakenMul":(1. - shelter).max(0.)}));
        buff.persist = true;
        b.actor_mut(j).put(buff);
    }
    (element * power).max(0.)
}

/// Runs every frame from the battle timers, before the frame's passive recovery. Each (member, target) pair is
/// its own aura buff (disableOverride): it triggers the moment the target comes into the member's range
/// (waitFirstTriggerInterval 0) and then every 0.3 s on its own clock (triggerInterval), and it is removed the
/// moment the target leaves the range or the member leaves the field (_removeBuffWhenTargetLeave /
/// _removeBuffWhenAbilityDetached); the shelter, a derived buff that ends with its parent, goes once no pair
/// covers its target.
///
/// Order within the frame: coverage, then the removals of the pairs that ended (in the old pairs' order), then the
/// shelters no pair holds any more, then the due triggers (in the new pairs' order), then each pair's EP. The pair
/// lists are built member by member, target by target, with ascending member indices, so both lists are sorted
/// by (member, target) and are matched by one merge walk. The buffers live in `Doc` and are reused every frame.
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
    // Targets no pair covers lose the shelter (a second removal of the same key is a no-op, as before).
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
    // EP_RECOVERY_PER_SEC is a per-second rate the client settles every frame by deltaTime (Entity.OnTick); the
    // engine has no such attribute, so each covering pair pays its last written rate x DT this frame (review astra-7
    // Rust 10). HP_RECOVERY_PER_SEC is the engine's hpRegen attribute, already settled per frame.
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
