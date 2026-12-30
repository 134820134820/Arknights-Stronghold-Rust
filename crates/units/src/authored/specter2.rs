use simcore_engine::engine::{Cadence, First};
use super::*;
use simcore_engine::engine::{Battle, DamageEvent, HealFilter, hooks::Hooks, Grant};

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
    module_hp: f64,
    module_atk: f64,
}

#[derive(Clone, Copy, Debug)]
struct Pressure {
    damage_scale: f64,
    hp_loss: f64,
}

/// Whether the target being hit has at least her share of life left.
#[derive(Debug)]
struct Heavy(bool);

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
    let team_hp = n(&t[1]["bb"], "max_hp", 0.);
    if team_hp != 0. {
        unit.talents.push(Talent::RosterPermanent {
            key: "ghost2:abyss".into(),
            mods: vec![("hpPct".into(), team_hp)],
            covers: |id, _, _| super::char_263_skadi::ABYSSAL.contains(&id),
            sourced: false,
            at_least: 0,
            adds: false,
        });
    }
    unit.kit_config = Some(std::sync::Arc::new(Doll {
        rage,
        pressure,
        slow: n(&t[0]["bb"], "move_speed", 0.),
        damage: n(&t[0]["bb"], "atk_scale", 0.),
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
        let target = b.ally_indices()
            .filter(|&j| {
                j != i
                    && b.actors()[j].is_operator()
                    && b.actors()[j].alive
                    && !b.actors()[j].hidden
                    && b.inside_range(i, j, AROUND)
            })
            .min_by(|&a, &z| b.heal_order(HealFilter::HpRatio, a, z));
        if let Some(j) = target {
            let mine = b.actor_mut(i).effective_hp_ratio();
            let theirs = b.actor_mut(j).effective_hp_ratio();
            let hp = b.actor_mut(i).effective_max_hp();
            b.actor_mut(i).set_current_hp((hp * theirs).clamp(1., hp));
            let hp = b.actor_mut(j).effective_max_hp();
            b.actor_mut(j).set_current_hp((hp * mine).clamp(1., hp));
        }
    });
    // S3, on each hit: the normal strike lands first, then the saved comparison decides the extra
    // effect.
    h.on_main_attack_hit.on(0, false, |b, i, target, hit| {
        let a = &b.actors()[i];
        let Some(c) = a.unit_config::<Doll>().and_then(|c| c.pressure) else {
            return;
        };
        if !hit.is_skill() || !b.actors()[target].is_enemy() {
            return;
        }
        if a.content().get::<Heavy>().is_some_and(|heavy| heavy.0) {
            if b.actors()[target].alive {
                let mut damage =
                    DamageEvent::classified(
                        Some(i), DamageType::Phys, a.attack() * c.damage_scale,
                        DamagePath::Melee,
                        AttackType::Normal,
                    );
                damage.is_skill = true;
                damage.tags = vec!["skill", "ghost2Weight"];
                b.deal_damage(target, damage);
            }
        } else if a.alive {
            let loss = b.actor_mut(i).effective_max_hp() * c.hp_loss;
            b.apply_skipped_loss(i, loss, Some(i), &[]);
        }
    });
    h.install_unit.on(0, false, |b, i| {
        let Some(c) = b.actors()[i].unit_config::<Doll>() else {
            return;
        };
        let (slow, scale, hp, atk) = (c.slow, c.damage, c.module_hp, c.module_atk);
        if slow != 0. || scale > 0. {
            let key = format!("ghost2:embrace:{}", i + 1);
            b.hold_timed_aura(i, Watch::ANYONE, move |b, _| {
                let area = if fighting(b, i) {
                    b.side_units_in_grid(i, Some(AROUND), Some(true), 0, false)
                } else {
                    Vec::new()
                };
                let foes = b.aura_members(
                    i,
                    "ghost2:embrace",
                    |_, j| area.contains(&j),
                    |b, j| !b.actors()[j].is_target_free() && !b.actors()[j].is_flying(),
                );
                if slow != 0. {
                    b.lease_on(&foes, &key, i, Grant::unranked(slow), || {
                        serde_json::json!({"moveMul":(1.+slow).max(0.)})
                    });
                }
                let clock = Cadence::new(1., First::After(0.9));
                for j in b.pulse_targets(i, "ghost2:stand", b.time(), &foes, clock) {
                    if scale <= 0. || !b.actors()[j].alive || b.actors()[j].is_flying() {
                        continue;
                    }
                    let mut event = simcore_engine::engine::DamageEvent::classified(
                        Some(i),
                        DamageType::Arts,
                        b.actors()[i].attack() * scale,
                        DamagePath::NotApplicable,
                        AttackType::Buff,
                    );
                    event.tags.extend(["talent", "embrace"]);
                    b.deal_damage(j, event);
                }
                b.next_pulse(i, "ghost2:stand")
            });
        }
        for (name, stat, amount) in [
            ("ghost2:moduleY", "hpPct", hp),
            ("ghost2:module", "atkPct", atk),
        ] {
            if amount != 0. {
                b.hold_aura_on(i, Watch::ANYONE, move |b| {
                    let on = b.actors()[i].alive && !b.actors()[i].hidden && substitute(b, i);
                    b.hold_own(i, name, on.then(|| serde_json::json!({(stat):amount})));
                });
            }
        }
    });
}

fn install_specter(b: &mut Battle, owner: usize) {
    let c = b.actors()[owner].unit_config::<Doll>().unwrap();
    let (rage, pressure) = (c.rage, c.pressure.is_some());
    let h = b.hooks_mut();
    if rage {
        h.on_fatal
            .on_owned(owner, fatal_order::UNDEADABLE, false, |b, i, _, _, outcome| {
                if b.hook_owner() == Some(i) && b.actors()[i].active {
                    outcome.hold();
                }
            });
    }
    if pressure {
        h.on_damage_hit.from_unit(owner, 0, false, |b, i, j, hit| {
            if !hit.is_attack() || !hit.is_skill || !b.actors()[j].is_enemy() {
                return;
            }
            let ratio = b.actor_mut(i).effective_hp_ratio();
            let heavy = b.actor_mut(j).effective_hp_ratio() >= ratio - 1e-9;
            b.actor_mut(i).content_mut().insert(Heavy(heavy));
        });
    }
}
