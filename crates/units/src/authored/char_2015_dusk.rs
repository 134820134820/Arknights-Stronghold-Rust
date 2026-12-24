// 夕 and her summoned 小自在.
use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, SpGainOptions, SpSource};
const DRAGON: &str = "token_10015_dusk_drgn";
const S1: &str = "skchr_dusk_1";
const S2: &str = "skchr_dusk_2";
const S3: &str = "skchr_dusk_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];
#[derive(Clone, Copy, Debug)]
struct Dusk {
    life: f64,
    stack: f64,
    cap: usize,
    cut: f64,
    multiplier: f64,
    third: bool,
    double_spawn: bool,
}
#[derive(Debug, Default)]
struct FirstAttack(bool);
#[derive(Debug)]
struct Dragon {
    life: f64,
    recovery: Option<(f64, f64)>,
}
#[derive(Debug)]
struct Until(f64);
fn dragon(unit: &mut UnitContent, d: &Value) {
    let life = d["talents"]
        .as_array()
        .into_iter()
        .flatten()
        .find_map(|t| num(&t["bb"]["duration"]))
        .unwrap_or(0.);
    let recovery = d["talents"].as_array().into_iter().flatten().find_map(|t| {
        let bb = &t["bb"];
        Some((num(&bb["interval"])?, num(&bb["sp"])?))
    });
    if life > 0. || recovery.is_some() {
        unit.install_owned_hooks = Some(install_dragon);
    }
    unit.kit_config = Some(std::sync::Arc::new(Dragon { life, recovery }));
}
pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    sk: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t = &d["namedTalents"][0]["bb"];
    sk.attack.enabled = true;
    match sk.id.as_str() {
        S1 => {
            sk.kind = SkillKind::Charges;
            sk.attack.attack_scale = Some(n(bb, "atk_scale", 1.));
            // 工笔入化: "溅射范围扩大".
            sk.attack.splash_radius = Some(1.7);
        }
        S2 => {
            // The skill's attack has no projectile and hits every target at release.
            sk.attack.projectile = Some(Projectile::None);
            sk.attack.all_in_range = true;
            sk.attack.splash_radius = Some(0.);
            sk.range = grid(&d["skill"]["rangeGrid"]);
            attack_bonus(sk, bb);
            push_mod(&mut sk.mods, "aspd", n(bb, "attack_speed", 0.));
        }
        S3 => {
            sk.attack.splash_radius = Some(1.7);
            sk.range = grid(&d["skill"]["rangeGrid"]);
            attack_bonus(sk, bb);
            bat_layered(
                &d["skill"],
                &mut sk.mods,
                n(bb, "base_attack_time", 0.) / unit.stats.bat,
            );
        }
        _ => unreachable!(),
    }
    if let Some(g) = grid(&d["moduleRange"]) {
        unit.range = g;
    } else if d["moduleRange"] == true {
        unit.talents.push(Talent::Permanent {
            key: "t5:moduleRange".into(),
            mods: vec![("rangeExtend".into(), 1.)],
        });
    }
    unit.install_owned_hooks = Some(install_dusk);
    unit.kit_config = Some(std::sync::Arc::new(Dusk {
        life: n(&d["namedTalents"][1]["bb"], "attack@tokenduration", 25.),
        stack: n(t, "atk", 0.),
        cap: n(t, "max_stack_cnt", 15.).max(1.) as usize,
        cut: n(bb, "hp_ratio", 0.5),
        multiplier: if sk.id == S2 {
            n(bb, "damage_scale", 1.)
        } else {
            1.
        },
        third: sk.id == S3,
        double_spawn: d["moduleActive"] == true && d["loadout"]["moduleId"] == "uniequip_003_dusk",
    }));
    unit.board_token = Some(|_, u, d| {
        if u.id != DRAGON {
            return Ok(false);
        }
        dragon(u, d);
        Ok(true)
    });
    Ok(())
}
fn expire(b: &mut Battle, i: usize, deployment: u32) {
    let a = &b.actors()[i];
    if !a.alive || a.deployment() != deployment {
        return;
    }
    let left = a.content().get::<Until>().map_or(0., |s| s.0) - b.time();
    if left > 1e-6 {
        b.after_effect(left, false, move |b| expire(b, i, deployment));
    } else {
        b.withdraw_token(i);
    }
}
fn summon(b: &mut Battle, i: usize, p: (i32, i32), life: f64) {
    let until = Until(b.time() + life);
    if let Some(t) = b
        .actors()
        .iter()
        .position(|a| a.alive && a.tile() == p && a.key() == DRAGON && a.summon_owner() == Some(i))
    {
        // A 小自在 already standing on this tile is restored and its time renewed; no second one is placed.
        b.actor_mut(t).set_full();
        b.actor_mut(t).content_mut().insert(until);
    } else if b.free_ground_summon_tile(p) {
        b.spawn_kit_token(i, DRAGON, p, dragon);
    }
}
// Prefer the impact tile, then tiles with enemies, then forward, back, left, right.
fn first_pair(b: &mut Battle, i: usize, (r, col): (i32, i32), life: f64) {
    let (dy, dx) = match b.actors()[i].dir.as_str() {
        "UP" => (1, 0),
        "DOWN" => (-1, 0),
        "LEFT" => (0, -1),
        _ => (0, 1),
    };
    let center = (r, col);
    let mut tiles: Vec<_> = [
        center,
        (r + dy, col + dx),
        (r - dy, col - dx),
        (r + dx, col - dy),
        (r - dx, col + dy),
    ]
    .into_iter()
    .filter(|&p| b.free_ground_summon_tile(p))
    .collect();
    let enemies = b.enemies_on_tiles(
        &tiles,
        simcore_engine::engine::TileCoverage::Occupied,
        false,
    );
    tiles.sort_by_key(|&p| {
        (
            p != center,
            !enemies.iter().any(|&j| b.actors()[j].tile() == p),
        )
    });
    for p in tiles.into_iter().take(2) {
        summon(b, i, p, life);
    }
}

