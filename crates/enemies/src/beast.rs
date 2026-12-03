use super::helpers::{area_allies, hurt};
use super::*;
use simcore_model::combat::DeathReason;

const BASE_WEIGHT: f64 = 2.;
const OVERLOAD_HP: f64 = 0.5; // kitBeast overload threshold.
const TAIL: &str = "enemy_2123_dyjsww";

#[derive(Debug)]
pub(super) struct Beast {
    resistance: f64,
    stationary_cut: f64,
    moving_cut: f64,
    trample_radius: f64,
    trample_scale: f64,
    trample_interval: f64,
    overload_speed: f64,
    overload_atk: f64,
    overload_weight: f64,
    death_scale: f64,
    combat: Option<Shockwave>,
}

#[derive(Debug)]
struct Shockwave {
    cooldown: f64,
    radius: f64,
    scale: f64,
}

#[derive(Debug, Default)]
struct State {
    overloaded: bool,
    elapsed: f64,
    ready: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Beast {
    let resistance = -input.talent_or("Huge.one_minus_status_resistance", -0.8);
    let combat = input.skill("CombatAoe");
    Beast {
        resistance: if resistance > 0. {
            resistance.min(1.)
        } else {
            0.5
        },
        stationary_cut: input.talent_or(
            "Huge.enemy_dyjsfg_low_damage_resistance.damage_resistance",
            0.35,
        ),
        moving_cut: input.talent_or(
            "Huge.enemy_dyjsfg_high_damage_resistance.damage_resistance",
            0.9,
        ),
        trample_radius: input.talent_or("Trample.range_radius", 1.6),
        trample_scale: input.talent_or("Trample.atk_scale", 1.),
        trample_interval: input.talent_or("Trample.interval", 2.5),
        overload_speed: input.talent_or("Overload.move_speed", 2.),
        overload_atk: input.talent_or("Overload.atk", 0.5),
        overload_weight: input.talent_or("Overload.block_volume", 1.),
        death_scale: input.talent_or("OutOfControll.atk_scale", 2.),
        combat: (!combat.is_null()).then(|| Shockwave {
            cooldown: num(combat, "cooldown", 0.),
            radius: num(&combat["bb"], "range_radius", 1.6),
            scale: num(&combat["bb"], "combat_atk_scale", 2.),
        }),
    }
}

fn shockwave(b: &mut Battle, i: usize, radius: f64, scale: f64) {
    let (x, y) = b.actors()[i].position();
    let targets: Vec<_> = area_allies(b, i, x, y, radius).collect();
    for target in targets {
        hurt(
            b,
            Some(i),
            target,
            b.actors()[i].attack() * scale,
            DamageType::Phys,
        );
    }
}

fn departure(b: &mut Battle, i: usize, _: DeathReason, _: Option<usize>, _: bool) {
    if b.hook_owner() != Some(i) {
        return;
    }
    let Some(p) = b.actors()[i]
        .enemy_ability()
        .and_then(|ability| ability.config::<Beast>())
    else {
        return;
    };
    let scale = p.death_scale;
    for j in 0..b.actors().len() {
        let ally = &b.actors()[j];
        if ally.is_enemy() || ally.is_device() || !ally.is_alive() || ally.is_hidden() {
            continue;
        }
        let mut hit = DamageEvent::new(Some(i), DamageType::Phys, b.actors()[i].attack() * scale);
        hit.can_dodge = false;
        hit.ignore_select = true;
        hit.is_skill = true;
        hit.tags.push("enemyAbility");
        b.deal_damage(j, hit);
    }
    let others: Vec<_> = b
        .actors()
        .iter()
        .enumerate()
        .filter(|&(j, a)| j != i && a.is_enemy() && a.is_alive() && a.key() != TAIL)
        .map(|(j, _)| j)
        .collect();
    for j in others {
        let other = b.actor_mut(j);
        if other.is_alive() {
            other.exclude_from_wave_counts();
            b.kill_wave_actor(j, None);
        }
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    attack_profile: Some(|_, _| EnemyAttackProfile {
        suppress: true,
        ..Default::default()
    }),
    spawn: Some(|b, i, ability| {
        let Some(p) = ability.config::<Beast>() else {
            return;
        };
        let actor = b.actor_mut(i);
        let mut buff = Buff::new("reg:statusRes", json!({"statusResistance":p.resistance}));
        buff.persist = true;
        actor.put(buff);
        actor.set_enemy_block_weight(BASE_WEIGHT);
        // kitBeast.death runs for both kills and leaks.
        b.hooks_mut()
            .on_death_context
            .on_owned(i, 50, false, departure);
        b.schedule_boss_mirror(i, "boss_battle_multi_player");
    }),
    tick_hidden: true,
    tick: Some(|b, i, ability| {
        let Some(p) = ability.config::<Beast>() else {
            return;
        };
        let actor = b.actor_mut(i);
        let below_half = actor.effective_hp_ratio() < OVERLOAD_HP;
        let state = actor.content_mut().get_or_default::<State>();
        let overload = below_half && !state.overloaded;
        state.overloaded |= overload;
        state.elapsed += DT;
        let trample = state.elapsed + 1e-9 >= p.trample_interval;
        if trample {
            state.elapsed = 0.;
        }
        if overload {
            let mut buff = Buff::new(
                "reg:overload",
                json!({"moveMul":p.overload_speed,"atkPct":p.overload_atk}),
            );
            buff.persist = true;
            actor.put(buff);
            actor.set_enemy_block_weight(BASE_WEIGHT + p.overload_weight);
        }
        if trample {
            shockwave(b, i, p.trample_radius, p.trample_scale);
        }
    }),
    incoming: Some(|b, i, ability, hit| {
        let Some(p) = ability.config::<Beast>() else {
            return;
        };
        if matches!(hit.kind, DamageType::Phys | DamageType::Arts) {
            let actor = &b.actors()[i];
            let stopped = actor.blocker().is_some()
                || actor.flag(Flag::NoMove)
                || actor
                    .route_wait_remaining()
                    .is_some_and(|seconds| seconds > 0.);
            let cut = if stopped {
                p.stationary_cut
            } else {
                p.moving_cut
            };
            hit.multiplier *= (1. - cut).max(0.);
        }
    }),
    blocked: Some(|b, i, _, ability| {
        let Some(combat) = ability.config::<Beast>().and_then(|p| p.combat.as_ref()) else {
            return;
        };
        let now = b.time();
        let actor = b.actor_mut(i);
        if !actor.can_cast_enemy_skill(now, false) {
            return;
        }
        let state = actor.content_mut().get_or_default::<State>();
        if now + 1e-9 >= state.ready {
            state.ready = now + combat.cooldown;
            shockwave(b, i, combat.radius, combat.scale);
        }
    }),
    ..Hooks::EMPTY
};

#[cfg(test)]
mod tests {
    #[test]
    fn issue_05_l_03_beast_death_spares_the_real_tail_id() {
        // enemy_database has enemy_2123_dyjsww (后兽); 2125 is enemy_2125_dylnpp, no dyjsww.
        assert_eq!(super::TAIL, "enemy_2123_dyjsww");
    }
}
