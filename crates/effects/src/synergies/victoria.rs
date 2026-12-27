use super::*;
use crate::equipment::shadow::ShadowItem;
use simcore_engine::engine::Buff;
use std::rc::Rc;

const BOND: &str = "victoriaShip";
const DAMAGE: &str = "bond:victoria";

#[derive(Debug)]
struct Victoria {
    carriers: Vec<usize>,
    base: f64,
    per_layer: f64,
    pending: bool,
    share: Option<Share>,
}

#[derive(Debug)]
struct Share {
    duration: LayerScale,
    gear: Vec<(usize, Vec<Rc<ShadowItem>>)>,
}

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> Result<(), String> {
    let bb = ctx.p;
    let power = meets_count(ctx.bond, ctx.def, n(&bb["power_bond_char_cnt"]));
    let share = ctx.effect_id == "bondeffect_victoria_2";
    let units = list(&ctx.player["units"]);
    let mut state = Victoria {
        carriers: Vec::new(),
        base: number(&bb["base_damage_scale"]).unwrap_or(1.),
        per_layer: n(&bb["damage_scale_per_stack"]),
        pending: false,
        share: (power && share).then(|| Share {
            duration: LayerScale::read(
                bb,
                "share_equip_duration_base",
                "share_equip_duration_per_stack",
                "share_equip_duration_max",
            ),
            gear: Vec::new(),
        }),
    };
    for (i, unit) in ctx.definitions.iter().enumerate() {
        if !ctx.member(unit) {
            continue;
        }
        let items = list(&units[i]["items"]);
        if items.is_empty() {
            continue;
        }
        if let Some(share) = &mut state.share {
            let mut gear = Vec::new();
            for item in items {
                let id = s(item);
                if let Some(item) = ShadowItem::read(id, &ctx.equipment[id])? {
                    gear.push(Rc::new(item));
                }
            }
            if !gear.is_empty() {
                share.gear.push((i, gear));
            }
        }
        state.carriers.push(i);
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
            let is_golden_item = |id: &str| {
                if let Some(flag) = ctx.equipment[id]["isGolden"].as_bool() {
                    return flag;
                }
                if let Some(arr) = ctx.player["goldenItems"].as_array() {
                    return arr.iter().any(|v| v.as_str() == Some(id));
                }
                id.ends_with("_b")
            };
            let bonus = number(&bb["power_atk"]).unwrap_or_else(|| {
                items
                    .iter()
                    .map(|item| {
                        if is_golden_item(s(item)) {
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
    if !state.carriers.is_empty() {
        effects.seat_state.insert(state);
    }
    Ok(())
}

/// A late carrier brings its own gear to share.
pub(super) fn join(live: &mut PlayerEffects, arrival: &mut PlayerEffects, local: usize) {
    if let Some(joining) = arrival.seat_state.get_mut::<Victoria>()
        && let Some(state) = live.seat_state.get_mut::<Victoria>()
    {
        state.carriers.push(local);
        if let (Some(share), Some(own)) = (&mut state.share, &mut joining.share) {
            share.gear.extend(own.gear.drain(..).map(|(_, gear)| (local, gear)));
        }
    }
}

pub(super) fn install_hooks(hooks: &mut Hooks) {
    hooks.on_skill_start.on(0, false, |b, unit, _| {
        const NEIGHBOURS: &[[i32; 2]] = &[
            [1, -1],
            [1, 0],
            [1, 1],
            [0, -1],
            [0, 1],
            [-1, -1],
            [-1, 0],
            [-1, 1],
        ];
        let Some((effects, local)) = b.owner_effects(unit) else {
            return;
        };
        let Some(share) = effects
            .seat_state
            .get::<Victoria>()
            .and_then(|cfg| cfg.share.as_ref())
        else {
            return;
        };
        let Some((_, gear)) = share.gear.iter().find(|(carrier, _)| *carrier == local) else {
            return;
        };
        let duration = share.duration.value(effects.layers.live(BOND));
        if duration <= 0. {
            return;
        }
        let recipients: Vec<_> = NEIGHBOURS
            .iter()
            .filter_map(|offset| {
                b.deployment_members(false).find_map(|(i, _)| {
                    (i != unit
                        && b.actors()[i].field_seat() == b.actors()[unit].field_seat()
                        && b.inside_range(unit, i, std::slice::from_ref(offset)))
                    .then_some(i)
                })
            })
            .collect();
        let gear = gear.clone();
        for i in recipients {
            for item in &gear {
                item.lend(b, i, duration);
            }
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
                for i in state.carriers.clone() {
                    let mut buff = Buff::new(DAMAGE, json!({"dmgDealtMul": mul}));
                    buff.persist = true;
                    b.actor_mut(start + i).put(buff);
                }
            });
        });
}
