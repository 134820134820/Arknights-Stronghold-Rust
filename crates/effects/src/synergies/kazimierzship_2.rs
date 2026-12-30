use simcore_engine::engine::Cadence;
use super::*;
use simcore_engine::engine::{DamagePath, AttackType, Battle, Buff, DamageEvent};
use simcore_model::combat::{DamageType, DeathReason, Status};

const BOND: &str = "kazimierzShip";
const TAG: &str = "bond:kazimierz";

#[derive(Debug)]
struct Kazimierz {
    members: Vec<usize>,
    per_deploy: f64,
    base_cap: f64,
    cap_per_layer: f64,
    deploys: u32,
    pending: bool,
    rider: Option<(f64, LayerScale)>,
    calls_hand: bool,
    legacy: Option<Legacy>,
    /// Track each member's latest successful cast for its extra-damage window.
    cast_at: std::collections::HashMap<usize, f64>,
}

#[derive(Debug)]
struct Legacy {
    interval: f64,
    radius: f64,
    pulse: f64,
    stun: f64,
    pure: f64,
}

pub(super) fn members(effects: &mut PlayerEffects) -> Option<&mut Vec<usize>> {
    Some(&mut effects.seat_state.get_mut::<Kazimierz>()?.members)
}

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> Result<(), String> {
    let legacy = ctx.effect_id == "bondeffect_kazimierz";
    if !matches!(
        ctx.effect_id,
        "bondeffect_kazimierz" | "bondeffect_kazimierz_2"
    ) {
        return Err(unsupported("Kazimierz effect combination", ctx.effect_id));
    }
    let members = ctx
        .definitions
        .iter()
        .enumerate()
        .filter(|(_, unit)| ctx.member(unit))
        .map(|(i, _)| i)
        .collect();
    let p = ctx.p;
    let power = meets_count(ctx.bond, ctx.def, n(&p["power_bond_char_cnt"]));
    effects.seat_state.insert(Kazimierz {
        members,
        per_deploy: n(&p["atk_when_born"]),
        base_cap: n(&p["base_max_atk_when_born"]),
        cap_per_layer: n(&p["max_atk_when_born_per_stack"]),
        deploys: 0,
        pending: false,
        rider: (power && !legacy).then(|| {
            (
                n(&p["ex_damage_duration"]),
                LayerScale::read(
                    p,
                    "ex_atk_scale_base",
                    "ex_atk_scale_per_stack",
                    "ex_atk_scale_max",
                ),
            )
        }),
        calls_hand: power && !legacy,
        legacy: (power && legacy).then(|| Legacy {
            interval: n(&p["damage_interval"]),
            radius: n(&p["range_radius"]),
            pulse: n(&p["damage_atk_scale"]),
            stun: n(&p["stun"]),
            pure: n(&p["pure_atk_scale"]),
        }),
        cast_at: Default::default(),
    });
    Ok(())
}

fn layers(effects: &PlayerEffects) -> f64 {
    effects.layers.live(BOND)
}

fn refresh(b: &mut Battle, seat: usize) {
    let (effects, roster) = b.player_effect_roster(seat);
    let Some(k) = effects.seat_state.get::<Kazimierz>() else {
        return;
    };
    let bonus =
        (k.per_deploy * f64::from(k.deploys)).min(k.base_cap + k.cap_per_layer * layers(effects));
    if bonus > 0. {
        for i in k.members.clone() {
            let mut buff = Buff::new(TAG, json!({"atkPct": bonus}));
            buff.persist = true;
            b.actor_mut(roster.start + i).put(buff);
        }
    }
}

