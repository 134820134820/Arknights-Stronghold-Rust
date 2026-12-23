use super::*;
use serde_json::json;
use simcore_engine::engine::{
    AttackPath, AttackType, Battle, Buff, Calculation, DamageEvent, EnemyRelocation, HealOptions,
};
use std::{collections::HashSet, rc::Rc};
const S1: &str = "skchr_yu_1";
const S2: &str = "skchr_yu_2";
const S3: &str = "skchr_yu_3";
const AROUND8: [[i32; 2]; 8] = [
    [1, -1],
    [1, 0],
    [1, 1],
    [0, -1],
    [0, 1],
    [-1, -1],
    [-1, 0],
    [-1, 1],
];
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];
#[derive(Debug, Copy, Clone)]
struct Yu {
    host: Option<f64>,
    protect: f64,
    damage: f64,
    burn: f64,
    interval: f64,
    count: usize,
    heal: f64,
    ep_heal: f64,
    heal_interval: f64,
    wall_burn: f64,
    wall_prob: f64,
    burst: f64,
    s3: bool,
    ep_scale: f64,
    arts_scale: f64,
    arts_count: usize,
}
#[derive(Debug, Default)]
struct Wall {
    vertical: bool,
    line: f64,
    touching: HashSet<u64>,
}
pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    k: &mut SkillContent,
) -> Result<(), String> {
    let s1 = k.id == S1;
    let s3 = k.id == S3;
    let bb = &d["skill"]["bb"];
    let t = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    push_mod(&mut k.mods, "hpPct", n(bb, "max_hp", 0.));
    if s1 {
        k.kind = SkillKind::Duration;
        push_mod(&mut k.mods, "defPct", n(bb, "def", 0.));
        // The taunt is permanent; the counter only works during the skill.
        u.talents.push(Talent::Permanent {
            key: "yu:host".into(),
            mods: vec![("taunt".into(), n(bb, "taunt_level", 1.))],
        });
    } else {
        let third_mod = if s3 {
            ("defPct", "def")
        } else {
            ("blockCnt", "block_cnt")
        };
        push_mod(&mut k.mods, "atkPct", n(bb, "atk", 0.));
        push_mod(&mut k.mods, third_mod.0, n(bb, third_mod.1, 0.));
        k.trigger_allies = false;
        k.ally_targets = Some(false);
        if k.id == S2 {
            k.attack.damage = Some(DamageType::Arts);
            // The burst covers the skill's own range.
            k.trigger_range = grid(&d["skill"]["rangeGrid"]);
        }
    }
    let module = &d["moduleTalents"];
    u.install_owned_hooks = Some(install_yu);
    u.kit_config = Some(Rc::new(Yu {
        host: s1.then(|| n(bb, "ep_damage_ratio", 0.)),
        protect: n(t, "damage_resistance", 0.),
        damage: n(t, "yu_t_1[enemy].atk_scale", 0.),
        burn: n(t, "yu_t_1[enemy].ep_damage_ratio", 0.),
        interval: n(t, "yu_t_1[enemy].interval", 1.).max(0.1),
        count: n(t1, "cnt", 4.) as usize,
        heal: n(t1, "hp_recovery_per_sec_by_max_hp_ratio", 0.),
        ep_heal: n(t1, "ep_heal_ratio", 0.),
        heal_interval: n(t1, "interval", 1.).max(0.1),
        wall_burn: if s3 { n(bb, "ep_damage_ratio", 0.) } else { 0. },
        wall_prob: if s3 { n(bb, "prob", 0.) } else { 0. },
        burst: n(bb, "atk_scale", 1.),
        s3,
        ep_scale: n(&d["traitBb"], "ep_damage_scale", 1.),
        arts_scale: n(module, "damage_scale", 1.),
        arts_count: n(module, "cnt", f64::INFINITY) as usize,
    }));
    Ok(())
}
fn burn(b: &mut Battle, i: usize, j: usize, scale: f64, tags: Vec<&'static str>) {
    let mut d = DamageEvent::new(Some(i), DamageType::Element, b.actors()[i].attack() * scale);
    d.element = Some("burn");
    d.ignore_select = tags.contains(&"counter");
    d.tags = tags;
    b.deal_damage(j, d);
}
// An enemy's hit counts even if it was blocked.
fn observe_host(b: &mut Battle, i: usize, _: &Buff, hit: &DamageEvent, _: f64, _: bool) {
    let Some(source) = hit
        .source
        .filter(|&j| b.actors()[j].is_enemy() && b.actors()[j].alive)
    else {
        return;
    };
    let actor = &b.actors()[i];
    if actor.alive
        && hit.kind != DamageType::Element
        && !hit.tags.contains(&"hpLoss")
        && let Some(scale) = actor.unit_config::<Yu>().and_then(|c| c.host)
    {
        burn(b, i, source, scale, vec!["skill", "counter"]);
    }
}

