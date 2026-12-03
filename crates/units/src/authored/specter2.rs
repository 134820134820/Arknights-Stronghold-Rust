// server/sim/content/kits/ops/chess_char_5_13-ghost2.js: chess_char_5_13_a.
use super::*;
use simcore_engine::engine::{Battle, Buff, DamageEvent, hooks::Hooks};
use std::rc::Rc;

const S1: &str = "skchr_ghost2_1";
const S2: &str = "skchr_ghost2_2";
const S3: &str = "skchr_ghost2_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

const AROUND: &[[i32; 2]] = &[
    [1, -1],
    [1, 0],
    [1, 1],
    [0, -1],
    [0, 0],
    [0, 1],
    [-1, -1],
    [-1, 0],
    [-1, 1],
];

#[derive(Debug)]
struct Doll {
    rage: bool,
    pressure: Option<Pressure>,
    slow: f64,
    damage: f64,
    team_hp: f64,
    module_hp: f64,
    module_atk: f64,
}

#[derive(Clone, Copy, Debug)]
struct Pressure {
    damage_scale: f64,
    hp_loss: f64,
}

#[derive(Debug)]
struct HeavyTargets(Vec<usize>);

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    k: &mut SkillContent,
) -> Result<(), String> {
    let t = &d["namedTalents"];
    let tb = &d["traitBb"];
    let bb = &d["skill"]["bb"];
    let rage = k.id == S2;
    unit.profile.doll.as_mut().unwrap().no_attack = true;
    attack_bonus(k, bb);
    if rage {
        push_mod(&mut k.mods, "aspd", n(bb, "attack_speed", 0.));
    }
    let pressure = if k.id == S3 {
        push_mod(&mut k.mods, "hpPct", n(bb, "max_hp", 0.));
        let change = n(bb, "base_attack_time", 0.);
        bat_layered(
            &d["skill"],
            &mut k.mods,
            bat_mod(change, unit.stats.bat, false),
        );
        k.attack.enabled = true;
        k.attack.hit_all_blocked = Some(true);
        Some(Pressure {
            damage_scale: n(bb, "attack@atk_scale_ex", 0.),
            hp_loss: n(bb, "attack@hp_ratio", 0.),
        })
    } else {
        None
    };
    unit.kit_config = Some(Rc::new(Doll {
        rage,
        pressure,
        slow: n(&t[0]["bb"], "move_speed", 0.),
        damage: n(&t[0]["bb"], "atk_scale", 0.),
        team_hp: n(&t[1]["bb"], "max_hp", 0.),
        module_hp: n(tb, "max_hp", 0.),
        module_atk: n(tb, "atk", 0.),
    }));
    unit.install_owned_hooks = Some(install_specter);
    Ok(())
}

fn substitute(b: &Battle, i: usize) -> bool {
    b.actors()[i]
        .buffs
        .iter()
        .any(|f| f.key == "trait:substitute")
}

fn fighting(b: &Battle, i: usize) -> bool {
    let a = &b.actors()[i];
    a.alive
        && !a.hidden
        && substitute(b, i)
        && !a.buffs.iter().any(|f| f.key == "trait:dollSwitching")
}

