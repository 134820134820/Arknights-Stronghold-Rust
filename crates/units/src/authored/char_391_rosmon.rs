// 迷迭香 and her tactical gear.
use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DamageEvent};
const GEAR: &str = "token_10012_rosmon_shield";
const SQUARE: [[i32; 2]; 9] = [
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
pub(super) const SKILLS: &[&str] = &["skchr_rosmon_1", "skchr_rosmon_2", "skchr_rosmon_3"];
#[derive(Debug, Clone, Copy)]
struct Rosmon {
    mode: u8,
    extra: f64,
    stun: f64,
    prob: f64,
    stable: f64,
    radius: f64,
    shocks: usize,
    bonus: usize,
}
#[derive(Debug, Clone)]
struct Gear {
    life: f64,
    limit: usize,
    def: f64,
    stun: f64,
    grid: Range,
}
fn gear(u: &mut UnitContent, d: &Value) {
    let t = d["talents"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|t| &t["bb"])
        .find(|t| t["duration"].is_number())
        .unwrap_or(&Value::Null);
    u.profile.no_attack = true;
    u.install_owned_hooks = Some(install_gear);
    u.kit_config = Some(std::sync::Arc::new(Gear {
        life: n(t, "duration", 0.),
        limit: n(&d["stats"], "deployLimit", 2.) as usize,
        def: n(t, "def", 0.),
        stun: n(&d["skill"]["bb"], "stun", 0.),
        grid: grid(&d["skill"]["rangeGrid"]).unwrap_or_else(|| SQUARE.to_vec()),
    }));
}
pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let mode =
        skill_index(SKILLS, &s.id).ok_or_else(|| format!("unknown kit skill {}", s.id))? as u8 + 1;
    let t = &d["namedTalents"];
    if mode == 1 {
        s.kind = SkillKind::Instant;
        s.attack.enabled = true;
    } else {
        s.kind = SkillKind::Duration;
        let x = n(bb, "base_attack_time", 0.);
        bat_layered(
            &d["skill"],
            &mut s.mods,
            (if x < 0. && mode == 2 {
                x / u.stats.bat
            } else {
                x
            })
            .max(-0.9),
        );
        s.mods.push(("atkPct".into(), n(bb, "atk", 0.)));
        if mode == 3 {
            s.ally_targets = Some(false);
            s.max_targets = Some(n(bb, "attack@max_target", 2.).max(1.) as usize);
        }
    }
    let pierce = n(&t[0]["bb"], "def_penetrate_fixed", 0.);
    if pierce != 0. {
        u.talents.push(Talent::Permanent {
            key: "rosmon:pierce".into(),
            mods: vec![("defIgnoreFlat".into(), pierce)],
        });
    }
    u.install_owned_hooks = Some(install_rosmon);
    u.kit_config = Some(std::sync::Arc::new(Rosmon {
        mode,
        extra: n(bb, "extra_atk_scale", 1.),
        stun: n(bb, "attack@stun", 0.),
        prob: n(bb, "attack@prob", 0.),
        stable: n(&t[1]["bb"], "atk", 0.),
        radius: u.profile.splash_radius,
        shocks: u.profile.aftershocks.map_or(1, |v| v.count),
        bonus: n(bb, "add_times", 0.) as usize,
    }));
    u.board_token = Some(|_, u, d| {
        if u.id != GEAR {
            return Ok(false);
        }
        gear(u, d);
        Ok(true)
    });
    Ok(())
}
fn install_gear(b: &mut Battle, owner: usize) {
    let v = b.actors()[owner].unit_config::<Gear>().unwrap().def;
    let h = b.hooks_mut();
    h.on_deploy.on_owned(owner, 0, false, |b, i, _| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let c = b.actors()[i].unit_config::<Gear>().unwrap().clone();
        for j in b.side_units_in_grid(i, Some(&c.grid), Some(true), 0, false) {
            if c.stun > 0. {
                b.status(i, j, Status::Stun, c.stun);
            }
        }
        if c.life > 0. {
            b.expire_token_after(i, c.life);
        }
    });
    if v != 0. {
        h.on_tick.on_owned(owner, 0, false, |b, _| {
            let i = b.hook_owner().unwrap();
            let a = &b.actors()[i];
            if !a.alive || !a.is_blocking() {
                return;
            }
            let v = a.unit_config::<Gear>().unwrap().def;
            for j in a.blocked_enemies().to_vec() {
                if b.actors()[j].alive {
                    let mut buff = Buff::new("token:rosmonGear", json!({"defFlat":v}));
                    // A refreshed buff keeps its first source and the longer time.
                    let held = b.actors()[j]
                        .buffs()
                        .iter()
                        .find(|f| f.key == "token:rosmonGear");
                    buff.left = held.map_or(0.2, |f| f.left.max(0.2));
                    buff.source = held.map_or(Some(i), |f| f.source);
                    b.actor_mut(j).put(buff);
                }
            }
        });
    }
}

