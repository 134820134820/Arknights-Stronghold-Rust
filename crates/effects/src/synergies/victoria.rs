use super::*;
use crate::equipment::shadow::ShadowItem;
use simcore_engine::engine::{Battle, Buff};
use std::collections::BTreeMap;
use std::rc::Rc;

const BOND: &str = "victoriaShip";
const DAMAGE: &str = "bond:victoria";

#[derive(Debug)]
struct Victoria {
    carriers: BTreeMap<usize, Rc<[ShadowItem]>>,
    base: f64,
    per_layer: f64,
    pending: bool,
    duration: Option<LayerScale>,
    running: Vec<Running>,
}

#[derive(Debug)]
struct Running {
    sharer: usize,
    until: f64,
    recipients: Vec<usize>,
}

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> Result<(), String> {
    let bb = ctx.p;
    let power = meets_count(ctx.bond, ctx.def, n(&bb["power_bond_char_cnt"]));
    let share = ctx.effect_id == "bondeffect_victoria_2";
    let units = list(&ctx.player["units"]);
    let mut state = Victoria {
        carriers: BTreeMap::new(),
        base: number(&bb["base_damage_scale"]).unwrap_or(1.),
        per_layer: n(&bb["damage_scale_per_stack"]),
        pending: false,
        duration: (power && share).then(|| LayerScale::read(
            bb,
            "share_equip_duration_base",
            "share_equip_duration_per_stack",
            "share_equip_duration_max",
        )),
        running: Vec::new(),
    };
    for (i, unit) in ctx.definitions.iter().enumerate() {
        if !ctx.member(unit) {
            continue;
        }
        let items = list(&units[i]["items"]);
        if items.is_empty() {
            continue;
        }
        let piece = ctx.piece(i);
        let mut gear = Vec::new();
        if state.duration.is_some() {
            for (slot, item) in items.iter().enumerate() {
                let id = s(item);
                if let Some(item) = ShadowItem::read(id, piece, slot, &ctx.equipment[id])? {
                    gear.push(item);
                }
            }
        }
        state.carriers.insert(piece.1, gear.into());
        let mut mods = Map::new();
        put(
            &mut mods,
            "dmgDealtMul",
            state.base + state.per_layer * ctx.layers,
        );
        push(&mut effects.buffs[i], DAMAGE.into(), mods);
        if power && !share {
            let normal = n(&bb["atk_normal_equip"]);
            let golden = normal + n(&bb["atk_golden_equip"]);
            let bonus = number(&bb["power_atk"]).unwrap_or_else(|| {
                items
                    .iter()
                    .map(|item| {
                        if ctx.equipment[s(item)]["isGolden"] == true {
                            golden
                        } else {
                            normal
                        }
                    })
                    .sum()
            });
            if bonus > 0. {
                push(
                    &mut effects.buffs[i],
                    "bond:victoria:atk".into(),
                    modifiers(bonus, 0., 0.),
                );
            }
        }
    }
    effects.seat_state.insert(state);
    Ok(())
}

/// A late carrier brings its own gear to share.
pub(super) fn join(live: &mut PlayerEffects, arrival: &mut PlayerEffects) {
    if let Some(joining) = arrival.seat_state.get_mut::<Victoria>()
        && let Some(state) = live.seat_state.get_mut::<Victoria>()
    {
        state.carriers.append(&mut joining.carriers);
    }
}

fn share_mut(b: &mut Battle, seat: usize) -> Option<&mut Victoria> {
    b.field_effects_mut(seat).seat_state.get_mut::<Victoria>()
}

fn expire(b: &mut Battle, seat: usize, sharer: usize) {
    let now = b.time();
    if share_mut(b, seat).is_some_and(|share| {
        share.running.iter().any(|r| r.sharer == sharer && now >= r.until - 1e-9)
    }) {
        end_share(b, seat, sharer);
    }
}

fn end_share(b: &mut Battle, seat: usize, sharer: usize) {
    let Some(share) = share_mut(b, seat) else {
        return;
    };
    let Some(at) = share.running.iter().position(|r| r.sharer == sharer) else {
        return;
    };
    let recipients = share.running.remove(at).recipients;
    let gear = share.carriers[&sharer].clone();
    for i in recipients {
        for item in gear.iter() {
            item.take_back(b, i);
        }
    }
}

pub(super) fn install_hooks(hooks: &mut Hooks) {
    hooks.on_skill_start.on(0, false, |b, unit, _| {
        let Some((effects, local)) = b.owner_effects(unit) else {
            return;
        };
        let Some(state) = effects.seat_state.get::<Victoria>() else { return };
        let Some(duration) = &state.duration else { return };
        let Some(gear) = state.carriers.get(&local).filter(|items| !items.is_empty()) else { return };
        let duration = duration.value(effects.layers.live(BOND));
        if duration <= 0. {
            return;
        }
        let gear = gear.clone();
        let until = b.time() + duration;
        let seat = b.field_slot(unit);
        if let Some(running) = share_mut(b, seat).and_then(|share| {
            share.running.iter_mut().find(|running| running.sharer == local)
        }) {
            if until > running.until {
                running.until = until;
                b.after_effect(duration, false, move |b| expire(b, seat, local));
            }
            return;
        }
        let (row, col) = b.actors()[unit].tile();
        let recipients: Vec<_> = b.seat_pieces(Some(seat))
            .filter_map(|(i, ally)| {
                let (r, c) = ally.tile();
                (i != unit && (row - r).abs().max((col - c).abs()) <= 1).then_some(i)
            })
            .collect();
        for &i in &recipients {
            for item in gear.iter() {
                item.lend(b, i);
            }
        }
        if let Some(share) = share_mut(b, seat) {
            share.running.push(Running { sharer: local, until, recipients });
        }
        b.after_effect(duration, false, move |b| expire(b, seat, local));
    });
    hooks.on_death_context.on(0, false, |b, unit, _, _, _| {
        if let Some((_, local)) = b.owner_effects(unit) {
            end_share(b, b.field_slot(unit), local);
        }
    });
    hooks
        .on_bond_layer_gain
        .on(-100, false, |b, player, bond, _, _, _, _| {
            if bond != BOND {
                return;
            }
            // Each player on a shared (leader) field reads its own layers.
            let Some(seat) = b.player_slot(player) else {
                return;
            };
            let Some(state) = b
                .field_effects_mut(seat)
                .seat_state
                .get_mut::<Victoria>()
                .filter(|s| !s.pending)
            else {
                return;
            };
            state.pending = true;
            b.after_effect(0., false, move |b| {
                let start = b.player_effect_roster(seat).1.start;
                let effects = b.field_effects_mut(seat);
                let layers = effects.layers.live(BOND);
                let Some(state) = effects.seat_state.get_mut::<Victoria>() else {
                    return;
                };
                state.pending = false;
                let mul = state.base + state.per_layer * layers;
                for i in state.carriers.keys().copied().collect::<Vec<_>>() {
                    let mut buff = Buff::new(DAMAGE, json!({"dmgDealtMul": mul}));
                    buff.persist = true;
                    b.actor_mut(start + i).put(buff);
                }
            });
        });
}
