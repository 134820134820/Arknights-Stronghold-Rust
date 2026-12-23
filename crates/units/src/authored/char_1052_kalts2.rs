// The operator's kit and that of her anchor summon.
use super::*;
use serde_json::json;
use simcore_engine::engine::{Attr, Battle, Buff, DamageEvent, Flag, HealOptions};
use std::{collections::BTreeSet, rc::Rc};

pub(super) const SKILLS: &[&str] = &["skchr_kalts2_1", "skchr_kalts2_2", "skchr_kalts2_3"];
const ANCHOR: &str = "token_10068_kalts2_mtship";
const MON3TR: &str = "token_10002_kalts_mon3tr";
const T1: &str = "talent:kalts2:t1";
const SHIELD: &str = "talent:kalts2:shield";
const REGEN: &str = "talent:kalts2:regen";
const AURA: &str = "skill:kalts2:blockRadius";
// S1 aura refresh interval in seconds, and S2 burst radius in tiles.
const AURA_INTERVAL: f64 = 0.3;
const BURST_RADIUS: f64 = 1.5;

#[derive(Clone, Debug)]
struct Kaltsit {
    mode: usize,
    regen: f64,
    regen_time: f64,
    rhodes: f64,
    aura: f64,
    damage: f64,
    heal: f64,
    sluggish: f64,
}

#[derive(Default, Debug)]
struct Memory {
    inside: BTreeSet<usize>,
}

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let mode = skill_index(SKILLS, &s.id).ok_or("Kal'tsit skill")?;
    let bb = &d["skill"]["bb"];
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    let mut talent = Vec::new();
    for (key, bb_key) in [
        ("hpPct", "max_hp"),
        ("defPct", "def"),
        ("blockCnt", "block_cnt"),
        ("blockRadiusScale", "block_radius_scale"),
    ] {
        let value = n(t0, bb_key, 0.);
        if value != 0. {
            push_mod(&mut talent, key, value);
        }
    }
    u.talents.push(Talent::Permanent {
        key: T1.into(),
        mods: talent,
    });
    attack_bonus(s, bb);
    match mode {
        0 => push_mod(&mut s.mods, "aspd", n(bb, "attack_speed", 0.)),
        1 => {
            s.kind = SkillKind::Ammo;
            s.finish_ammo_cycle = true;
            s.range = grid(&d["skill"]["rangeGrid"]);
            // Without an official trigger rule in the data, the skill triggers on its own active range.
            if s.rule != SkillTrigger::Official {
                s.rule = SkillTrigger::ActiveRange;
                s.trigger_range = s.range.clone();
            }
            s.trigger_heal = Some(true);
            s.ammo = n(bb, "attack@trigger_time", 10.).floor().max(1.) as usize;
            s.attack.enabled = true;
            s.attack.damage = Some(DamageType::True);
            s.attack.can_hit_fly = Some(true);
            s.attack.hits = Some(0);
        }
        _ => {
            push_mod(
                &mut s.mods,
                "batPct",
                bat_mod(n(bb, "base_attack_time", 0.), u.stats.bat, false),
            );
            s.max_targets = Some(2);
        }
    }

    u.kit_config = Some(Rc::new(Kaltsit {
        mode,
        regen: n(t1, "hp_recovery_per_sec", 0.),
        regen_time: n(t1, "buff_duration", 0.),
        rhodes: n(t1, "rhodes_bonus", 1.),
        aura: n(bb, "attack@block_radius_scale", 0.),
        damage: n(bb, "attack@atk_scale", 1.),
        heal: n(bb, "attack@heal_scale", 1.),
        sluggish: n(bb, "attack@sluggish", 0.),
    }));
    u.board_token = Some(anchor_kit);
    Ok(())
}

fn anchor_kit(_: &UnitContent, u: &mut UnitContent, _: &Value) -> Result<bool, String> {
    if u.id == ANCHOR {
        return Err("battle token flight needs a hidden ally attack-clock pause".into());
    }
    Ok(false)
}