fn install_yu(b: &mut Battle, i: usize) {
    let c = *b.actors()[i].unit_config::<Yu>().unwrap();
    b.every_owned_effect(i, 0.1, false, move |b| {
        let a = &b.actors()[i];
        if a.alive && !a.hidden && a.is_blocking() && c.protect > 0. {
            let m = 1. - c.protect;
            b.apply_strongest(
                i,
                "protect",
                0.2,
                c.protect,
                json!({"physTakenMul":m,"artsTakenMul":m}),
                Some(i),
            );
        }
        true
    });
    b.every_owned_effect(i, c.interval, false, move |b| {
        let a = &b.actors()[i];
        if a.alive && !a.hidden {
            for j in a.blocked_enemies().to_vec() {
                if !b.actors()[j].alive {
                    continue;
                }
                if c.burn > 0. {
                    burn(b, i, j, c.burn, vec!["talent"]);
                }
                if c.damage > 0. && b.actors()[j].alive {
                    let mut d = DamageEvent::new(
                        Some(i),
                        DamageType::Arts,
                        b.actors()[i].attack() * c.damage,
                    );
                    d.path = Some(AttackPath::Melee);
                    d.attack_type = AttackType::Buff;
                    d.calculation = Calculation::Precomputed;
                    d.tags = vec!["talent", "dot"];
                    b.deal_damage(j, d);
                }
            }
        }
        true
    });
    b.every_owned_effect(i, c.heal_interval, false, move |b| {
        if b.actors()[i].alive && !b.actors()[i].hidden {
            let seat = b.actors()[i].field_seat();
            let mut ops: Vec<_> = b
                .actors()
                .iter()
                .enumerate()
                .filter_map(|(j, a)| {
                    (a.is_operator() && a.alive && a.field_seat() == seat).then_some(j)
                })
                .collect();
            if ops.len() >= c.count {
                // S3's ally aura runs from the spell on.
                if !c.s3 || !b.actors()[i].active || b.actors()[i].spell_pending() {
                    ops = vec![i];
                }
                for j in ops {
                    if c.heal > 0. {
                        b.heal_with_options(
                            i,
                            j,
                            b.actors()[j].max_hp() * c.heal * c.heal_interval,
                            HealOptions::SELF,
                        );
                    }
                    if c.ep_heal > 0. {
                        b.heal_element(
                            j,
                            b.actors()[j].max_hp() * c.ep_heal * c.heal_interval,
                            None,
                        );
                    }
                }
            }
        }
        true
    });
    b.hooks_mut()
        .on_damage_applied
        .on_owned(i, 0, false, |b, j, d, amount, _| {
            let Some(source) = d.source else {
                return;
            };
            if d.kind != DamageType::Arts
                || amount <= 0.
                || b.actors()[source].is_enemy()
                || !b.actors()[j].is_enemy()
                || !b.actors()[j].alive
            {
                return;
            }
            let i = b.hook_owner().unwrap();
            let a = &b.actors()[i];
            let Some(c) = a.unit_config::<Yu>().copied() else {
                return;
            };
            if !a.active || a.spell_pending() || !a.alive || a.hidden || source == i || c.wall_burn <= 0. {
                return;
            }
            let Some(w) = a.content.get::<Wall>() else {
                return;
            };
            let s = &b.actors()[source];
            let t = &b.actors()[j];
            let (from, to) = if w.vertical { (s.x, t.x) } else { (s.y, t.y) };
            if (from - w.line) * (to - w.line) < 0. {
                burn(b, i, j, c.wall_burn, vec!["skill", "firewall"]);
            }
        });
    b.hooks_mut()
        .on_projectile_step
        .on_owned(i, 0, false, |b, p, cancel| {
            if *cancel
                || !p.removable
                || p.speed <= 0.
                || !p.source.is_some_and(|j| b.actors()[j].is_enemy())
            {
                return;
            }
            let [r0, r1, c0, c1] = b.battlefield().rect;
            let i = b.hook_owner().unwrap();
            let a = b.actor_mut(i);
            let Some(c) = a.unit_config::<Yu>().copied() else {
                return;
            };
            if !a.active || a.spell_pending() || !a.alive || a.hidden || c.wall_prob <= 0. {
                return;
            }
            let Some(w) = a.content_mut().get_mut::<Wall>() else {
                return;
            };
            let (axis, lateral, lo, hi) = if w.vertical {
                (p.x, p.y, r0, r1)
            } else {
                (p.y, p.x, c0, c1)
            };
            if lateral < lo as f64 - 0.5
                || lateral > hi as f64 + 0.5
                || (axis - w.line).abs() > 0.15 + 1e-9
            {
                w.touching.remove(&p.id);
                return;
            }
            if w.touching.insert(p.id) && b.rng_draw() < c.wall_prob {
                *cancel = true;
            }
        });
    if c.ep_scale > 1. {
        b.hooks_mut()
            .on_element_hit
            .on_owned(i, 0, false, |b, _, d| {
                let i = b.hook_owner().unwrap();
                let actor = &b.actors()[i];
                if d.source == Some(i)
                    && actor.is_alive()
                    && !actor.is_hidden()
                    && actor.is_blocking()
                {
                    d.multiplier *= actor.unit_config::<Yu>().unwrap().ep_scale;
                }
            });
    }
    if c.arts_scale > 1. {
        b.hooks_mut()
            .on_damage_hit
            .on_owned(i, 0, false, |b, target, d| {
                let (Some(i), Some(source)) = (b.hook_owner(), d.source) else {
                    return;
                };
                let owner = &b.actors()[i];
                let Some(c) = owner.unit_config::<Yu>() else {
                    return;
                };
                let attacker = &b.actors()[source];
                let seat = owner.field_seat();
                // yu's module shares 闲云隐市 with operators on her field only while S3 is active.
                if (source == i
                    || (c.s3
                        && owner.active
                        && !owner.spell_pending()
                        && owner.is_alive()
                        && !owner.is_hidden()
                        && attacker.is_operator()
                        && attacker.field_seat() == seat))
                    && d.kind == DamageType::Arts
                    && b.actors()[target].is_enemy()
                    && b.actors()[target].in_burn_burst()
                    && b.deployment_members(false)
                        .filter(|(_, a)| a.field_seat() == seat)
                        .count()
                        >= c.arts_count
                {
                    d.multiplier *= c.arts_scale;
                }
            });
    }
    let h = b.hooks_mut();
    // S2: when the spell fires, every burst hit resolves first, then each target may be teleported. The targets are
    // chosen just before the spell.
    h.on_skill_spell.on_owned(i, 0, false, |b, i, k| {
        if b.hook_owner() != Some(i) {
            return;
        }
        if k.id != S2 {
            return;
        }
        let Some(c) = b.actors()[i].unit_config::<Yu>().copied() else {
            return;
        };
        let targets = b.grid_targets(i, k.trigger_range.as_deref().unwrap_or(&AROUND8), false);
        let destination = b.actors()[i].tile();
        for &target in &targets {
            let mut hit =
                DamageEvent::new(Some(i), DamageType::Arts, b.actors()[i].attack() * c.burst);
            hit.is_skill = true;
            hit.tags.push("skill");
            b.deal_damage(target, hit);
        }
        // The targets and the destination stay as they were at the spell; survival and teleport immunity are checked
        // now. Only walking enemies that are not under 自缚 and can reach the destination are moved.
        b.after_effect(4. * simcore_engine::engine::DT, false, move |b| {
            for target in targets {
                if b.actors()[target].alive
                    && !b.actors()[target].enemy_immune(simcore_model::combat::StatusImmunity::Teleport)
                {
                    b.relocate_enemy(target, destination, EnemyRelocation::ReachableGround);
                }
            }
        });
    });
    h.on_skill_open.on_owned(i, 0, false, |b, i, k| {
        if b.hook_owner() != Some(i) {
            return;
        }
        if k.id == S1 {
            let mut buff = Buff::new("yu:hostCounter", Value::Null);
            buff.injury.observe = Some(observe_host);
            b.actor_mut(i).put(buff);
        }
    });
    // S3: the wall appears when the spell fires, along the facing fixed when the cast started.
    h.on_skill_spell.on_owned(i, 0, false, |b, i, k| {
        if b.hook_owner() != Some(i) || k.id != S3 {
            return;
        }
        let a = b.actor_mut(i);
        let (r, c) = a.tile();
        let (vertical, line) = match a.dir.as_str() {
            "UP" => (false, r as f64 + 0.5),
            "DOWN" => (false, r as f64 - 0.5),
            "LEFT" => (true, c as f64 - 0.5),
            _ => (true, c as f64 + 0.5),
        };
        a.content_mut().insert(Wall {
            vertical,
            line,
            touching: HashSet::new(),
        });
    });
    h.on_before_skill_cleanup.on_owned(i, 0, false, |b, i| {
        if b.hook_owner() == Some(i)
            && b.actors()[i]
                .unit_config::<Yu>()
                .is_some_and(|c| c.host.is_some())
        {
            b.actor_mut(i).remove("yu:hostCounter");
        }
    });
}
