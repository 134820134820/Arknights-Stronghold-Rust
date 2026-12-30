// 令 and her summons.
use super::*;
use serde_json::json;
use simcore_model::projectile_flight::flight;
use simcore_engine::engine::{Battle, Buff, DamageEvent, DeathReason, SpGainOptions, SpSource};

pub(super) const SKILLS: &[&str] = &["skchr_ling_1", "skchr_ling_2", "skchr_ling_3"];
const SOULS: &[&str] = &[
    "token_10020_ling_soul1",
    "token_10020_ling_soul2",
    "token_10020_ling_soul3",
];
const X5: &[[i32; 2]] = &[[1, 0], [0, -1], [0, 0], [0, 1], [-1, 0]];
const ADVANCED: &str = "ling:soul3:advanced";

#[derive(Clone, Copy, Debug)]
struct Ling {
    mode: usize,
    initial: f64,
    charge: f64,
    capacity: f64,
    limit: usize,
    skill_stock: f64,
    attack: f64,
    other_mod: f64,
    targets: usize,
    bind: f64,
    recall_hp: f64,
    pulse: f64,
    scale: f64,
    death_sp: f64,
    death_atk: f64,
    death_stacks: usize,
}

#[derive(Debug)]
struct Soul {
    mode: usize,
    scale: f64,
    bind: f64,
    advanced: Value,
}

#[derive(Debug, Default)]
struct Pulse(Option<f64>);
#[derive(Debug, Default)]
struct AbsorbedOrRecalled(bool);

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let mode = SKILLS
        .iter()
        .position(|&id| id == s.id)
        .ok_or("unsupported Ling skill")?;
    let bb = &d["skill"]["bb"];
    let t = |i| {
        d["baseTalents"]
            .get(i)
            .unwrap_or(&d["namedTalents"][i]["bb"])
    };
    let charge = n(t(0), "cnt", 0.).floor().max(0.);
    let stats = &d["summonDeckStats"][SOULS[mode]];
    let limit = n(stats, "deployLimit", 1.);
    let module = &d["loadout"];
    let initial = if d["moduleActive"] == true
        && (module["diy"]["uniEquipId"] == "uniequip_002_ling"
            || module["moduleId"] == "uniequip_002_ling")
    {
        n(&d["traitBb"], "cnt", 0.).floor().max(0.)
    } else {
        0.
    };
    let targets = n(bb, "value", 2.).floor().max(1.) as usize;
    let attack = n(bb, "atk", 0.);
    let other_key = if mode == 0 { "attack_speed" } else { "def" };
    let other_mod = n(bb, other_key, 0.);
    let scale = n(bb, "atk_scale", 1.);
    if mode == 1 {
        s.kind = instant_kind(s.charges);
        s.max_targets = Some(targets);
        s.attack.enabled = true;
        s.attack.attack_scale = Some(scale);
    } else {
        push_mod(&mut s.mods, "atkPct", attack);
        push_mod(
            &mut s.mods,
            if mode == 0 { "aspd" } else { "defPct" },
            other_mod,
        );
    }
    u.board_token = Some(soul_kit);
    u.kit_config = Some(std::sync::Arc::new(Ling {
        mode,
        initial,
        charge,
        capacity: n(stats, "deckStack", charge).floor().max(0.),
        limit: if limit > 0. {
            limit.ceil() as usize
        } else {
            usize::MAX
        },
        skill_stock: n(bb, "cnt", 1.).floor().max(0.),
        attack,
        other_mod,
        targets,
        scale,
        bind: n(bb, "ling_s2_unmovable.duration", 0.),
        recall_hp: n(bb, "hp_ratio", 0.5),
        pulse: n(bb, "interval", 0.5),
        death_sp: n(t(1), "sp", 0.),
        death_atk: n(t(1), "atk", 0.),
        death_stacks: n(t(1), "max_stack_cnt", 1.).floor().max(1.) as usize,
    }));
    Ok(())
}

