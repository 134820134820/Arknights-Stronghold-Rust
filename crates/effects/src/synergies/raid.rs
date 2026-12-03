use super::*;
use simcore_engine::engine::{Battle, Buff, Flag};
use simcore_model::{
    combat::DeathReason,
    grid::rotate_offset,
    unit_content::{SkillKind, SpType},
};

const BOND: &str = "raidShip";
const JUMP: &str = "bond:raidShip";
const MILESTONE: &str = "bond:raidShip:aspd";
const POLL: f64 = 0.25;
const SEARCH: i32 = 2;
const TARGETS: usize = 8;

#[derive(Debug)]
struct Raid {
    members: Vec<(usize, bool)>,
    bb: Value,
}

#[derive(Debug, Default)]
struct RaidLayerRefresh(bool);

#[derive(Debug, Default)]
struct EarlyRevive(Option<u32>);

fn mods(bb: &Value, layers: f64) -> Map<String, Value> {
    let mut out = modifiers(
        n(&bb["base_atk"]) + n(&bb["atk_per_stack"]) * layers,
        0.,
        n(&bb["base_max_hp"]) + n(&bb["max_hp_per_stack"]) * layers,
    );
    let aspd = n(&bb["base_attack_speed"]) + n(&bb["attack_speed_per_stack"]) * layers;
    if aspd != 0. {
        put(&mut out, "aspd", aspd)
    }
    out
}

fn milestone(bb: &Value, layers: f64) -> Option<Map<String, Value>> {
    if layers < number(&bb["power_bond_stack_cnt"]).unwrap_or(f64::INFINITY) {
        return None;
    }
    let mut mods = Map::new();
    put(&mut mods, "aspd", n(&bb["power_attack_speed"]));
    for (field, key) in [
        ("power_cost_scale", "costMul"),
        ("power_respawn_time", "redeployMul"),
    ] {
        if let Some(value) = number(&bb[field]) {
            put(&mut mods, key, value);
        }
    }
    Some(mods)
}

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> Result<(), String> {
    let members: Vec<_> = ctx
        .definitions
        .iter()
        .enumerate()
        .filter_map(|(i, unit)| {
            ctx.member(unit)
                .then_some((i, ctx.positions[i] == "RANGED"))
        })
        .collect();
    if let Some(mods) = milestone(ctx.p, ctx.layers) {
        for (i, unit) in ctx.definitions.iter().enumerate() {
            if !unit.is_null() {
                push(&mut effects.buffs[i], MILESTONE.into(), mods.clone());
            }
        }
    }
    effects.uses_ground_path_tiles |= members.iter().any(|&(_, ranged)| !ranged);
    effects.seat_state.insert(Raid {
        members,
        bb: ctx.p.clone(),
    });
    if effects.layers.gains_enabled() {
        effects.seat_state.insert(RaidLayerRefresh::default());
    }
    Ok(())
}

fn refresh(b: &mut Battle, seat: usize) {
    b.field_effects_mut(seat)
        .seat_state
        .insert(RaidLayerRefresh(false));
    let (effects, roster) = b.player_effect_roster(seat);
    let count = effects.layers.live(BOND);
    let Some(raid) = effects.seat_state.get::<Raid>() else {
        return;
    };
    let bonus = milestone(&raid.bb, count);
    let jump = Value::Object(mods(&raid.bb, count));
    let members = raid.members.clone();
    if let Some(bonus) = bonus {
        // JS captures st.ops when the bond is installed.
        for i in roster.clone() {
            if b.actors()[i].is_operator() {
                let mut buff = Buff::new(MILESTONE, Value::Object(bonus.clone()));
                buff.persist = true;
                b.actor_mut(i).put(buff);
            }
        }
    }
    for (local, _) in members {
        let i = roster.start + local;
        if b.actors()[i].buffs().iter().any(|buff| buff.key == JUMP) {
            b.actor_mut(i).put(Buff::new(JUMP, jump.clone()));
        }
    }
}

fn ground_enemy(enemy: &Actor) -> bool {
    enemy.alive
        && enemy.is_enemy()
        && !enemy.is_hidden()
        && !enemy.is_flying()
        && !enemy.flag(Flag::Untargetable)
        && !enemy.flag(Flag::Sleep)
}

fn targets(b: &Battle, i: usize, revived: bool) -> Vec<usize> {
    let owner = b.actors()[i].field_seat();
    let (mut own, other): (Vec<_>, Vec<_>) = b
        .actors()
        .iter()
        .enumerate()
        .filter(|(_, e)| ground_enemy(e))
        .partition(|(_, e)| e.field_seat() == owner);
    if own.is_empty() {
        own = other;
    }
    let mut order: Vec<_> = own
        .into_iter()
        .map(|(j, e)| {
            let taunt = if revived {
                e.enemy_target_priority().0
            } else {
                0.
            };
            (j, taunt, b.remaining(j))
        })
        .collect();
    order.sort_by(|a, z| {
        z.1.total_cmp(&a.1)
            .then_with(|| a.2.total_cmp(&z.2))
            .then(a.0.cmp(&z.0))
    });
    order.into_iter().take(TARGETS).map(|(j, _, _)| j).collect()
}

fn body(enemy: &Actor) -> Vec<Tile> {
    if let Some(shape) = enemy.enemy_shape() {
        let (x, y) = enemy.position();
        shape
            .keys(x, y, ROWS, COLS)
            .map(|k| (i32::from(k) / COLS, i32::from(k) % COLS))
            .collect()
    } else {
        center_tile(enemy).into_iter().collect()
    }
}