fn memory(b: &mut Battle, i: usize) -> &mut Memory {
    b.actor_mut(i).content_mut().get_or_default::<Memory>()
}

fn other_operators(b: &Battle, i: usize) -> impl Iterator<Item = usize> + '_ {
    b.actors()
        .iter()
        .enumerate()
        .filter_map(move |(j, a)| (j != i && a.is_operator() && a.alive && !a.hidden).then_some(j))
}

fn enter_t2(b: &mut Battle, i: usize, j: usize) {
    let Some(c) = b.actors()[i].unit_config::<Kaltsit>() else {
        return;
    };
    if c.regen_time <= 0. {
        return;
    }
    let target = &b.actors()[j];
    let value = c.regen
        * if target.nation() == Some("rhodes") {
            c.rhodes
        } else {
            1.
        };
    let duration = c.regen_time;
    if !target.buffs().iter().any(|f| f.key == SHIELD) {
        let mut f = Buff::new(SHIELD, Value::Null);
        f.shield = 1;
        f.source = Some(i);
        b.actor_mut(j).put(f);
    }
    if value > 0. {
        b.apply_strongest(j, REGEN, duration, value, json!({"hpRegen":value}), Some(i));
    }
}

fn in_range(b: &Battle, i: usize, j: usize) -> bool {
    let (r, c) = b.actors()[j].tile();
    b.actors()[i]
        .range_keys()
        .contains(&((r * simcore_engine::engine::stage::COLS + c) as u16))
}

fn range_entries(b: &mut Battle, i: usize) {
    if !b.actors()[i].alive {
        return;
    }
    let inside: BTreeSet<_> = other_operators(b, i)
        .filter(|&j| in_range(b, i, j))
        .collect();
    let previous = std::mem::replace(&mut memory(b, i).inside, inside.clone());
    for j in inside.difference(&previous).copied() {
        enter_t2(b, i, j);
    }
}

fn block_aura(b: &mut Battle, i: usize, value: f64) {
    let owner = &b.actors()[i];
    if !owner.alive || !owner.active {
        return;
    }
    let targets: Vec<_> = other_operators(b, i)
        .filter(|&j| b.actors()[j].flag(Flag::Liftoff))
        .collect();
    for j in targets {
        let a = &b.actors()[j];
        let current = a.buffs().iter().find(|f| f.key == AURA);
        let current_value = current.map_or(0., |f| n(f.mods(), "blockRadiusScale", 0.));
        if a.add(Attr::BlockRadiusScale) - current_value >= value - 1e-9
            || current
                .is_some_and(|f| f.source != Some(i) && current_value > value && f.left > 0.05)
        {
            continue;
        }
        let mut f = Buff::new(AURA, json!({"blockRadiusScale":value}));
        f.left = AURA_INTERVAL + 0.1;
        f.source = Some(i);
        b.actor_mut(j).put(f);
    }
}

fn s2_can_attack(b: &mut Battle, i: usize) -> bool {
    if !b.actors()[i].active || !b.attack_range_candidates(i).is_empty() {
        return true;
    }
    // the attack fired at the ally: with a wind-up when its timing is known, else at once (Battle::begin_attack)
    if let Some(j) = b.lowest_hp_ally_in_range(i) {
        b.begin_attack(i, &[j]);
    }
    false
}

