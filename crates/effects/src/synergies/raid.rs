// 突袭 (raidShip): the bond's buffs and the jump that moves a unit to an enemy.
use super::*;
use simcore_engine::engine::{Battle, Buff, Flag};
use simcore_model::{combat::DeathReason, grid::rotate_offset, unit_content::SkillKind};

const BOND: &str = "raidShip";
const JUMP: &str = "bond:raidShip";
const MILESTONE: &str = "bond:raidShip:aspd";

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

/// A late member: its index and whether it is ranged.
pub(super) fn join(live: &mut PlayerEffects, arrival: &mut PlayerEffects, local: usize) {
    if let Some(&(_, ranged)) = arrival.seat_state.get::<Raid>().and_then(|raid| raid.members.first())
        && let Some(raid) = live.seat_state.get_mut::<Raid>()
    {
        raid.members.push((local, ranged));
    }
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
        for i in seat_operators(b, seat) {
            let mut buff = Buff::new(MILESTONE, Value::Object(bonus.clone()));
            buff.persist = true;
            b.actor_mut(i).put(buff);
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

// Jump targets are all ground enemies, sorted by taunt level first and then by the shorter remaining route;
// ties keep the earlier unit.
fn targets(b: &Battle, i: usize) -> Vec<usize> {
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
        .map(|(j, e)| (j, e.enemy_target_priority().0, b.remaining(j)))
        .collect();
    order.sort_by(|a, z| {
        z.1.total_cmp(&a.1)
            .then_with(|| a.2.total_cmp(&z.2))
            .then(a.0.cmp(&z.0))
    });
    order.into_iter().map(|(j, _, _)| j).collect()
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

fn opposite(facing: &str) -> &'static str {
    match facing {
        "LEFT" => "RIGHT",
        "UP" => "DOWN",
        "DOWN" => "UP",
        _ => "LEFT",
    }
}

// Range 1-1 ([0,0] and [0,1]) seen from a unit facing `facing`.
fn front(tile: Tile, facing: &str) -> [Tile; 2] {
    let (dr, dc) = rotate_offset((0, 1), facing);
    [tile, (tile.0 + dr, tile.1 + dc)]
}

// For each tile the target occupies, try the tile itself and then the one behind it (opposite to the unit's
// facing); the first one the unit can be deployed on wins. So the unit lands on or right behind its target,
// keeping its facing, and does not move if no such tile is free.
fn landing(b: &Battle, unit: usize, ranged: bool, enemy: usize) -> Option<Tile> {
    let back = opposite(b.actors()[unit].direction());
    let grid = b.battlefield();
    body(&b.actors()[enemy])
        .into_iter()
        .flat_map(|tile| front(tile, back))
        .find(|&tile| {
            b.on_field_board(tile, true)
                && (grid.can_stand(tile) || ranged && grid.can_stand_ranged(tile))
                && !b.reserved(tile, None)
        })
}

// Whether an enemy is on the unit's tile or the one ahead (not its attack range).
fn enemy_ahead(b: &Battle, i: usize) -> bool {
    let a = &b.actors()[i];
    let tiles = front(a.tile(), a.direction());
    b.actors().iter().any(|e| {
        e.alive && e.is_enemy() && body(e).iter().any(|t| tiles.contains(t))
    })
}

/// Per deployment: whether the unit has jumped in, and the clocks of the bond's periodic checks.
#[derive(Debug)]
struct RaidState {
    deployment: u32,
    spawned: bool,
    next_poll: f64,
    next_skill: f64,
    trig_at: Option<f64>,
}

// The main and attack checks run every 0.5 s after a first 2 s, the skill check every 0.3 s from the start.
// A unit that jumps is deployed anew and starts fresh clocks.
const FIRST_POLL: f64 = 2.;
const SKILL_POLL: f64 = 0.3;
const TRIG_POLL: f64 = 0.3;

fn state(b: &mut Battle, i: usize) -> &mut RaidState {
    let deployment = b.actors()[i].deployment();
    let at = b.actors()[i].deployed_at();
    let a = b.actor_mut(i);
    let fresh = a.content().get::<RaidState>().is_none_or(|s| s.deployment != deployment);
    if fresh {
        a.content_mut().insert(RaidState {
            deployment,
            spawned: false,
            next_poll: at + FIRST_POLL,
            next_skill: at,
            trig_at: None,
        });
    }
    a.content_mut().get_mut::<RaidState>().unwrap()
}

#[derive(Clone, Copy, PartialEq)]
enum Sp {
    Full,
    Keep,
}

// The opening and delayed jumps transfer full capacity. The idle jump transfers the current SP ratio.
fn jump(b: &mut Battle, i: usize, ranged: bool, sp: Sp) -> bool {
    let ratio = match sp {
        Sp::Keep => b.actors()[i].skill_point_ratio(),
        Sp::Full => 1.,
    };
    for j in targets(b, i) {
        let Some(tile) = landing(b, i, ranged, j) else {
            continue;
        };
        b.retreat(i, DeathReason::Raid, false, false);
        if !b.redeploy_operator(i, Some(tile), Some(ratio)) {
            b.redeploy_operator(i, None, Some(ratio));
            return false;
        }
        state(b, i).spawned = true;
        return true;
    }
    false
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
    let now = b.time();
    for (local, ranged) in members {
        let i = start + local;
        let actor = &b.actors()[i];
        if !actor.alive || actor.is_hidden() {
            continue;
        }
        let revived =
            actor.content().get::<EarlyRevive>().and_then(|s| s.0) == Some(actor.deployment());
        if revived {
            b.actor_mut(i).content_mut().insert(EarlyRevive(None));
            b.refresh_block_contacts(i);
            if !b.actors()[i].is_blocking() {
                jump(b, i, ranged, Sp::Keep);
            }
            continue;
        }
        skill_bonus(b, i, now, &buff);
        // [trig]: an AUTO skill that started unblocked before any jump retries every 0.3 s while it lasts.
        if let Some(at) = state(b, i).trig_at
            && now + 1e-9 >= at
        {
            let active = b.actors()[i].active;
            let s = state(b, i);
            s.trig_at = (active && !s.spawned).then_some(at + TRIG_POLL);
            if active && !s.spawned && jump(b, i, ranged, Sp::Full) {
                continue;
            }
        }
        let s = state(b, i);
        if now + 1e-9 < s.next_poll {
            continue;
        }
        s.next_poll += 0.5;
        let spawned = s.spawned;
        if b.actors()[i].flag(Flag::Stun) {
            continue;
        }
        let actor = &b.actors()[i];
        let Some(skill) = actor.skill_definition() else {
            continue;
        };
        // Main buff: a passive skill jumps once; any other skill jumps whenever it is ready, not running, and
        // nothing stands on the unit's tile or the one ahead (keeping a full SP bar).
        let ready = if skill.kind == SkillKind::Passive {
            !spawned
        } else {
            actor.charges() > 0 && !actor.active && !enemy_ahead(b, i)
        };
        if ready && jump(b, i, ranged, Sp::Full) {
            continue;
        }
        // [attack]: no attack for `no_attack_duration` since the last one or this deployment, SP ratio kept.
        let actor = &b.actors()[i];
        let idle = now - actor.last_attack_time().max(actor.deployed_at()) >= delay - 1e-9;
        if idle {
            jump(b, i, ranged, Sp::Keep);
        }
    }
}

// [skill]: while the skill is running the member gets the layer-scaled ATK, HP and ASPD; the values
// drop to 0 when the skill ends. Polled every 0.3 s from deployment.
fn skill_bonus(b: &mut Battle, i: usize, now: f64, buff: &Value) {
    let s = state(b, i);
    if now + 1e-9 < s.next_skill {
        return;
    }
    s.next_skill += SKILL_POLL;
    let affecting = b.actors()[i].active
        || b.actors()[i].skill_definition().is_some_and(|k| k.kind == SkillKind::Passive);
    let has = b.actors()[i].buffs().iter().any(|x| x.key == JUMP);
    if affecting && !has {
        let mut bonus = Buff::new(JUMP, buff.clone());
        bonus.persist = true;
        b.actor_mut(i).put(bonus);
    }
}

fn skill_finished(b: &mut Battle, i: usize) {
    if b.actors()[i].buffs().iter().any(|x| x.key == JUMP)
        && b.owner_effects(i).is_some_and(|(effects, local)| {
            effects.seat_state.get::<Raid>().is_some_and(|raid| raid.members.iter().any(|&(j, _)| j == local))
        })
    {
        b.actor_mut(i).remove(JUMP);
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
            b.every_effect(simcore_engine::engine::DT, false, poll);
        }
    });
    // An automatic skill that starts before any jump, with the unit not blocking, adds [trig].
    h.on_skill_start.on(0, false, |b, i, skill| {
        if skill.manual
            || skill.kind == SkillKind::Passive
            || b.actors()[i].is_blocking()
            || !b.owner_effects(i).is_some_and(|(effects, local)| {
                effects.seat_state.get::<Raid>().is_some_and(|raid| raid.members.iter().any(|&(j, _)| j == local))
            })
        {
            return;
        }
        let now = b.time();
        let s = state(b, i);
        if !s.spawned {
            s.trig_at = Some(now + TRIG_POLL);
        }
    });
    h.on_skill_end.on(0, false, |b, i, _| skill_finished(b, i));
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
    // A revive: back from a knock-out before its redeploy timer, or through a revive card that zeroed the timer.
    h.on_deploy.on(0, false, |b, i, initial| {
        let actor = &b.actors()[i];
        if !initial
            && !actor.is_move_deployment()
            && actor.last_exit_reason() == Some(DeathReason::Killed)
            && (actor.redeployment_at() > b.time() + 1e-9 || actor.revived_by_card())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn landing_candidates_are_the_target_tile_then_the_tile_behind_it() {
        // A right-facing unit searches range 1-1 turned LEFT from the enemy: on it, then one column back.
        assert_eq!(front((9, 9), opposite("RIGHT")), [(9, 9), (9, 8)]);
        assert_eq!(front((9, 9), opposite("LEFT")), [(9, 9), (9, 10)]);
        // The unit's own tile and the one ahead.
        assert_eq!(front((4, 4), "RIGHT"), [(4, 4), (4, 5)]);
    }
}
