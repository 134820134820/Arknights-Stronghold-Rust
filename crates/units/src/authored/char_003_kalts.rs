// 凯尔希 and her Mon3tr.
use super::*;
use serde_json::json;
use simcore_engine::engine::{AttackType, Battle, Buff, DamageEvent, DeathReason, StatusEvent};
use std::rc::Rc;

const MON: &str = "token_10002_kalts_mon3tr";
const BIND: &str = "kalts:binding";
pub(super) const SKILLS: &[&str] = &["skchr_kalts_1", "skchr_kalts_2", "skchr_kalts_3"];
#[derive(Clone, Copy, Debug)]
enum Orders {
    Reinforce { block: f64 },
    Cooperate,
    Meltdown { loss: f64 },
}
#[derive(Clone, Copy, Debug)]
enum Module {
    None,
    LowHp(f64),
    Ground,
    Other,
}
#[derive(Clone, Copy, Debug)]
struct Medic {
    order: Orders,
    module: Module,
    heal: f64,
    near_def: f64,
    near_speed: f64,
    token_def: f64,
    token_atk: f64,
    duration: f64,
}
#[derive(Debug)]
struct Mon {
    value: f64,
    stun: f64,
    half: f64,
    grid: Vec<[i32; 2]>,
    delay: f64,
}
#[derive(Debug, Default)]
struct Flags {
    half: bool,
    no_kill: bool,
}
#[derive(Debug, Default)]
struct Started(f64);

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let t = &d["talents"][0]["bb"];
    let bb = &d["skill"]["bb"];
    let tb = &d["traitBb"];
    let module = if d["moduleActive"] != true {
        Module::None
    } else {
        match d["loadout"]["moduleId"].as_str() {
            Some("uniequip_002_kalts") => Module::LowHp(n(tb, "hp_ratio", 0.5)),
            Some("uniequip_003_kalts") => Module::Ground,
            _ => Module::Other,
        }
    };
    let order = if s.id == SKILLS[0] {
        push_mod(&mut s.mods, "defPct", n(bb, "def", 0.));
        Orders::Reinforce {
            block: n(bb, "prob", 0.),
        }
    } else if s.id == SKILLS[1] {
        push_mod(&mut s.mods, "aspd", n(bb, "attack_speed", 0.));
        Orders::Cooperate
    } else {
        Orders::Meltdown {
            loss: n(bb, "attack@hp_ratio", 0.5),
        }
    };
    u.kit_config = Some(Rc::new(Medic {
        order,
        module,
        heal: n(tb, "heal_scale", 1.),
        near_def: n(t, "def", 0.),
        near_speed: n(t, "attack_speed", 0.),
        token_def: n(bb, "attack@def", 0.),
        token_atk: n(bb, "attack@atk", 0.),
        duration: s.duration,
    }));
    u.board_token = Some(|_, u, d| {
        if u.id != MON {
            return Ok(false);
        }
        mon3tr_kit(u, d);
        Ok(true)
    });
    Ok(())
}