fn soul_kit(owner: &UnitContent, u: &mut UnitContent, def: &Value) -> Result<bool, String> {
    let Some(mode) = SOULS.iter().position(|&id| id == u.id) else {
        return Ok(false);
    };
    let c = owner
        .kit_config
        .as_deref()
        .and_then(|c| c.downcast_ref::<Ling>())
        .ok_or("summon missing Ling kit")?;
    let bb = &def["skill"]["bb"];
    let advanced = json!({
        "hpPct":n(bb,"2.max_hp",0.),
        "atkPct":n(bb,"2.atk",0.),
        "defPct":n(bb,"2.def",0.),
        "resMul":1.+n(bb,"2.magic_resistance",0.),
        "batPct":bat_mod(n(bb,"2.base_attack_time",0.),u.stats.bat,false),
        "blockCnt":n(bb,"2.block_cnt",0.),
    });
    u.skill = None;
    if mode == 2 {
        u.profile.hit_all_blocked = true;
    }
    u.initial_token_flags
        .after
        .push(("ling:soul:abnormal", json!({"noHeal":true})));
    u.kit_config = Some(std::sync::Arc::new(Soul {
        mode,
        scale: n(bb, "2.atk_scale", c.scale),
        bind: n(bb, "2.duration", c.bind),
        advanced,
    }));
    Ok(true)
}

fn standing(b: &Battle, i: usize) -> Vec<usize> {
    b.actors()
        .iter()
        .enumerate()
        .filter(|(_, a)| {
            a.alive && !a.hidden && a.summon_owner() == Some(i) && a.unit_config::<Soul>().is_some()
        })
        .map(|(j, _)| j)
        .collect()
}

fn sync(b: &mut Battle, i: usize, j: usize, c: Ling) {
    let (key, attr) = match c.mode {
        0 => ("ling:s1:soul", "aspd"),
        2 => ("ling:s3:soul", "defPct"),
        _ => return,
    };
    if b.actors()[i].active {
        b.actor_mut(j).put(Buff::new(
            key,
            json!({"atkPct":c.attack,(attr):c.other_mod}),
        ));
    } else {
        b.actor_mut(j).remove(key);
    }
}

fn advanced(b: &Battle, j: usize) -> bool {
    b.actors()[j].buffs().iter().any(|f| f.key == ADVANCED)
}

fn evolve(b: &mut Battle, j: usize) {
    let Some(s) = b.actors()[j].unit_config::<Soul>() else {
        return;
    };
    let buff = Buff::new(ADVANCED, s.advanced.clone());
    b.actor_mut(j).put(buff);
    b.actor_mut(j).set_full();
    b.switch_attack_mode(j, 2);
}

fn withdraw(b: &mut Battle, j: usize, counts: bool) {
    b.actor_mut(j)
        .content_mut()
        .insert(AbsorbedOrRecalled(counts));
    b.retreat(j, DeathReason::Retreat, false, false);
}

fn merge(b: &mut Battle, i: usize, j: usize) {
    let mates: Vec<_> = standing(b, i)
        .into_iter()
        .filter(|&t| {
            t != j
                && !advanced(b, t)
                && b.actors()[t]
                    .unit_config::<Soul>()
                    .is_some_and(|s| s.mode == 2)
        })
        .collect();
    if let Some(t) = mates.iter().copied().find(|&t| b.in_current_range(j, t)) {
        evolve(b, t);
        withdraw(b, j, true);
    } else if let Some(t) = mates
        .into_iter()
        .filter(|&t| b.in_current_range(t, j))
        .max_by_key(|&t| b.actors()[t].deployment())
    {
        evolve(b, j);
        withdraw(b, t, true);
    }
}