fn add_damage(b: &mut Battle, target: usize, hit: &DamageEvent, _: f64) {
    let Some(source) = hit.source else { return };
    let Some((effects, local)) = b.owner_effects(source) else {
        return;
    };
    let enemy = &b.actors()[target];
    // Elemental damage and damage over time
    // can also trigger this extra damage.
    if !enemy.is_enemy() || !enemy.alive || !crate::non_addition_damage(hit) {
        return;
    }
    let Some((window, scale)) = effects
        .seat_state
        .get::<Kazimierz>()
        .filter(|state| state.members.contains(&local))
        .and_then(|state| state.rider.as_ref())
    else {
        return;
    };
    let carrier = &b.actors()[source];
    let cast_at = effects.seat_state.get::<Kazimierz>().and_then(|k| k.cast_at.get(&local).copied());
    if !rider_window_open(b.time(), carrier.deployed_at(), cast_at, *window) {
        return;
    }
    let scale = scale.value(layers(effects));
    if scale > 0. {
        let mut rider = DamageEvent::classified(
            Some(source), DamageType::True, scale * carrier.attack(),
            DamagePath::NotApplicable,
            AttackType::Addition,
        );
        rider.tags = vec!["addition", TAG];
        b.deal_damage(target, rider);
    }
}

/// Deployment opens the extra-damage window for ex_damage_duration.
/// Each successful skill cast restarts the full window,
/// even if the previous window is still open.
fn rider_window_open(now: f64, deployed_at: f64, cast_at: Option<f64>, window: f64) -> bool {
    let opened = cast_at.map_or(deployed_at, |cast| cast.max(deployed_at));
    window > 0. && now <= opened + window + 1e-9
}

fn legacy_pulse(b: &mut Battle, seat: usize) -> bool {
    let (effects, roster) = b.player_effect_roster(seat);
    let Some(state) = effects.seat_state.get::<Kazimierz>() else {
        return false;
    };
    let Some(cfg) = state.legacy.as_ref() else {
        return false;
    };
    let (radius, pulse, stun) = (cfg.radius, cfg.pulse, cfg.stun);
    for local in state.members.clone() {
        let source = roster.start + local;
        let carrier = &b.actors()[source];
        if !carrier.alive || carrier.hidden || !carrier.is_blocking() {
            continue;
        }
        let (x, y) = carrier.position();
        let amount = pulse * carrier.attack();
        // The Kazimierz pulse also hits sleeping, stealthed
        // and otherwise untargetable enemies within its radius.
        let targets: Vec<_> = (0..b.actors().len())
            .filter(|&j| crate::located_enemy(&b.actors()[j]) && b.actors()[j].centre_in_circle(x, y, radius))
            .collect();
        for target in targets {
            if b.actors()[target].alive {
                let mut hit = cavalry_pulse(source, amount);
                hit.can_dodge = false;
                hit.tags.push(TAG);
                b.deal_damage(target, hit);
                if stun > 0. && b.actors()[target].alive {
                    b.status(source, target, Status::Stun, stun);
                }
            }
        }
    }
    true
}

fn legacy_rider(b: &mut Battle, target: usize, hit: &mut DamageEvent, _: &mut f64) {
    let Some(source) = hit.source else { return };
    let Some((effects, local)) = b.owner_effects(source) else {
        return;
    };
    if hit.attack_type != AttackType::Normal
        || hit.kind == DamageType::Element
        || hit.tags.iter().any(|tag| matches!(*tag, TAG | "hpLoss"))
        || !b.actors()[target].is_enemy()
        || !b.actors()[target].alive
        || b.actors()[source].is_blocking()
    {
        return;
    }
    let Some(scale) = effects
        .seat_state
        .get::<Kazimierz>()
        .filter(|state| state.members.contains(&local))
        .and_then(|state| state.legacy.as_ref())
        .map(|cfg| cfg.pure)
        .filter(|&scale| scale > 0.)
    else {
        return;
    };
    let mut rider = DamageEvent::classified_sourceless(
        DamageType::True, scale * b.actors()[source].attack(), Some(source), Some(source),
        DamagePath::NotApplicable,
        AttackType::Addition,
    );
    rider.can_dodge = false;
    rider.tags.push(TAG);
    b.deal_damage(target, rider);
}