// Mon3tr's own kit.
fn mon3tr_kit(u: &mut UnitContent, d: &Value) {
    let t = d["talents"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|t| t["bb"]["value"].is_number())
        .unwrap_or(&Value::Null);
    let bb = &t["bb"];
    u.initial_token_flags
        .after
        .push(("kalts:mon3tr:abnormal", json!({"noHeal":true})));
    u.install_owned_hooks = Some(install_mon3tr);
    u.kit_config = Some(Rc::new(Mon {
        value: n(bb, "value", 1200.),
        stun: n(bb, "stun", 3.),
        half: n(bb, "hp_ratio", 0.),
        delay: u.stats.respawn_time.max(0.),
        grid: grid(&t["rangeGrid"])
            .filter(|g| !g.is_empty())
            .unwrap_or_else(|| {
                (-1..=1)
                    .rev()
                    .flat_map(|r| (-1..=1).map(move |c| [r, c]))
                    .collect()
            }),
    }));
}
// Mon3tr owns this listener, which is installed along with it.
fn install_mon3tr(b: &mut Battle, m: usize) {
    // Falling to the HP threshold triggers this once, independently of the death blast.
    b.hooks_mut().on_hp_tick(m, |b, m, ratio| {
        let Some(c) = b.actors()[m].unit_config::<Mon>() else {
            return;
        };
        if c.half > 0. && ratio <= c.half + 1e-9 {
            let f = b.actor_mut(m).content_mut().get_or_default::<Flags>();
            if !f.half {
                f.half = true;
                rattle(b, m);
            }
        }
    });
    b.hooks_mut().on_tick.on_owned(m, 0, false, |b, _| {
        let m = b.hook_owner().unwrap();
        if !b.actors()[m].alive || b.actors()[m].unit_config::<Mon>().is_none() {
            return;
        }
        if let Some(o) = b.actors()[m].summon_owner()
            && let Some(c) = b.actors()[o].unit_config::<Medic>().copied()
        {
            token_tick(b, m, o, c)
        }
    });
}
// The Mon3tr pieces owned by `o`.
fn pieces(b: &Battle, o: usize) -> Vec<usize> {
    b.actors()
        .iter()
        .enumerate()
        .filter_map(|(m, a)| {
            (a.summon_owner() == Some(o) && a.unit_config::<Mon>().is_some()).then_some(m)
        })
        .collect()
}
// Hold the buff `key` while `want`, replacing it only when its mods change.
fn hold_buff(b: &mut Battle, i: usize, key: &str, want: bool, mods: Value) {
    let old = b.actors()[i].buffs.iter().find(|v| v.key == key);
    if !want {
        if old.is_some() {
            b.actor_mut(i).remove(key)
        }
    } else if !old.is_some_and(|v| v.mods() == &mods) {
        b.actor_mut(i).put(Buff::new(key, mods))
    }
}
// Enemies are hit in tile order, without a priority sort.
fn rattle(b: &mut Battle, m: usize) {
    let Some(c) = b.actors()[m].unit_config::<Mon>() else {
        return;
    };
    let (value, stun) = (c.value, c.stun);
    // The area is clipped to the map, not to the current field rectangle.
    for e in b.grid_targets_unsorted(m, &c.grid, false) {
        if !b.actors()[e].alive {
            continue;
        }
        let mut hit = DamageEvent::new(Some(m), DamageType::True, value);
        hit.attack_type = AttackType::Splash;
        hit.off_target = true;
        hit.can_dodge = false;
        hit.tags.push("kalts:rattle");
        b.deal_damage(e, hit);
        if stun > 0. && b.actors()[e].alive {
            b.apply_status(Some(m), e, StatusEvent::new(Status::Stun, stun));
        }
    }
}
// Update Mon3tr's five conditional buffs, always in the same order.
fn token_tick(b: &mut Battle, m: usize, o: usize, c: Medic) {
    let near = b.actors()[o].alive && b.in_current_range(o, m);
    let on = b.actors()[o].active;
    hold_buff(b, m, "kalts:mon3tr:defZero", !near, json!({"defMul":0}));
    hold_buff(
        b,
        m,
        "kalts:mon3tr:near",
        near && (c.near_def > 0. || c.near_speed > 0.),
        json!({"aspd":c.near_speed,"defPct":c.near_def}),
    );
    hold_buff(
        b,
        m,
        "kalts:s1:mon3tr",
        on && matches!(c.order, Orders::Reinforce { .. }),
        json!({"defPct":c.token_def}),
    );
    hold_buff(
        b,
        m,
        "kalts:s2:mon3tr",
        on && matches!(c.order, Orders::Cooperate),
        json!({"atkPct":c.token_atk}),
    );
    let s3 = on && matches!(c.order, Orders::Meltdown { .. });
    let elapsed = b.time() - b.actors()[o].content().get::<Started>().map_or(0., |s| s.0);
    let atk = if s3 {
        c.token_atk
            * (1. - (elapsed + 1e-9).floor() / if c.duration > 0. { c.duration } else { 1. })
                .max(0.)
    } else {
        0.
    };
    hold_buff(
        b,
        m,
        "kalts:s3:mon3tr",
        s3,
        json!({"atkPct":atk,"defPct":c.token_def}),
    );
}
// Checked before regular SP regeneration; the binding is lifted while a Mon3tr is alive.
fn binding(b: &mut Battle, o: usize) {
    if !b.actors()[o].alive {
        return;
    }
    if pieces(b, o).iter().any(|&m| b.actors()[m].alive) {
        b.actor_mut(o).remove(BIND);
        return;
    }
    if b.actors()[o].active {
        b.end_skill(o)
    }
    let a = b.actor_mut(o);
    a.clear_skill_points();
    if !a.buffs.iter().any(|v| v.key == BIND) {
        let mut v = Buff::new(BIND, Value::Null);
        v.flags = json!({"noSp":true});
        a.put(v)
    }
}
// Reorder her heal targets before the attack.
fn heal_order(b: &Battle, o: usize, targets: &mut Vec<usize>, c: Medic) {
    let best = (0..b.actors().len())
        .filter(|&j| {
            b.needs_ally_heal(o, j)
                && b.in_current_range(o, j)
                && (j == o
                    || b.actors()[j].summon_owner() == Some(o) && b.actors()[j].key() == MON
                    || matches!(c.module, Module::None)
                        && b.actors()[j].character_id() == Some("char_4179_monstr"))
        })
        .min_by(|&a, &z| {
            b.actors()[a]
                .hp_ratio()
                .total_cmp(&b.actors()[z].hp_ratio())
                .then_with(|| (a != o).cmp(&(z != o)))
                .then_with(|| b.actors()[a].deployment().cmp(&b.actors()[z].deployment()))
        });
    if let Some(j) = best {
        targets.clear();
        targets.push(j)
    }
}
pub(super) fn install(h: &mut Hooks) {
    // install: binding on S2 and S3.
    h.install_unit.on(0, false, |b, o| {
        if b.actors()[o]
            .unit_config::<Medic>()
            .is_some_and(|c| !matches!(c.order, Orders::Reinforce { .. }))
        {
            b.every_owned_effect(o, 0.1, true, move |b| {
                binding(b, o);
                true
            });
        }
    });
    h.on_deploy.on(0, false, |b, i, _| {
        if b.actors()[i].unit_config::<Mon>().is_some() {
            b.actor_mut(i).content_mut().insert(Flags::default());
            if let Some(o) = b.actors()[i].summon_owner() {
                b.actor_mut(i).allow_heal_from(o);
            }
        }
    });
    // talents[0].death withdraws its summons with the owner.
    h.on_death.on(0, false, |b, o| {
        if b.actors()[o].unit_config::<Medic>().is_some() {
            for m in pieces(b, o) {
                b.retreat(m, DeathReason::Retreat, false, false);
            }
        }
    });
    // The death blast and scheduling the return belong to the same listener: damage from the blast
    // resolves before this token becomes available again.
    h.on_death_context.on(-10, false, |b, m, why, _, _| {
        let Some(delay) = b.actors()[m].unit_config::<Mon>().map(|c| c.delay) else {
            return;
        };
        if why == DeathReason::Killed {
            rattle(b, m);
        }
        b.respawn_hand_token_after(m, delay);
    });
    // The first talent selects the preferred injured ally right before the attack.
    h.on_before_attack.on(10, false, |b, o, targets, _, p| {
        if p.damage == DamageType::Heal {
            if let Some(c) = b.actors()[o].unit_config::<Medic>().copied() {
                heal_order(b, o, targets, c);
            }
        }
    });
    // S2 uses normal targeting and hits all blocked enemies.
    h.on_before_attack.on(0, false, |b, m, targets, _, _| {
        if b.actors()[m].unit_config::<Mon>().is_none() {
            return;
        }
        let Some(o) = b.actors()[m].summon_owner() else {
            return;
        };
        if b.actors()[o].active
            && b.actors()[o]
                .unit_config::<Medic>()
                .is_some_and(|c| matches!(c.order, Orders::Cooperate))
        {
            let t = b.targets_filtered(m, false, false, true);
            if !t.is_empty() {
                *targets = t;
            }
        }
    });
    // S3 changes the attack's damage type.
    h.on_damage_hit.on(50, false, |b, _, d| {
        if let Some(m) = d
            .source
            .filter(|&m| d.is_attack && b.actors()[m].unit_config::<Mon>().is_some())
        {
            if let Some(o) = b.actors()[m].summon_owner() {
                if b.actors()[o].active
                    && b.actors()[o]
                        .unit_config::<Medic>()
                        .is_some_and(|c| matches!(c.order, Orders::Meltdown { .. }))
                {
                    d.kind = DamageType::True;
                }
            }
        }
    });
    // A kill by Mon3tr clears the S3 HP penalty.
    h.on_kill_victim.on(0, false, |b, killer, victim| {
        let Some(m) = killer.filter(|_| b.actors()[victim].is_enemy()) else {
            return;
        };
        if b.actors()[m].unit_config::<Mon>().is_some() {
            b.actor_mut(m)
                .content_mut()
                .get_or_default::<Flags>()
                .no_kill = false
        }
    });
    h.on_skill_open.on(0, false, |b, o, _| {
        let Some(c) = b.actors()[o].unit_config::<Medic>().copied() else {
            return;
        };
        match c.order {
            Orders::Reinforce { block } => {
                let mut v = Buff::new("kalts:physicalBlock", Value::Null);
                v.injury.physical_block_probability = block;
                b.actor_mut(o).put(v)
            }
            order => {
                let target = pieces(b, o).into_iter().find(|&m| b.actors()[m].alive);
                let Some(m) = target else {
                    b.end_skill(o);
                    return;
                };
                if matches!(order, Orders::Meltdown { .. }) {
                    b.actor_mut(m)
                        .content_mut()
                        .get_or_default::<Flags>()
                        .no_kill = true;
                    let now = b.time();
                    b.actor_mut(o).content_mut().insert(Started(now));
                }
            }
        }
    });
    // Runs when S1 or S3 ends, before the skill's mods are removed, so it is not on_skill_end.
    // Only S3 running its full duration inflicts the HP loss: when 绑定 ends it there is no live Mon3tr,
    // and when she leaves she is no longer alive.
    h.on_before_skill_cleanup.on(0, false, |b, o| {
        let Some(c) = b.actors()[o].unit_config::<Medic>().copied() else {
            return;
        };
        if matches!(c.order, Orders::Reinforce { .. }) {
            b.actor_mut(o).remove("kalts:physicalBlock");
        }
        if let Orders::Meltdown { loss } = c.order {
            if b.actors()[o].alive {
                for m in pieces(b, o) {
                    let a = &b.actors()[m];
                    if a.alive && a.content().get::<Flags>().is_some_and(|f| f.no_kill) {
                        let hp = a.max_hp() * loss;
                        b.actor_mut(m)
                            .content_mut()
                            .get_or_default::<Flags>()
                            .no_kill = false;
                        b.apply_skipped_loss(m, hp, Some(m), &["kalts:meltdown"]);
                    }
                }
            }
        }
    });
    // The selected module scales healing at output time.
    h.on_heal.on(0, false, |b, o, j, n, opts| {
        let Some(o) = o else { return };
        if opts.regen {
            return;
        }
        let Some(c) = b.actors()[o].unit_config::<Medic>() else {
            return;
        };
        if match c.module {
            Module::LowHp(t) => b.actors()[j].hp_ratio() <= t + 1e-9,
            Module::Ground => b.low_ground(j),
            _ => false,
        } {
            *n *= c.heal;
        }
    });
}