fn sync_strike(b: &mut Battle, j: usize, n: usize) {
    let a = &b.actors()[j];
    let Some(soul) = a.unit_config::<Soul>() else {
        return;
    };
    let (scale, span, seq) = (soul.scale, soul.bind, a.deployment());
    let mut targets = acquire_candidates(b, j, None);
    targets.truncate(n);
    let locked = b.snapshot_targets(j, &targets);
    b.interrupt_attack(j);
    b.after_effect(0.5, false, move |b| {
        let a = &b.actors()[j];
        if !a.is_alive() || a.deployment() != seq || a.cannot_use_abilities() {
            return;
        }
        let from = a.position();
        let speed = flight("projectile_chr_ling_soul2_2").speed;
        for t in locked.targets {
            let e = t.actor;
            if !b.actors()[e].alive || b.actors()[e].deployment() != t.deployment {
                continue;
            }
            let shot = b.payload(j);
            shot.fly_from(b, from, e, speed, false, move |b, target, _, _| {
                let Some(e) = target else { return };
                if span > 0. {
                    shot.status(b, e, Status::Bind, span);
                }
                let mut hit = shot.hit(
                    b, DamageType::Arts, shot.attack(b) * scale, DamagePath::Ranged, AttackType::Normal,
                );
                hit.is_skill = true;
                hit.tags.extend(["skill", "ling:s2"]);
                b.deal_damage(e, hit);
            });
        }
    });
}

pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, i| {
        let Some(c) = b.actors()[i].unit_config::<Ling>().copied() else {
            return;
        };
        // Each summon has its own tick listener.
        let souls: Vec<usize> = (0..b.actors().len())
            .filter(|&j| {
                let a = &b.actors()[j];
                a.summon_owner() == Some(i) && a.unit_config::<Soul>().is_some()
            })
            .collect();
        for j in souls {
            b.hooks_mut().on_tick.when(j, 0, Watch::ALLIES, move |b, now| soul_tick(b, j, now));
        }
        let limit = c.limit;
        b.set_device_stock(i, c.capacity, c.initial);
        b.set_summon_deploy_limit(i, limit);
        if c.mode == 2 {
            b.set_summon_trigger_areas(i, standing, false, Some(X5));
        }
    });
    h.on_deploy.on(100, false, |b, i, _| {
        if let Some(c) = b.actors()[i].unit_config::<Ling>() {
            b.recharge_devices(i, c.charge);
        }
    });
    h.on_deploy.on(0, false, |b, j, _| {
        let a = &b.actors()[j];
        let Some(mode) = a.unit_config::<Soul>().map(|s| s.mode) else {
            return;
        };
        let Some(i) = a.summon_owner() else { return };
        let Some(c) = b.actors()[i].unit_config::<Ling>().copied() else {
            return;
        };
        b.actor_mut(j).content_mut().insert(Pulse(None));
        sync(b, i, j, c);
        if mode == 2 {
            merge(b, i, j);
        }
    });
    h.on_death.on(50, false, |b, i| {
        if b.actors()[i].unit_config::<Ling>().is_some() {
            for j in standing(b, i) {
                withdraw(b, j, false);
            }
        }
    });
    h.on_death_context.on(-10, false, |b, j, reason, _, _| {
        let a = &b.actors()[j];
        if a.unit_config::<Soul>().is_none() {
            return;
        }
        let Some(i) = a.summon_owner() else { return };
        let Some(c) = b.actors()[i].unit_config::<Ling>().copied() else {
            return;
        };
        let counts = reason == DeathReason::Killed
            || a.content().get::<AbsorbedOrRecalled>().is_some_and(|s| s.0);
        b.actor_mut(j)
            .content_mut()
            .insert(AbsorbedOrRecalled(false));
        b.wait_for_summon_deck(j, c.limit);
        if counts && b.actors()[i].alive {
            let seq = b.actors()[i].deployment();
            let sp = c.death_sp;
            b.after_effect(0.1, false, move |b| {
                if b.actors()[i].is_alive() && b.actors()[i].deployment() == seq {
                    b.gain_skill_points(i, sp, SpSource::Talent, SpGainOptions::default());
                }
            });
            if c.death_atk != 0. {
                let mut f = b.actors()[i]
                    .buffs()
                    .iter()
                    .find(|f| f.key == "ling:t2")
                    .cloned()
                    .unwrap_or_else(|| {
                        let mut f = Buff::new("ling:t2", json!({"atkPct":c.death_atk}));
                        f.stacks = 0;
                        f
                    });
                f.stacks = (f.stacks + 1).min(c.death_stacks);
                b.actor_mut(i).put(f);
            }
        }
    });
    h.on_damage_hit.from_kit::<Soul>(50, false, |b, _, hit| {
        let Some(j) = hit.source else { return };
        let a = &b.actors()[j];
        if a.unit_config::<Soul>().is_none() || !hit.is_attack() || hit.kind == DamageType::Element {
            return;
        }
        if advanced(b, j)
            || a.summon_owner().is_some_and(|i| {
                let o = &b.actors()[i];
                o.active && o.unit_config::<Ling>().is_some_and(|c| c.mode == 0)
            })
        {
            hit.kind = DamageType::Arts;
        }
    });
    h.on_skill_open.on(0, false, |b, i, _| {
        let Some(c) = b.actors()[i].unit_config::<Ling>().copied() else {
            return;
        };
        if c.mode == 0 {
            b.recharge_devices(i, c.skill_stock);
        }
        if c.mode == 1 {
            for j in standing(b, i) {
                sync_strike(b, j, c.targets);
            }
            // S2 recalls the summons below `recall_hp` after 1.2 s.
            b.after_effect(1.2, false, move |b| {
                if !b.actors()[i].alive || b.actors()[i].hidden {
                    return;
                }
                for j in standing(b, i) {
                    if b.actors()[j].hp_ratio() < c.recall_hp - 1e-9 {
                        b.recharge_devices(i, 1.);
                        withdraw(b, j, true);
                    }
                }
            });
        }
    });
    h.on_skill_start.on(0, false, |b, i, _| {
        if let Some(c) = b.actors()[i].unit_config::<Ling>().copied() {
            for j in standing(b, i) {
                sync(b, i, j, c);
            }
        }
    });
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        if let Some(c) = b.actors()[i].unit_config::<Ling>().copied() {
            if c.mode == 2 && b.actors()[i].alive {
                b.recharge_devices(i, c.skill_stock);
            }
        }
    });
    // Update the summons again after the skill has been cleaned up.
    h.on_skill_end.on(0, false, |b, i, _| {
        if let Some(c) = b.actors()[i].unit_config::<Ling>().copied() {
            for j in standing(b, i) {
                sync(b, i, j, c);
            }
        }
    });
    h.on_attack_buffs.on(0, false, |b, i, j, hit| {
        let Some(c) = b.actors()[i].unit_config::<Ling>().copied() else {
            return;
        };
        if c.mode == 1 && hit.is_skill() && c.bind > 0. {
            b.status(i, j, Status::Bind, c.bind);
        }
    });
}