fn install_dragon(b: &mut Battle, i: usize) {
    b.hooks_mut().on_deploy.on_owned(i, 0, false, |b, i, _| {
        if b.hook_owner() == Some(i) {
            let dragon = b.actors()[i].unit_config::<Dragon>().unwrap();
            let (life, recovery) = (dragon.life, dragon.recovery);
            let deployment = b.actors()[i].deployment();
            if life > 0. {
                // Refreshing the lifetime extends it. Recheck this deployment's
                // refreshed deadline without restarting its recovery ticks.
                let until = Until(b.time() + life);
                b.actor_mut(i).content_mut().insert(until);
                b.after_effect(life, false, move |b| expire(b, i, deployment));
            }
            // This module bonus belongs to the summon, not the caster.
            if let Some((interval, sp)) = recovery
                && let Some(host) = b.actors()[i].summon_owner()
            {
                b.every_owned_effect(i, interval, false, move |b| {
                    let token = &b.actors()[i];
                    if !token.is_alive() || token.deployment() != deployment {
                        return false;
                    }
                    if b.actors()[host].is_alive() {
                        b.gain_skill_points(host, sp, SpSource::Talent, SpGainOptions::default());
                    }
                    true
                });
            }
        }
    });
}

fn install_dusk(b: &mut Battle, i: usize) {
    let third = b.actors()[i].unit_config::<Dusk>().unwrap().third;
    let second = b.actors()[i].skill_definition().is_some_and(|k| k.id == S2);
    let h = b.hooks_mut();
    h.on_kill_victim.on_owned(i, 0, false, |b, killer, victim| {
        let Some(j) = killer.filter(|_| b.actors()[victim].is_enemy()) else {
            return;
        };
        let i = b.actors()[j].summon_owner().unwrap_or(j);
        if b.hook_owner() != Some(i) {
            return;
        }
        let a = &b.actors()[i];
        let Some(&c) = a.unit_config::<Dusk>() else {
            return;
        };
        if a.alive {
            let mut buff = Buff::new("dusk:realm", json!({"atkPct":c.stack}));
            buff.stacks = a
                .buffs()
                .iter()
                .find(|x| x.key == buff.key)
                .map_or(1, |x| (x.stacks + 1).min(c.cap));
            b.actor_mut(i).put(buff);
        }
    });
    h.on_deploy.on_owned(i, 0, false, |b, i, _| {
        if b.hook_owner() == Some(i) {
            b.actor_mut(i).content_mut().insert(FirstAttack(false));
        }
    });
    h.on_death.on_owned(i, 0, false, |b, i| {
        if b.hook_owner() == Some(i) {
            for j in 0..b.actors().len() {
                if b.actors()[j].key() == DRAGON && b.actors()[j].summon_owner() == Some(i) {
                    b.withdraw_token(j);
                }
            }
        }
    });
    h.on_attack.on_owned(i, 0, false, |b, i, targets, _, _| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let a = &b.actors()[i];
        let Some(&c) = a.unit_config::<Dusk>() else {
            return;
        };
        let Some(&j) = targets.iter().find(|&&j| b.actors()[j].is_enemy()) else {
            return;
        };
        let first = b.actor_mut(i).content_mut().get_or_default::<FirstAttack>();
        if !first.0 {
            first.0 = true;
            let tile = b.actors()[j].tile();
            if c.double_spawn {
                first_pair(b, i, tile, c.life);
            } else {
                summon(b, i, tile, c.life);
            }
        }
    });
    if second {
        h.on_damage_hit.on_owned(i, 0, false, |b, j, d| {
            let Some(i) = d.source.filter(|&i| b.hook_owner() == Some(i)) else {
                return;
            };
            let a = &b.actors()[i];
            if let Some(c) = a.unit_config::<Dusk>() {
                if a.active
                    && d.kind == DamageType::Arts
                    && b.actors()[j].is_enemy()
                    && b.actors()[j].hp_ratio() < c.cut
                {
                    d.multiplier *= c.multiplier;
                }
            }
        });
    }
    if third {
        // Choose fresh targets for each strike in every attack mode.
        h.on_select_attack_targets
            .on_owned(i, 10, false, |b, i, targets| {
                if b.hook_owner() == Some(i)
                    && b.actors()[i].active
                    && targets
                        .first()
                        .is_some_and(|&j| b.actors()[j].blocker.is_some())
                {
                    if let Some(alt) = b
                        .attack_candidates(i, None)
                        .into_iter()
                        .find(|&j| b.actors()[j].blocker.is_none())
                    {
                        targets.remove(0);
                        targets.retain(|&j| j != alt);
                        targets.insert(0, alt);
                    }
                }
            });
        h.on_attack.on_owned(i, 0, false, |b, i, targets, _, _| {
            if b.hook_owner() == Some(i)
                && b.actors()[i].active
                && let Some(&j) = targets.iter().find(|&&j| b.actors()[j].is_enemy())
            {
                let life = b.actors()[i].unit_config::<Dusk>().unwrap().life;
                summon(b, i, b.actors()[j].tile(), life);
            }
        });
    }
}