fn landing(b: &Battle, unit: usize, ranged: bool, enemy: usize, reach: &[Tile]) -> Option<Tile> {
    let e = &b.actors()[enemy];
    let body = body(e);
    let (er, ec) = e.tile();
    let (row_lo, row_hi) = (
        body.iter().map(|p| p.0).min()?,
        body.iter().map(|p| p.0).max()?,
    );
    let (col_lo, col_hi) = (
        body.iter().map(|p| p.1).min()?,
        body.iter().map(|p| p.1).max()?,
    );
    let actor = &b.actors()[unit];
    let path = (!ranged && actor.block_capacity() > 0.).then(|| b.ground_path_tiles());
    let grid = b.battlefield();
    body.iter()
        .flat_map(|&(br, bc)| reach.iter().map(move |&(dr, dc)| (br - dr, bc - dc)))
        .filter(|&(r, c)| {
            (r.clamp(row_lo, row_hi) - r).abs() <= SEARCH
                && (c.clamp(col_lo, col_hi) - c).abs() <= SEARCH
                && b.on_field_board((r, c), true)
                && (grid.can_stand((r, c)) || ranged && grid.can_stand_ranged((r, c)))
                && !b.reserved((r, c), None)
        })
        .min_by_key(|&(r, c)| {
            let can_block = path.as_ref().is_some_and(|p| {
                grid.passable((r, c)) && (p.contains(&(r, c)) || body.contains(&(r, c)))
            });
            let (dr, dc) = (r - er, c - ec);
            let (local_col, local_row) = rotate_offset((dc, dr), actor.direction());
            (
                !can_block,
                dr.abs().max(dc.abs()),
                dr.abs() + dc.abs(),
                (local_row, local_col),
            )
        })
}

fn poll(b: &mut Battle) -> bool {
    let raids: Vec<_> = b
        .player_effect_rosters()
        .filter_map(|(effects, roster)| {
            let raid = effects.seat_state.get::<Raid>()?;
            Some((
                roster.start,
                raid.members.clone(),
                number(&raid.bb["no_attack_duration"]).unwrap_or(10.),
                Value::Object(mods(&raid.bb, effects.layers.live(BOND))),
            ))
        })
        .collect();
    for (start, members, delay, buff) in raids {
        poll_seat(b, start, members, delay, buff);
    }
    true
}

fn poll_seat(b: &mut Battle, start: usize, members: Vec<(usize, bool)>, delay: f64, buff: Value) {
    for (local, ranged) in members {
        let i = start + local;
        let actor = &b.actors()[i];
        if !actor.alive || actor.is_hidden() || actor.flag(Flag::Stun) {
            continue;
        }
        let revived =
            actor.content().get::<EarlyRevive>().and_then(|s| s.0) == Some(actor.deployment());
        if revived {
            b.actor_mut(i).content_mut().insert(EarlyRevive(None));
            b.refresh_block_contacts(i);
            if b.actors()[i].is_blocking() {
                continue;
            }
        }
        let actor = &b.actors()[i];
        let ready = actor.skill_definition().is_some_and(|skill| {
            let timed = matches!(
                skill.kind,
                SkillKind::Duration | SkillKind::Ammo | SkillKind::Toggle
            );
            skill.kind != SkillKind::Passive && actor.charges() > 0 && !(timed && actor.active)
                || actor.active
                    && (skill.kind == SkillKind::Passive || skill.sp_type == SpType::None)
        });
        let idle = b.time() - actor.last_attack_time().max(actor.deployed_at()) >= delay - 1e-9;
        if !(revived || ready || idle) {
            continue;
        }
        // raidPoll queries the tile index for visible enemies and scans live stealth separately.
        if !revived
            && (!b.unsorted_range_targets(i).is_empty()
                || b.actors().iter().enumerate().any(|(j, e)| {
                    ground_enemy(e) && e.stealthed() && b.body_in_current_range(i, j)
                }))
        {
            continue;
        }
        let reach = b.base_attack_offsets(i);
        for j in targets(b, i, revived) {
            let Some(tile) = landing(b, i, ranged, j, &reach) else {
                continue;
            };
            b.retreat(i, DeathReason::Raid, false, false);
            let jumped = b.redeploy_operator(i, Some(tile), true);
            if jumped {
                b.actor_mut(i).put(Buff::new(JUMP, buff.clone()));
            }
            if jumped || b.redeploy_operator(i, None, true) {
                break;
            }
        }
    }
}

pub(super) fn install_hooks(h: &mut Hooks) {
    h.on_effect_setup.on(0, true, |b| {
        if b.player_effect_rosters().any(|(effects, _)| {
            effects
                .seat_state
                .get::<Raid>()
                .is_some_and(|r| !r.members.is_empty())
        }) {
            b.every_effect(POLL, false, poll);
        }
    });
    h.on_bond_layer_gain.on(0, false, |b, player, id, _, _, _, _| {
        if id == BOND
            && let Some(seat) = b.player_slot(player)
            && let Some(pending) = b.field_effects_mut(seat).seat_state.get_mut::<RaidLayerRefresh>()
            && !pending.0
        {
            pending.0 = true;
            b.after_effect(0., false, move |b| refresh(b, seat));
        }
    });
    h.on_deploy.on(0, false, |b, i, initial| {
        let actor = &b.actors()[i];
        if !initial
            && !actor.is_move_deployment()
            && actor.last_exit_reason() == Some(DeathReason::Killed)
            && actor.redeployment_at() > b.time() + 1e-9
            && b.owner_effects(i).is_some_and(|(effects, local)| {
                effects
                    .seat_state
                    .get::<Raid>()
                    .is_some_and(|raid| raid.members.iter().any(|&(j, _)| j == local))
            })
        {
            let deployment = actor.deployment();
            b.actor_mut(i)
                .content_mut()
                .insert(EarlyRevive(Some(deployment)));
        }
    });
}
