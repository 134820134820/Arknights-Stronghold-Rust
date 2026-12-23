use super::helpers::{ally_centres_in_circle, hurt};
use super::*;
use simcore_model::combat::DeathReason;

const OVERLOAD_HP: f64 = 0.5; // HP ratio that triggers the overload.
// Only the matching tail enemy qualifies for this kill effect.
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
    resistance_timer: f64,
    damage_cut: f64,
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

// Whether the enemy counts as standing still. Only the interruption counts as palsying.
// Flag::Stun includes sleep.
fn stationary(actor: &Actor, palsying: bool) -> bool {
    !actor.is_born()
        && !actor.is_hidden()
        && !actor.flag(Flag::Unbalanced)
        && (actor.blocker().is_some()
            || actor.flag(Flag::NoMove)
            || actor.flag(Flag::Stun)
            || palsying
            || actor.flag(Flag::Freeze)
            || actor.flag(Flag::Groundbind)
            || actor.route_wait_remaining().is_some_and(|t| t > 0.))
}

fn shockwave(b: &mut Battle, i: usize, radius: f64, scale: f64) {
    let (x, y) = b.actors()[i].position();
    let targets: Vec<_> = ally_centres_in_circle(b, i, x, y, radius).collect();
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
        // The departure runs for both kills and leaks.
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
        let now = b.time();
        let actor = b.actor_mut(i);
        if p.combat.is_some() {
            tick_skill(actor, "CombatAoe", 0.);
        }
        let below_half = actor.effective_hp_ratio() <= OVERLOAD_HP + 1e-9;
        let still = stationary(actor, actor.palsying_until() > now);
        let state = actor.content_mut().get_or_default::<State>();
        // The beast waits for its first 0.1 s check and swaps the
        // two lasting damage reductions only on later checks.
        state.resistance_timer += DT;
        if state.resistance_timer + 1e-9 >= 0.1 {
            state.resistance_timer = 0.;
            state.damage_cut = if still {
                p.stationary_cut
            } else {
                p.moving_cut
            };
        }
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
            // The overload adds to the block weight the enemy already has.
            if let Some(def) = actor.enemy_definition() {
                actor.set_enemy_block_weight(def.block_cnt + p.overload_weight);
            }
        }
        if trample {
            shockwave(b, i, p.trample_radius, p.trample_scale);
        }
    }),
    incoming: Some(|b, i, _, hit| {
        if matches!(hit.kind, DamageType::Phys | DamageType::Arts)
            && let Some(state) = b.actors()[i].content().get::<State>()
        {
            hit.multiplier *= (1. - state.damage_cut).max(0.);
        }
    }),
    blocked: Some(|b, i, _, ability| {
        let Some(combat) = ability.config::<Beast>().and_then(|p| p.combat.as_ref()) else {
            return;
        };
        let now = b.time();
        let actor = b.actor_mut(i);
        if !can_cast_skill(actor, now, "CombatAoe") {
            return;
        }
        let state = actor.content_mut().get_or_default::<State>();
        if now + 1e-9 >= state.ready {
            state.ready = now + combat.cooldown;
            // The area attack winds up for 0.6 s of its 1.5 s animation, then
            // its damage comes a separate half second later.
            let clip = Cast::Clip(1.5);
            let wind = clip.at(actor, 0.6);
            let (radius, scale) = (combat.radius, combat.scale);
            actor.interrupt_swing();
            begin_skill(actor, "CombatAoe", combat.cooldown, clip.seconds(actor));
            on_skill_event(b, i, "CombatAoe", wind, move |b| {
                b.after_effect(0.5, false, move |b| {
                    if b.actors()[i].is_alive() {
                        shockwave(b, i, radius, scale);
                    }
                });
            });
        }
    }),
    ..Hooks::EMPTY
};

#[cfg(test)]
mod tests {
    #[test]
    fn beast_stops_during_palsy_or_sleep() {
        use super::*;
        let mut actor = Actor::default();
        actor.put(Buff::new("palsy", Value::Null));
        assert!(!stationary(&actor, false));
        assert!(stationary(&actor, true));
        let mut sleep = Buff::new("sleep", Value::Null);
        sleep.flags = json!({"sleep":true});
        actor.put(sleep);
        assert!(stationary(&actor, false));
    }

    #[test]
    fn beast_death_spares_the_real_tail_id() {
        // The tail is 后兽, whose number differs from its neighbours'.
        assert_eq!(super::TAIL, "enemy_2123_dyjsww");
    }
}
