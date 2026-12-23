use super::*;
use simcore_engine::engine::{Battle, Buff};
use simcore_model::combat::DeathReason;

const BOND: &str = "skillfulShip";
const AURA: &str = "bond:skillfulShip";
const SIDES: [Tile; 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];
const NEIGHBORS: [Tile; 8] = [
    (1, -1),
    (1, 0),
    (1, 1),
    (0, -1),
    (0, 1),
    (-1, -1),
    (-1, 0),
    (-1, 1),
];

#[derive(Debug)]
struct Skillful {
    members: Vec<usize>,
    covered: Vec<usize>,
    applied_layers: f64,
    base: f64,
    per_layer: f64,
    wide: f64,
}

pub(super) fn members(effects: &mut PlayerEffects) -> Option<&mut Vec<usize>> {
    Some(&mut effects.seat_state.get_mut::<Skillful>()?.members)
}

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> Result<(), String> {
    let members: Vec<_> = ctx
        .definitions
        .iter()
        .enumerate()
        .filter(|(_, unit)| ctx.member(unit))
        .map(|(i, _)| i)
        .collect();
    if !members.is_empty() {
        effects.seat_state.insert(Skillful {
            members,
            covered: Vec::new(),
            applied_layers: effects.layers.live(BOND),
            base: n(&ctx.p["base_attack_speed"]),
            per_layer: n(&ctx.p["attack_speed_per_stack"]),
            wide: number(&ctx.p["power_bond_stack_cnt"]).unwrap_or(f64::INFINITY),
        });
    }
    Ok(())
}

pub(super) fn refresh(b: &mut Battle) {
    for seat in 0..b.player_effect_rosters().count() {
        refresh_seat(b, seat);
    }
}

pub(super) fn apply_layers(b: &mut Battle, seat: usize) {
    let effects = b.field_effects_mut(seat);
    let layers = effects.layers.live(BOND);
    if let Some(skillful) = effects.seat_state.get_mut::<Skillful>() {
        skillful.applied_layers = layers;
        refresh_seat(b, seat);
    }
}

fn refresh_seat(b: &mut Battle, seat: usize) {
    let (effects, roster) = b.player_effect_roster(seat);
    let start = roster.start;
    let Some(skillful) = effects.seat_state.get::<Skillful>() else {
        return;
    };
    // Placement refreshes coverage using the last applied layer count.
    let layers = skillful.applied_layers;
    let aspd = skillful.base + skillful.per_layer * layers;
    let offsets: &[_] = if layers >= skillful.wide {
        &NEIGHBORS
    } else {
        &SIDES
    };
    // Snapshot the seat once per poll. Keep encounter order for overlapping
    // operators, including any that joined from the bench after setup.
    let occupied: Vec<_> = b
        .ally_indices()
        .filter_map(|i| {
            let ally = &b.actors()[i];
            (ally.is_operator() && ally.alive && ally.field_seat() == Some(seat))
                .then(|| (ally.tile(), i))
        })
        .collect();
    let mut covered = Vec::new();
    for i in skillful.members.iter().map(|&local| start + local) {
        let actor = &b.actors()[i];
        let active = actor.alive;
        let down = actor.is_waiting_operator()
            && actor.last_exit_reason() == Some(DeathReason::Killed)
            && actor.deployment() > 0
            && actor.redeployment_at().is_finite();
        if !active && !down {
            continue;
        }
        if active && !covered.contains(&i) {
            covered.push(i);
        }
        let (row, col) = if active {
            actor.tile()
        } else {
            actor.rest_tile()
        };
        for &(dr, dc) in offsets {
            if let Some(&(_, j)) = occupied
                .iter()
                .find(|(tile, _)| *tile == (row + dr, col + dc))
                && !covered.contains(&j)
            {
                covered.push(j);
            }
        }
    }
    let stale: Vec<_> = skillful
        .covered
        .iter()
        .copied()
        .filter(|i| !covered.contains(i))
        .collect();
    for i in stale {
        b.actor_mut(i).remove(AURA);
    }
    for &i in &covered {
        let actor = b.actor_mut(i);
        let same = actor
            .buffs()
            .iter()
            .any(|buff| buff.key == AURA && buff.mods()["aspd"] == aspd);
        if !same {
            actor.put(Buff::new(AURA, json!({"aspd":aspd})));
        }
    }
    if let Some(skillful) = b.field_effects_mut(seat).seat_state.get_mut::<Skillful>() {
        skillful.covered = covered;
    }
}

pub(super) fn install_hooks(h: &mut Hooks) {
    h.on_effect_setup.on(0, true, |b| {
        if b.player_effect_rosters()
            .any(|(effects, _)| effects.seat_state.get::<Skillful>().is_some())
        {
            // Install the aura after the initial kits and core bonds.
            let h = b.hooks_mut();
            h.on_battle_start.on(0, false, refresh);
            h.on_deploy.on(0, false, |b, i, _| refresh_owner(b, i));
            h.on_death.on(0, false, refresh_owner);
            b.every_effect(0.25, false, |b| {
                refresh(b);
                true
            }); // Refresh the aura every 0.25 s.
        }
    });
}

fn refresh_owner(b: &mut Battle, i: usize) {
    let actor = &b.actors()[i];
    if actor.is_operator() && let Some(seat) = actor.field_seat() {
        refresh_seat(b, seat);
    }
}
