use super::*;
use serde_json::json;
use simcore_engine::engine::{Actor, Battle, Buff, Flag};
use std::rc::Rc;

pub(super) const SKILLS: &[&str] = &["skchr_taraxa_1", "skchr_taraxa_2"];

#[derive(Clone, Copy, Debug)]
struct Taraxa {
    first: bool,
    bat: f64,
    atk: f64,
    splash_scale: f64,
    splash_count: usize,
    protect: f64,
    block: f64,
}

const S1_BAT: &str = "taraxa:s1:bat";

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let talent = &d["namedTalents"][0]["bb"];
    u.profile.damage = DamageType::Heal;
    skill.kind = SkillKind::Duration;
    skill.attack.heal_scale = Some(n(bb, "attack@heal_scale", 1.));
    u.install_owned_hooks = Some(install_taraxa);
    u.kit_config = Some(Rc::new(Taraxa {
        first: skill.id == SKILLS[0],
        bat: n(bb, "attack@base_attack_time", 0.),
        atk: n(bb, "attack@atk", 0.),
        splash_scale: n(bb, "attack@heal_scale_2", 0.),
        splash_count: n(bb, "attack@splash_num", 0.).floor() as usize,
        protect: n(talent, "damage_resistance", 0.),
        block: n(talent, "block_cnt", 0.),
    }));
    Ok(())
}

fn selectable(ally: &Actor, self_target: bool) -> bool {
    !ally.is_enemy()
        && ally.alive
        && !ally.hidden
        && !ally.is_device()
        && (self_target || !ally.is_isolated())
}

// kits/shared/tier1.js alliesInGridOf: current keys, in ally insertion order.
fn air_allies(b: &Battle, source: usize) -> impl Iterator<Item = usize> + '_ {
    let keys = b.actors()[source].range_keys();
    b.actors().iter().enumerate().filter_map(move |(j, a)| {
        let (r, c) = a.tile();
        (keys.contains(&((r * 21 + c) as u16))
            && selectable(a, j == source)
            && a.flag(Flag::BlockFly))
        .then_some(j)
    })
}

fn splash_heal(b: &mut Battle, i: usize, j: usize, c: Taraxa) {
    if c.splash_scale <= 0. || c.splash_count == 0 {
        return;
    }
    let (r, col) = b.actors()[j].tile();
    let mut nearby: Vec<_> = b
        .actors()
        .iter()
        .enumerate()
        .filter_map(|(k, a)| {
            let (y, x) = a.tile();
            (k != j && (y - r).abs().max((x - col).abs()) <= 1 && selectable(a, k == i))
                .then_some(k)
        })
        .collect();
    nearby.sort_by(|&x, &y| {
        let (a, b) = (&b.actors()[x], &b.actors()[y]);
        a.hp_ratio()
            .total_cmp(&b.hp_ratio())
            .then(a.deployment().cmp(&b.deployment()))
    });
    let amount = b.actors()[i].attack() * c.splash_scale;
    for j in nearby.into_iter().take(c.splash_count) {
        b.heal(i, j, amount, false);
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.on_skill_open.on(0, false, |b, i, _| {
        let Some(c) = b.actors()[i].unit_config::<Taraxa>().copied() else {
            return;
        };
        let mods = if c.first {
            Value::Null
        } else {
            json!({"atkPct": c.atk})
        };
        let mut buff = Buff::new(&format!("skill:{}", i + 1), mods);
        buff.flags = json!({"liftoff": true, "blockFly": true});
        let a = b.actor_mut(i);
        a.put(buff);
        // chess_passive_attributes.tsv 风絮 模式通用能力 (S1 mode) taraxa_s1[atk_time]: BASE_ATTACK_TIME FINAL_SCALER bb
        // attack@base_attack_time, so the base interval is multiplied by it (0.2: x0.2), not replaced by it.
        if c.first && c.bat > 0. {
            a.put(Buff::new(
                S1_BAT,
                json!({"batMul": crate::layers::final_scaler(c.bat)}),
            ));
        }
        b.release_held(i);
    });
    h.on_skill_end.on(0, false, |b, i, _| {
        if b.actors()[i].unit_config::<Taraxa>().is_none() {
            return;
        }
        b.actor_mut(i).remove(S1_BAT);
        b.release_held(i);
    });
    h.on_attack_heal.on(0, false, |b, i, j, _, _, _| {
        let a = &b.actors()[i];
        if let Some(c) = a
            .unit_config::<Taraxa>()
            .copied()
            .filter(|c| !c.first && a.active)
        {
            splash_heal(b, i, j, c);
        }
    });
}

fn install_taraxa(b: &mut Battle, unit: usize) {
    b.hooks_mut()
        .on_before_attack
        .on_owned(unit, 0, false, |b, i, targets, _, _| {
            if b.hook_owner() != Some(i) {
                return;
            }
            let a = &b.actors()[i];
            let Some(c) = a.unit_config::<Taraxa>() else {
                return;
            };
            if !a.active {
                return;
            }
            let first = c.first;
            let injured = b.injured_allies_in_range(i);
            if first {
                targets.clear();
                if !injured.is_empty() {
                    let pick = (b.rng_draw() * injured.len() as f64).floor() as usize;
                    targets.push(injured[pick]);
                }
            } else if let Some(&target) = injured.first() {
                targets.clear();
                targets.push(target);
                if b.actors()[target].flag(Flag::BlockFly)
                    && let Some(&extra) = injured.iter().find(|&&j| j != target)
                {
                    targets.push(extra);
                }
            }
        });
    let i = unit;
    let Some(c) = b.actors()[i].unit_config::<Taraxa>().copied() else {
        return;
    };
    if c.protect <= 0. && c.block <= 0. {
        return;
    }
    b.every_owned_effect(unit, 0.25, false, move |b| {
        if !b.actors()[i].alive || b.actors()[i].hidden {
            return true;
        }
        for j in air_allies(b, i).collect::<Vec<_>>() {
            if c.protect > 0. {
                let m = 1. - c.protect;
                b.apply_strongest(
                    j,
                    "protect",
                    0.5,
                    c.protect,
                    json!({"physTakenMul": m, "artsTakenMul": m}),
                    Some(i),
                );
            }
            if c.block > 0. {
                let mut buff = Buff::new(
                    &format!("taraxa:block:{}", i + 1),
                    json!({"blockCnt": c.block}),
                );
                buff.left = 0.5;
                buff.source = Some(i);
                b.actor_mut(j).put(buff);
            }
        }
        true
    });
}
