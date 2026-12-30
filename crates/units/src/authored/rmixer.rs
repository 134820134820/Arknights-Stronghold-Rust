use simcore_engine::engine::Cadence;
use super::*;
use serde_json::json;
use simcore_engine::engine::{Actor, Battle, Buff, DamageEvent, Flag};
use simcore_model::math::round_half_even;
use std::cmp::Reverse;

const S1: &str = "skchr_rmixer_1";
const S2: &str = "skchr_rmixer_2";
const S3: &str = "skchr_rmixer_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];
const STACK: &str = "rmixer:t1";
const SHIELD: &str = "rmixer:shield";
const COUNTER: &str = "rmixer:counter";

#[derive(Debug, Clone, Copy)]
struct Mixer {
    reload: usize,
    fatal_cost: usize,
    counter_targets: usize,
    counter_ratio: f64,
    def: f64,
    aspd: f64,
    stack_duration: f64,
    max_stacks: usize,
    shield_ratio: f64,
    shield_interval: f64,
    shield_atk: f64,
    reveal: bool,
    speed_floor: bool,
}

#[derive(Debug)]
struct State {
    last_active_attack: f64,
    shield_lost: f64,
    counter_ready: f64,
    in_counter: bool,
    hit: usize,
    pre_hp: f64,
}

impl Default for State {
    fn default() -> Self {
        Self {
            last_active_attack: f64::NEG_INFINITY,
            shield_lost: f64::NEG_INFINITY,
            counter_ready: f64::NEG_INFINITY,
            in_counter: false,
            hit: 0,
            pre_hp: 1.,
        }
    }
}

fn state(b: &mut Battle, i: usize) -> &mut State {
    b.actor_mut(i).content_mut().get_or_default()
}

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    k: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t0 = &d["talents"][0]["bb"];
    let t1 = &d["talents"][1]["bb"];
    match k.id.as_str() {
        S1 => {
            k.kind = instant_kind(k.charges);
            k.attack.enabled = true;
            k.attack.attack_scale = Some(n(bb, "atk_scale", 1.3));
            k.attack.hits = Some(3);
        }
        S2 | S3 => {
            k.kind = SkillKind::Ammo;
            k.ammo = n(
                bb,
                "attack@trigger_time",
                if k.id == S2 { 42. } else { 30. },
            ) as usize;
            k.ends_on_landing = k.id == S2;
            attack_bonus(k, bb);
            push_mod(&mut k.mods, "defPct", n(bb, "def", 0.));
            if k.id == S3 {
                push_mod(&mut k.mods, "hpPct", n(bb, "max_hp", 0.));
                k.range = grid(&d["skill"]["rangeGrid"]);
                k.no_range_extend = k.range.is_some();
                k.attack.enabled = true;
                k.attack.no_attack = true;
            }
        }
        _ => return Err(format!("unknown kit skill {}", k.id)),
    }
    let range = n(&d["traitBb"], "ability_range_forward_extend", 0.);
    if range > 0. {
        u.talents.push(Talent::Permanent {
            key: "module:range".into(),
            mods: vec![("rangeExtend".into(), range)],
        });
    }
    u.kit_config = Some(std::sync::Arc::new(Mixer {
        reload: if k.id == S1 {
            n(bb, "charge", 1.)
        } else {
            n(bb, "ammo", 0.)
        } as usize,
        fatal_cost: if k.id == S2 {
            n(bb, "ammo_cost", 30.).max(1.) as usize
        } else {
            0
        },
        counter_targets: n(bb, "attack@max_target", 3.).max(1.) as usize,
        counter_ratio: n(bb, "base_attack_time", 0.6),
        def: n(t0, "def", 0.),
        aspd: n(t0, "attack_speed", 0.),
        stack_duration: n(t0, "duration", 10.),
        max_stacks: n(t0, "max_stack_cnt", 3.).max(1.) as usize,
        shield_ratio: n(t1, "shield", 0.15),
        shield_interval: n(t1, "interval", 8.),
        shield_atk: if d["loadout"]["moduleId"] == "uniequip_003_rmixer" {
            n(&d["moduleTalents"], "atk", 0.)
        } else {
            0.
        },
        speed_floor: u.tier == 6 && d["loadout"]["moduleId"] == "uniequip_002_rmixer",
        reveal: d["moduleActive"] == true && d["loadout"]["moduleId"] == "uniequip_002_rmixer",
    }));
    u.install_owned_hooks = Some(install_mixer);
    Ok(())
}