fn s2_burst(b: &mut Battle, i: usize, j: usize, attack: Option<u32>) {
    let Some(c) = b.actors()[i].unit_config::<Kaltsit>() else {
        return;
    };
    let point = b.actors()[j].position();
    let on_enemy = b.actors()[j].is_enemy();
    let atk = b.actors()[i].attack();
    let (damage, heal, sluggish) = (atk * c.damage, atk * c.heal, c.sluggish);
    let hurt = move |b: &mut Battle| {
        for j in b.foes_overlapping_circle(point, BURST_RADIUS) {
            if !b.actors()[j].alive {
                continue;
            }
            let mut d = DamageEvent::new(Some(i), DamageType::True, damage);
            d.is_attack = true;
            d.is_skill = true;
            d.source_attack = attack;
            d.tags.push("kalts2:s2");
            b.deal_damage(j, d);
            if on_enemy && sluggish > 0. && b.actors()[j].alive {
                b.status(i, j, Status::Sluggish, sluggish);
            }
        }
    };
    let mend = move |b: &mut Battle| {
        let opts = HealOptions {
            ignore_heal_free: true,
            self_heal: false,
            ..HealOptions::SELF
        };
        // Allies whose body overlaps the burst circle.
        let allies: Vec<usize> = (0..b.actors().len())
            .filter(|&j| {
                let a = &b.actors()[j];
                a.alive
                    && !a.hidden
                    && !a.is_enemy()
                    && !a.is_device()
                    && a.overlaps_circle(point.0, point.1, BURST_RADIUS)
                    && (j == i || !a.is_isolated())
            })
            .collect();
        for j in allies {
            b.heal_with_options(i, j, heal, opts);
        }
    };
    // The second effect follows the first at the same impact point, even on the final shot.
    let gap = 13. * simcore_engine::engine::DT;
    let deployment = b.actors()[i].deployment();
    if on_enemy {
        hurt(b);
    } else {
        mend(b);
    }
    // Both sub-projectiles stop when their source becomes invalid. Ending
    // the skill alone does not invalidate the original deployment.
    b.after_effect(gap, !on_enemy, move |b| {
        let a = &b.actors()[i];
        if !a.alive || a.deployment() != deployment {
            return;
        }
        if on_enemy {
            mend(b);
        } else {
            hurt(b);
        }
    });
}

fn t1_flags(b: &mut Battle, i: usize) {
    if let Some(mut t) = b.actors()[i].buffs().iter().find(|f| f.key == T1).cloned() {
        t.flags = json!({"liftoff":true,"blockFly":true});
        b.actor_mut(i).put(t);
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.on_roster_setup.on(0, false, |b| {
        for i in 0..b.operator_count() {
            t1_flags(b, i);
        }
    });
    h.install_unit.on(0, false, |b, i| {
        let Some(c) = b.actors()[i].unit_config::<Kaltsit>() else {
            return;
        };
        let (mode, aura, entries) = (c.mode, c.aura, c.regen_time > 0.);
        t1_flags(b, i);
        // 医者丰碑 checks her range every tick (not without a `buff_duration`).
        if entries {
            b.hooks_mut().on_tick.on_owned(i, 0, false, |b, _| {
                if let Some(i) = b.hook_owner() {
                    range_entries(b, i);
                }
            });
        }
        if mode == 1 {
            b.set_attack_action(i, s2_can_attack);
        } else if mode == 0 && aura > 0. {
            b.every_owned_effect(i, AURA_INTERVAL, true, move |b| {
                block_aura(b, i, aura);
                true
            });
        }
    });
    h.on_deploy.on(0, false, |b, j, _| {
        if b.actors()[j].unit_config::<Kaltsit>().is_some() {
            memory(b, j).inside.clear();
            for k in 0..b.operator_count() {
                if b.actors()[k].key() == MON3TR && b.actors()[k].is_summon() {
                    b.actor_mut(k).allow_heal_from(j);
                }
            }
        } else if b.actors()[j].key() == MON3TR && b.actors()[j].is_summon() {
            for i in 0..b.operator_count() {
                if b.actors()[i].unit_config::<Kaltsit>().is_some() {
                    b.actor_mut(j).allow_heal_from(i);
                }
            }
        }
    });
    h.on_main_attack_hit.on(0, false, |b, i, j, impact| {
        if impact.is_skill()
            && b.actors()[i]
                .unit_config::<Kaltsit>()
                .is_some_and(|c| c.mode == 1)
        {
            s2_burst(b, i, j, impact.source_attack());
        }
    });
}
