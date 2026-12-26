use super::*;
use simcore_engine::engine::{Attr, Battle, hooks::Watch};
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
    /// What `covered` was worked out from.
    seen: Coverage,
    /// The buffer the next frame's is written to.
    next: Coverage,
    applied_layers: f64,
    base: f64,
    per_layer: f64,
    wide: f64,
}

/// Everything the coverage depends on.
#[derive(Debug, Default, PartialEq)]
struct Coverage {
    /// Whether the bond covers all eight tiles around a member or only the four adjacent ones.
    wide: bool,
    /// The seat's units on the field and their tiles, in encounter order: for overlapping characters the first counts.
    occupied: Vec<(Tile, usize)>,
    /// The members that spread the aura, whether they are on the field, and from where.
    sources: Vec<(usize, bool, Tile)>,
}

impl Coverage {
    fn read(&mut self, b: &Battle, seat: usize, start: usize, members: &[usize], wide: bool) {
        self.wide = wide;
        self.occupied.clear();
        self.occupied.extend(b.ally_indices().filter_map(|i| {
            let ally = &b.actors()[i];
            (ally.alive && masked_in(ally) && ally.field_seat() == Some(seat)).then(|| (ally.tile(), i))
        }));
        self.sources.clear();
        self.sources.extend(members.iter().filter_map(|&local| {
            let i = start + local;
            let actor = &b.actors()[i];
            if actor.alive {
                return Some((i, true, actor.tile()));
            }
            let down = actor.is_waiting_operator()
                && actor.last_exit_reason() == Some(DeathReason::Killed)
                && actor.deployment() > 0
                && actor.redeployment_at().is_finite();
            down.then(|| (i, false, actor.rest_tile()))
        }));
    }

    /// The units covered, each once, in the order the members reach them.
    fn covered(&self) -> Vec<usize> {
        let offsets: &[_] = if self.wide { &NEIGHBORS } else { &SIDES };
        let mut covered = Vec::new();
        for &(i, active, (row, col)) in &self.sources {
            if active && !covered.contains(&i) {
                covered.push(i);
            }
            for &(dr, dc) in offsets {
                if let Some(&(_, j)) = self
                    .occupied
                    .iter()
                    .find(|(tile, _)| *tile == (row + dr, col + dc))
                    && !covered.contains(&j)
                {
                    covered.push(j);
                }
            }
        }
        covered
    }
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
            seen: Coverage::default(),
            next: Coverage::default(),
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
    let start = b.player_effect_roster(seat).1.start;
    let Some(skillful) = b.field_effects_mut(seat).seat_state.get_mut::<Skillful>() else {
        return;
    };
    let mut next = std::mem::take(&mut skillful.next);
    let skillful = b.field_effects(seat).seat_state.get::<Skillful>().unwrap();
    // Placement refreshes coverage using the last applied layer count.
    let layers = skillful.applied_layers;
    let aspd = skillful.base + skillful.per_layer * layers;
    next.read(b, seat, start, &skillful.members, layers >= skillful.wide);
    let mut stale = Vec::new();
    let skillful = b.field_effects_mut(seat).seat_state.get_mut::<Skillful>().unwrap();
    if next != skillful.seen {
        let covered = next.covered();
        stale.extend(skillful.covered.iter().copied().filter(|i| !covered.contains(i)));
        skillful.covered = covered;
        std::mem::swap(&mut skillful.seen, &mut next);
    }
    skillful.next = next;
    let covered = std::mem::take(&mut skillful.covered);
    for i in stale {
        b.actor_mut(i).remove(AURA);
    }
    for &i in &covered {
        b.hold_stats(i, AURA, Some([(Attr::Aspd, aspd)]));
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
            b.hooks_mut().on_tick.watch(None, Watch::ALLIES, |b, _| refresh(b));
        }
    });
}

fn refresh_owner(b: &mut Battle, i: usize) {
    let actor = &b.actors()[i];
    if masked_in(actor) && let Some(seat) = actor.field_seat() {
        refresh_seat(b, seat);
    }
}