fn ammo_ally(b: &Battle, i: usize, j: usize) -> bool {
    let a = &b.actors()[j];
    j != i
        && a.alive
        && a.is_operator()
        && !a.device
        && a.field_seat() == b.actors()[i].field_seat()
        && a.nation() == Some("laterano")
        && a.ammo_skill_running()
}

fn reload_nearest_deployment(b: &mut Battle, i: usize, rounds: usize) {
    let (x, y) = b.actors()[i].position();
    let ally = (0..b.actors().len())
        .filter(|&j| {
            let a = &b.actors()[j];
            let (dx, dy) = (a.x - x, a.y - y);
            !a.hidden && ammo_ally(b, i, j) && dx * dx + dy * dy <= 2.25 + 1e-9
        })
        .min_by_key(|&j| (b.actors()[j].refillable_ammo() == 0, Reverse(b.actors()[j].deployment()), j));
    if let Some(j) = ally {
        b.actor_mut(j).refill_ammo(rounds);
    }
}

fn observe_counter(b: &mut Battle, i: usize, _: &Buff, hit: &DamageEvent, _: f64, _: bool) {
    let a = &b.actors()[i];
    let Some(c) = a.unit_config::<Mixer>().copied() else {
        return;
    };
    let now = b.time();
    if !a.alive
        || a.hidden
        || a.flag(Flag::Stun)
        || a.flag(Flag::Disarm)
        || !a.ammo_skill_running()
        || a.skill_rounds() == 0
        || hit.kind == DamageType::Element
        || hit.tags.contains(&"hpLoss")
    {
        return;
    }
    if now < state(b, i).counter_ready - 1e-9 {
        return;
    }
    let mut targets = b.attack_candidates(i, None);
    targets.truncate(c.counter_targets);
    let period = b.actors()[i].interval() * c.counter_ratio;
    state(b, i).counter_ready = now + period;
    if targets.is_empty() {
        // Without a target the volley still spends a round and counts, but leaves the last attack time as it was.
        let last = b.actors()[i].last_attack_time();
        b.actor_mut(i).record_attack(last);
        if let Some(unit) = b.actors()[i].unit_content().cloned() {
            b.spend_skill_ammo(i, 1, unit.skill.as_ref());
        }
    } else {
        state(b, i).in_counter = true;
        b.force_attack(i, Some(&targets), false);
        state(b, i).in_counter = false;
    }
    if b.actors()[i].skill_rounds() == 0 {
        // A counter has no clip and lasts one interval whether or not it found a target; the strike comes on its first frame.
        b.close_after_last_round(i, (round_half_even(period / b.dt()) as u32).saturating_sub(1));
    }
}

fn shield_pulse(b: &mut Battle, i: usize, c: Mixer) {
    let a = &b.actors()[i];
    if !a.alive || a.hidden || a.buffs().iter().any(|v| v.key == SHIELD) {
        return;
    }
    let since = a.deployed_at();
    let shield = a.max_hp() * c.shield_ratio;
    let now = b.time();
    let s = state(b, i);
    if now - since.max(s.last_active_attack).max(s.shield_lost) < c.shield_interval - 1e-9 {
        return;
    }
    let mut buff = Buff::new(SHIELD, Value::Null);
    buff.set_absorption(shield);
    buff.on_injury_remove = Some(|b, i, _| state(b, i).shield_lost = b.time());
    b.actor_mut(i).put(buff);
}

