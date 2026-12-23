use super::*;
use simcore_engine::engine::Battle;
const ENEMY_KILLED_IN_RANGE: &str = "act1autochess_gar_event_enemykilled_inrange";
/// 周围12格: range x-1 without the carrier's own tile.
const AROUND_12: &[[i32; 2]] = &[
    [2, 0],
    [1, -1],
    [1, 0],
    [1, 1],
    [0, -2],
    [0, -1],
    [0, 1],
    [0, 2],
    [-1, -1],
    [-1, 0],
    [-1, 1],
    [-2, 0],
];

/// Traits whose text says 我方干员: kills by allied operators count, not only the carrier's.
/// Listed by id because the pack carries no trait text.
const ALLY_KILLS: &[&str] = &["garrison_66_a", "garrison_66_b"];

#[derive(Debug, Clone, Copy)]
enum Watch {
    /// The carrier's current attack range (use_attack_range / bond_use_char_range / at_root).
    Attack,
    Around,
    Killer {
        allies: bool,
    },
}

#[derive(Debug)]
struct LayerTrigger {
    unit: usize,
    cap_key: String,
    every: f64,
    count: f64,
    watch: Watch,
    grant: Grant,
    late: bool,
}
pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> bool {
    let Context {
        p, player, id, i, ..
    } = *ctx;
    let data = ctx.data;
    if id == "garrison_79_b" {
        let child_id = s(&p["give_garrison_id"]);
        let child = &data["traits"][child_id];
        if child["key"] != "act1autochess_gar_event_selfkillenemy"
            || !enabled(&child["active"])
            || p["check_bond_id"] != "siracusaShip"
        {
            return false;
        }
        let child = &child["params"];
        effects.add_seat_hook(SharedKillGrant {
            grantor: i,
            child: child_id.into(),
            params: child.clone(),
            every: n(&child["check_cnt"]).max(1.),
            harmony: positive_tier(&player["bonds"]["maniShip"]) > 0,
            cap_bonuses: list(&player["units"])
                .iter()
                .map(|u| n(&u["commandLayerCapBonus"]))
                .collect(),
        });
        return true;
    }
    let key = s(&p["key"]);
    let watch = if key == ENEMY_KILLED_IN_RANGE {
        // Choose the watched area. A global range is not supported.
        if n(&p["use_global_range"]) == 1.0 {
            return false;
        }
        if n(&p["use_attack_range"]) == 1.0 || n(&p["bond_use_char_range"]) == 1.0 {
            Watch::Attack
        } else if !s(&p["range_id"]).is_empty() {
            if s(&p["range_id"]) != "x-1" {
                return false;
            }
            Watch::Around
        } else if n(&p["at_root"]) == 1.0 || matches!(id, "garrison_70_a" | "garrison_70_b") {
            Watch::Attack
        } else {
            return false;
        }
    } else {
        Watch::Killer {
            allies: ALLY_KILLS.contains(&id),
        }
    };
    let Some(grant) = Grant::read(ctx, effects, false) else {
        return false;
    };
    let every = if key == ENEMY_KILLED_IN_RANGE {
        n(&p["kill_count"])
    } else {
        n(&p["check_cnt"])
    };
    effects.add_seat_hook(LayerTrigger {
        unit: i,
        cap_key: format!("gar:{id}:{i}"),
        every: every.max(1.0),
        count: 0.0,
        watch,
        grant,
        late: ctx.late,
    });
    true
}
#[derive(Debug, Clone)]
struct SharedKillGrant {
    grantor: usize,
    child: String,
    params: Value,
    every: f64,
    harmony: bool,
    cap_bonuses: Vec<f64>,
}

fn install_shared_kills(b: &mut Battle) {
    for seat in 0..b.player_effect_rosters().count() {
        let (effects, roster) = b.player_effect_roster(seat);
        let start = roster.start;
        for grant in effects.seat_hooks::<SharedKillGrant>().to_vec() {
            let members: Vec<_> = b
                .deployment_members(true)
                .filter(|(i, actor)| {
                    roster.contains(i)
                        && actor.bonds.iter().any(|bond| {
                            bond == "siracusaShip" || (grant.harmony && bond == "maniShip")
                        })
                })
                .map(|(i, _)| i - start)
                .collect();
            let effects = b.field_effects_mut(seat);
            for unit in members {
                // give_garrison_to_all hands every member (the granter included) one copy per granter, each with
                // its own per-battle cap; the key only keeps a repeated setup from installing a copy twice.
                let cap_key = format!("gar:{}:{unit}:{}", grant.child, grant.grantor);
                if effects
                    .seat_hooks::<LayerTrigger>()
                    .iter()
                    .any(|t| t.cap_key == cap_key)
                {
                    continue;
                }
                let index = LayerGrant::register(
                    effects,
                    unit,
                    &grant.child,
                    &grant.params,
                    grant.cap_bonuses[unit],
                );
                effects.add_seat_hook(LayerTrigger {
                    unit,
                    cap_key,
                    every: grant.every,
                    count: 0.,
                    watch: Watch::Killer { allies: false },
                    grant: Grant::Layers(index),
                    late: false,
                });
            }
        }
    }
}
fn watch_kill(
    b: &mut Battle,
    killer: Option<usize>,
    victim: usize,
    seat: usize,
    late: Option<usize>,
) {
    let (effects, roster) = b.player_effect_roster(seat);
    let start = roster.start;
    let count = effects.seat_hooks::<LayerTrigger>().len();
    for index in 0..count {
        let t = &b.field_effects(seat).seat_hooks::<LayerTrigger>()[index];
        let unit = start + t.unit;
        if t.late != late.is_some() || late.is_some_and(|owner| owner != unit) {
            continue;
        }
        let enemy = b.actors()[victim].is_enemy();
        let hit = match t.watch {
            Watch::Attack => enemy && b.actors()[unit].alive && b.in_current_range(unit, victim),
            Watch::Around => {
                enemy && b.actors()[unit].alive && b.inside_range(unit, victim, AROUND_12)
            }
            Watch::Killer { allies } => {
                killer == Some(unit) && (enemy || (allies && b.actors()[victim].is_operator()))
            }
        };
        if !hit {
            continue;
        }
        let t = &mut b.field_effects_mut(seat).seat_hooks_mut::<LayerTrigger>()[index];
        t.count += 1.0;
        if t.count % t.every == 0.0 {
            t.grant.clone().fire(b, unit);
        }
    }
}

pub(super) fn install_late(b: &mut Battle, unit: usize) {
    if b.owner_effects(unit).is_some_and(|(effects, local)| {
        effects
            .seat_hooks::<LayerTrigger>()
            .iter()
            .any(|t| t.unit == local && t.late)
    }) {
        b.hooks_mut()
            .on_kill_victim
            .on_owned(unit, 0, false, |b, killer, victim| {
                let unit = b.hook_owner().unwrap();
                watch_kill(b, killer, victim, b.field_slot(unit), Some(unit));
            });
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.on_effect_setup.on(0, false, install_shared_kills);
    // Runs before the victim leaves the field; killer is the unit that dealt the blow. Registered at effect
    // setup, after the unit kits, so that it runs after the kits' own kill listeners.
    h.on_effect_setup.on(0, true, |b| {
        b.hooks_mut()
            .on_kill_victim
            .on(0, false, |b, killer, victim| {
                for seat in 0..b.player_effect_rosters().count() {
                    watch_kill(b, killer, victim, seat, None);
                }
            });
    });
}