// S3 pulses at a fixed interval, counted from the moment it covers this summon.
/// Returns when its next pulse is due.
fn soul_tick(b: &mut Battle, j: usize, now: f64) -> f64 {
    let a = &b.actors()[j];
    let Some(i) = a.summon_owner() else { return ON_CHANGE };
    let Some(c) = b.actors()[i].unit_config::<Ling>().copied() else {
        return ON_CHANGE;
    };
    let up = a.alive && !a.hidden;
    let want = up && b.actors()[i].active && c.mode == 2 && c.pulse > 0.;
    let at = &mut b.actor_mut(j).content_mut().get_or_default::<Pulse>().0;
    if !want {
        *at = None;
        return ON_CHANGE;
    }
    let t = at.get_or_insert(now + c.pulse);
    if now + 1e-9 < *t {
        return *t;
    }
    *t += c.pulse;
    let next = *t;
    // The x-5 enemies are hit in tile order (no attack-priority sort), skipping the fallen; 令's ATK is
    // read again for each hit.
    for e in b.grid_targets_unsorted(j, X5, true) {
        if !b.actors()[e].alive {
            continue;
        }
        let amount = b.actors()[i].attack() * c.scale;
        let mut hit = DamageEvent::classified(
            Some(i), DamageType::Arts, amount,
            DamagePath::NotApplicable,
            AttackType::Splash,
        );
        hit.off_target = true;
        hit.is_skill = true;
        hit.tags.extend(["skill", "ling:s3"]);
        b.deal_damage(e, hit);
    }
    next
}