pub(super) fn install_timer(b: &mut Battle, seat: usize) {
    if let Some(cfg) = b.field_effects(seat).seat_state.get::<Kazimierz>().and_then(|s| s.legacy.as_ref())
        && cfg.interval > 0.
        && cfg.pulse > 0.
    {
        b.schedule_periodic(Cadence::delayed(cfg.interval), None, move |b| legacy_pulse(b, seat));
    }
}

pub(super) fn install_hooks(h: &mut Hooks) {
    h.on_effect_setup.on(0, true, |b| {
        if !installed::<Kazimierz>(b) {
            return;
        }
        b.hooks_mut()
            .on_death_context
            .on(0, false, |b, unit, reason, _, _| {
                let actor = &b.actors()[unit];
                if reason != DeathReason::Killed
                    || !actor.is_waiting_operator()
                    || !actor.unit_content().is_some_and(|op| {
                        op.deployment_position
                            == Some(simcore_model::unit_content::DeploymentPosition::Melee)
                    })
                {
                    return;
                }
                let Some((effects, local)) = b.owner_effects(unit) else {
                    return;
                };
                if effects
                    .seat_state
                    .get::<Kazimierz>()
                    .is_some_and(|cfg| cfg.calls_hand && cfg.members.contains(&local))
                {
                    b.mark_bench_switch(unit, &[BOND.into()]);
                }
            });
    });
    h.on_effect_setup.on(0, true, |b| {
        if !installed::<Kazimierz>(b) {
            return;
        }
        b.hooks_mut().on_deploy.on(0, false, |b, i, _| {
            let seat = b.field_slot(i);
            if b.actors()[i].is_operator()
                && let Some(k) = b.field_effects_mut(seat).seat_state.get_mut::<Kazimierz>()
            {
                k.deploys += 1;
                refresh(b, seat);
            }
        });
        // Open the bonus damage window
        // before the skill's start actions
        // so an immediately damaging skill
        // benefits from its own activation.
        b.hooks_mut().on_skill_open.on(1000, false, |b, unit, skill| {
            if skill.kind == simcore_model::unit_content::SkillKind::Passive {
                return;
            }
            let now = b.time();
            if let Some((effects, local)) = b.owner_effects_mut(unit)
                && let Some(k) = effects.seat_state.get_mut::<Kazimierz>()
                && k.rider.is_some()
                && k.members.contains(&local)
            {
                k.cast_at.insert(local, now);
            }
        });
        b.hooks_mut().on_damage_output.from_actor(|b, i| b.owner_effects(i).is_some_and(|(effects, local)| {
            effects.seat_state.get::<Kazimierz>().is_some_and(|cfg| cfg.members.contains(&local))
        }), 0, false, legacy_rider);
        b.hooks_mut().on_damage_taken.from_actor(|b, i| b.owner_effects(i).is_some_and(|(effects, local)| {
            effects.seat_state.get::<Kazimierz>().is_some_and(|cfg| cfg.members.contains(&local))
        }), 0, false, add_damage);

    });
    h.on_bond_layer_gain
        .on(-100, false, |b, player, bond, _, _, _, _| {
            if bond == BOND
                && let Some(seat) = b.player_slot(player)
                && let Some(k) = b.field_effects_mut(seat).seat_state.get_mut::<Kazimierz>()
                && !k.pending
            {
                // Refresh in the next timer phase, when the layer count has settled.
                k.pending = true;
                b.after_effect(0., false, move |b| {
                    if let Some(k) = b.field_effects_mut(seat).seat_state.get_mut::<Kazimierz>() {
                        k.pending = false;
                    }
                    refresh(b, seat);
                });
            }
        });
}

fn cavalry_pulse(source: usize, amount: f64) -> DamageEvent {
    DamageEvent::classified(
        Some(source),
        DamageType::True,
        amount,
        DamagePath::Melee,
        AttackType::Normal,
    )
}

#[test]
fn cavalry_pulse_classification() {
    let hit = cavalry_pulse(1, 10.);
    assert_eq!(
        (hit.path, hit.attack_type),
        (DamagePath::Melee, AttackType::Normal),
    );
}