// one for each source
fn stable_key(i: usize) -> String {
    format!("rosmon:stable:{}", i + 1)
}

fn install_rosmon(b: &mut Battle, owner: usize) {
    b.hooks_mut().on_death.on_owned(owner, 0, false, |b, i| {
        detach_ally_aura(b, i, &stable_key(i));
    });
    let mode = b.actors()[owner].unit_config::<Rosmon>().unwrap().mode;
    let h = b.hooks_mut();
    h.on_damage_taken.on_owned(owner, 0, false, |b, j, e, _| {
        let i = b.hook_owner().unwrap();
        if e.source != Some(i) {
            return;
        }
        let Some(c) = b.actors()[i].unit_config::<Rosmon>().copied() else {
            return;
        };
        if !b.actors()[j].is_enemy() {
            return;
        }
        if c.mode == 1
            && e.is_skill
            && e.is_attack
            && e.normal_or_splash()
            && b.actors()[j].hp() > 0.
        {
            let mut d = DamageEvent::new(Some(i), DamageType::Arts, b.actors()[i].s.atk * c.extra);
            d.is_skill = true;
            d.tags = vec!["skill"];
            b.deal_damage(j, d);
        }
        if b.actors()[i].active
            && c.stun > 0.
            && b.actors()[j].alive
            && (e.is_attack || e.tags.contains(&"aftershock"))
            && b.rng_draw() < c.prob
        {
            b.status(i, j, Status::Stun, c.stun);
        }
    });
    h.on_deploy.on_owned(owner, 0, false, |b, i, _| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let c = *b.actors()[i].unit_config::<Rosmon>().unwrap();
        if c.stable == 0. {
            return;
        }
        b.after_effect(0., false, move |b| {
            if !b.actors()[i].alive {
                return;
            }
            let seat = b.actors()[i].field_seat();
            let casters: Vec<_> = b
                .deployment_members(false)
                .filter(|(_, a)| a.field_seat() == seat && a.profession() == Some("CASTER"))
                .map(|(j, _)| j)
                .collect();
            if !casters.is_empty() {
                let j = casters[(b.rng_draw() * casters.len() as f64) as usize];
                for k in [i, j] {
                    b.apply_strongest(
                        k, &stable_key(i), f64::INFINITY, c.stable, json!({"atkPct":c.stable}), Some(i),
                    );
                }
            }
        });
    });
    if mode == 3 {
        // Select S3 targets
        // anew for each strike.
        h.on_select_attack_targets
            .on_owned(owner, 0, false, |b, i, targets| {
                if b.hook_owner() == Some(i) && b.actors()[i].active {
                    let (priority, max_targets) = super::strike_targeting(b, i);
                    *targets = b
                        .attack_candidates(i, priority)
                        .into_iter()
                        .filter(|&j| b.actors()[j].blocker.is_some())
                        .take(max_targets)
                        .collect();
                }
            });
    }
    h.on_skill_open.on_owned(owner, 0, false, |b, i, _| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let Some(c) = b.actors()[i].unit_config::<Rosmon>().copied() else {
            return;
        };
        if c.mode == 2 {
            b.actor_mut(i)
                .set_aftershock_profile(c.radius.max(1.5), c.shocks + c.bonus);
        } else if c.mode == 3 {
            for _ in 0..2 {
                if let Some(p) = b.preferred_melee_summon_tile(i) {
                    if let Some(new) = b.spawn_kit_token(i, GEAR, p, gear) {
                        let limit = b.actors()[new].unit_config::<Gear>().unwrap().limit;
                        let mut deployed: Vec<_> = b
                            .actors()
                            .iter()
                            .enumerate()
                            .filter(|(_, a)| {
                                a.alive && a.key() == GEAR && a.summon_owner() == Some(i)
                            })
                            .map(|(j, a)| (a.deployment(), j))
                            .collect();
                        deployed.sort_unstable();
                        let excess = deployed.len().saturating_sub(limit);
                        for (_, old) in deployed.into_iter().take(excess) {
                            b.withdraw_token(old);
                        }
                    }
                }
            }
        }
    });
    h.on_before_skill_cleanup.on_owned(owner, 0, false, |b, i| {
        if b.hook_owner() != Some(i) {
            return;
        }
        if let Some(c) = b.actors()[i]
            .unit_config::<Rosmon>()
            .filter(|c| c.mode == 2)
            .copied()
        {
            b.actor_mut(i).set_aftershock_profile(c.radius, c.shocks);
        }
    });
}