pub(super) fn install(h: &mut Hooks) {
    h.on_skill_end.on(0, false, |b, i, _| {
        if b.actors()[i].unit_config::<Doll>().is_some_and(|c| c.rage) && !substitute(b, i) {
            b.enter_doll(i);
        }
    });
    h.on_skill_open.on(0, false, |b, i, skill| {
        if skill.id != S1 || b.actors()[i].unit_config::<Doll>().is_none() {
            return;
        }
        let target = (0..b.operator_count())
            .filter(|&j| {
                j != i
                    && b.actors()[j].alive
                    && !b.actors()[j].hidden
                    && b.inside_range(i, j, AROUND)
            })
            .min_by(|&a, &z| {
                b.actors()[a]
                    .hp_ratio()
                    .total_cmp(&b.actors()[z].hp_ratio())
            });
        if let Some(j) = target {
            let mine = b.actor_mut(i).effective_hp_ratio();
            let theirs = b.actor_mut(j).effective_hp_ratio();
            let hp = b.actor_mut(i).effective_max_hp();
            b.actor_mut(i).set_current_hp((hp * theirs).clamp(1., hp));
            let hp = b.actor_mut(j).effective_max_hp();
            b.actor_mut(j).set_current_hp((hp * mine).clamp(1., hp));
        }
    });
    // S3 onEachHit: the normal strike lands first, then the saved comparison decides the rider.
    h.on_main_attack_hit.on(0, false, |b, i, target, hit| {
        let a = &b.actors()[i];
        let Some(c) = a.unit_config::<Doll>().and_then(|c| c.pressure) else {
            return;
        };
        if !hit.is_skill() || !b.actors()[target].is_enemy() {
            return;
        }
        let heavy = a
            .content()
            .get::<HeavyTargets>()
            .is_some_and(|s| s.0.contains(&target));
        if heavy {
            if b.actors()[target].alive {
                let mut damage =
                    DamageEvent::new(Some(i), DamageType::Phys, a.attack() * c.damage_scale);
                damage.is_skill = true;
                damage.tags = vec!["skill", "ghost2Weight"];
                b.deal_damage(target, damage);
            }
        } else if a.alive {
            let loss = b.actor_mut(i).effective_max_hp() * c.hp_loss;
            b.lose_hp(i, loss, Some(i), &[]);
        }
    });
    h.install_unit.on(0, false, |b, i| {
        let Some(c) = b.actors()[i].unit_config::<Doll>() else {
            return;
        };
        let (slow, scale, hp, atk) = (c.slow, c.damage, c.module_hp, c.module_atk);
        b.every_owned_effect(i, 0.25, false, move |b| {
            if slow != 0. && fighting(b, i) {
                for j in b.side_units_in_grid(i, Some(AROUND), Some(true), 0, false) {
                    if b.actors()[j].is_flying() {
                        continue;
                    }
                    let mut f = Buff::new(
                        "ghost2:embrace",
                        serde_json::json!({"moveMul":(1.+slow).max(0.)}),
                    );
                    f.left = 0.5;
                    b.actor_mut(j).put(f);
                }
            }
            true
        });
        b.every_owned_effect(i, 1., false, move |b| {
            if scale > 0. && fighting(b, i) {
                for j in b.side_units_in_grid(i, Some(AROUND), Some(true), 0, false) {
                    if b.actors()[j].is_flying() {
                        continue;
                    }
                    let mut event = simcore_engine::engine::DamageEvent::new(
                        Some(i),
                        DamageType::Arts,
                        b.actors()[i].attack() * scale,
                    );
                    event.tags.extend(["talent", "embrace"]);
                    b.deal_damage(j, event);
                }
            }
            true
        });
        for (name, stat, amount) in [
            ("ghost2:moduleY", "hpPct", hp),
            ("ghost2:module", "atkPct", atk),
        ] {
            if amount != 0. {
                b.every_owned_effect(i, 0.2, false, move |b| {
                    if b.actors()[i].alive && !b.actors()[i].hidden && substitute(b, i) {
                        let mut f = Buff::new(name, serde_json::json!({(stat):amount}));
                        f.left = 0.3;
                        b.actor_mut(i).put(f);
                    }
                    true
                });
            }
        }
    });
}

fn install_specter(b: &mut Battle, owner: usize) {
    let c = b.actors()[owner].unit_config::<Doll>().unwrap();
    let (hp, rage, pressure) = (c.team_hp, c.rage, c.pressure.is_some());
    let h = b.hooks_mut();
    if hp != 0. {
        h.on_battle_start.on_owned(owner, 0, false, |b| {
            let i = b.hook_owner().unwrap();
            let hp = b.actors()[i].unit_config::<Doll>().unwrap().team_hp;
            let seat = b.actors()[i].field_seat();
            for j in 0..b.operator_count() {
                if b.actors()[j].field_seat() != seat {
                    continue;
                }
                let a = b.actor_mut(j);
                if matches!(
                    a.character_id(),
                    Some(
                        "char_263_skadi"
                            | "char_143_ghost"
                            | "char_1023_ghost2"
                            | "char_474_glady"
                            | "char_218_cuttle"
                            | "char_4145_ulpia"
                    )
                ) {
                    let mut f = Buff::new("ghost2:abyss", serde_json::json!({"hpPct":hp}));
                    f.persist = true;
                    a.put(f);
                }
            }
        });
    }
    if rage {
        h.on_fatal
            .on_owned(owner, 10, false, |b, i, _, _, prevented| {
                if b.hook_owner() == Some(i) && b.actors()[i].active {
                    *prevented = true;
                }
            });
    }
    if pressure {
        // chess_char_5_13-ghost2.js install: snapshot ratios after target selection, before any hit.
        h.on_before_attack
            .on_owned(owner, -100, false, |b, i, targets, is_skill, _| {
                if !is_skill || b.hook_owner() != Some(i) {
                    return;
                }
                let ratio = b.actor_mut(i).effective_hp_ratio();
                let heavy = targets
                    .iter()
                    .copied()
                    .filter(|&j| b.actor_mut(j).effective_hp_ratio() >= ratio - 1e-9)
                    .collect();
                b.actor_mut(i).content_mut().insert(HeavyTargets(heavy));
            });
    }
}