fn install_mixer(b: &mut Battle, i: usize) {
    let c = *b.actors()[i].unit_config::<Mixer>().unwrap();
    let h = b.hooks_mut();
    h.on_damage_applied
        .from_unit(i, 0, false, |b, i, j, _, _, _| {
            let a = &b.actors()[i];
            if !a.alive || !b.actors()[j].is_enemy() {
                return;
            }
            let Some(c) = a.unit_config::<Mixer>() else {
                return;
            };
            let mut buff = a
                .buffs()
                .iter()
                .find(|v| v.key == STACK)
                .cloned()
                .unwrap_or_else(|| {
                    let mut v = Buff::new(STACK, json!({"defFlat": c.def, "aspd": c.aspd}));
                    v.stacks = 0;
                    v
                });
            buff.left = c.stack_duration;
            buff.stacks = (buff.stacks + 1).min(c.max_stacks);
            b.actor_mut(i).put(buff);
        });
    // Trigger the talent when her own attack ends, after the strike.
    h.on_attack_end.on_owned(i, 0, false, |b, i| {
        if b.hook_owner() != Some(i) {
            return;
        }
        if b.actors()[i].unit_config::<Mixer>().is_some() && !state(b, i).in_counter {
            state(b, i).last_active_attack = b.time();
        }
    });
    h.on_deploy.on_owned(i, 0, false, |b, i, _| {
        if b.hook_owner() != Some(i) {
            return;
        }
        if b.actors()[i].unit_config::<Mixer>().is_some() {
            *state(b, i) = State::default();
        }
    });
    b.schedule_periodic(Cadence::delayed(0.1), Some(i), move |b| {
        shield_pulse(b, i, c);
        if c.shield_atk > 0. {
            let a = &b.actors()[i];
            let on = a.alive && a.buffs().iter().any(|v| v.key == SHIELD);
            b.hold_own(i, "rmixer:shieldAtk", on.then(|| json!({"atkPct": c.shield_atk})));
        }
        true
    });
    if c.fatal_cost > 0 {
        let h = b.hooks_mut();
        h.on_damage_hit.to_unit(i, -100, false, |b, i, hit| {
            if b.hook_owner() != Some(i) {
                return;
            }
            if !b.actors()[i]
                .unit_config::<Mixer>()
                .is_some_and(|c| c.fatal_cost > 0)
            {
                return;
            }
            let hp = b.actors()[i].hp();
            let s = state(b, i);
            s.hit += 1;
            s.pre_hp = hp;
            hit.mark::<Mixer>(s.hit);
        });
        h.on_fatal
            .on_owned(i, fatal_order::SKILL, false, |b, i, hit, _, outcome| {
                if b.hook_owner() != Some(i) {
                    return;
                }
                let a: &Actor = &b.actors()[i];
                let Some(c) = a.unit_config::<Mixer>().copied() else {
                    return;
                };
                if !outcome.is_lethal()
                    || c.fatal_cost == 0
                    || !a.ammo_skill_running()
                    || a.spell_pending()
                {
                    return;
                }
                let max = a.max_hp();
                let s = state(b, i);
                let hp = if hit.marked_by::<Mixer>(s.hit) {
                    s.pre_hp.min(max).max(1.)
                } else {
                    1.
                };
                outcome.hold();
                b.actor_mut(i).set_current_hp(hp);
                b.drain_skill_ammo(i, c.fatal_cost);
            });
    }
    if c.speed_floor {
        // A full mark enables a global Laterano aura. Clamp the
        // final attribute so subsequent slows cannot undo the floor.
        let key = format!("rmixer:floor:{i}");
        b.hold_aura_on(i, Watch::ANYONE, move |b| {
            let source = &b.actors()[i];
            let full = source.is_alive()
                && !source.is_hidden()
                && source.buffs().iter().any(|f| f.key == STACK && f.stacks >= c.max_stacks);
            let seat = source.field_seat();
            let all = 0..b.actors().len();
            b.lease_aura(
                all,
                &key,
                None,
                Some(i),
                |b, j| {
                    let ally = &b.actors()[j];
                    full && ally.is_alive()
                        && !ally.is_hidden()
                        && ally.is_operator()
                        && ally.field_seat() == seat
                        && ally.nation() == Some("laterano")
                },
                || {
                    let mut floor = Buff::new(&key, Value::Null);
                    floor.source = Some(i);
                    floor.flags = json!({"baseAspdFloor": true});
                    floor
                },
            );
        });
    }
    if c.reveal {
        // Refresh the module aura every simulation tick.
        super::tier1::reveal_aura(b, i);
    }
    let h = b.hooks_mut();
    h.on_attack_hit.on_owned(i, 0, false, |b, i, _, impact| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let a = &b.actors()[i];
        if impact.is_skill()
            && a.unit_content()
                .and_then(|u| u.skill.as_ref())
                .is_some_and(|k| k.id == S1)
            && let Some(c) = a.unit_config::<Mixer>()
            && c.reload > 0
        {
            reload_nearest_deployment(b, i, c.reload);
        }
    });
    h.on_skill_open.on_owned(i, 0, false, |b, i, k| {
        if b.hook_owner() != Some(i) {
            return;
        }
        if k.id != S3 {
            return;
        }
        let Some(c) = b.actors()[i].unit_config::<Mixer>().copied() else {
            return;
        };
        state(b, i).counter_ready = f64::NEG_INFINITY;
        let mut buff = Buff::new(COUNTER, Value::Null);
        buff.injury.observe = Some(observe_counter);
        b.actor_mut(i).put(buff);
        for j in 0..b.actors().len() {
            if ammo_ally(b, i, j) {
                b.actor_mut(j).refill_ammo(c.reload);
            }
        }
    });
    h.on_before_skill_cleanup.on_owned(i, 0, false, |b, i| {
        if b.hook_owner() != Some(i) {
            return;
        }
        if b.actors()[i].unit_config::<Mixer>().is_some() {
            b.actor_mut(i).remove(COUNTER);
        }
    });
}
