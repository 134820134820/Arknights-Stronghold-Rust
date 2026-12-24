use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, DamageCancellation, DamageEvent, StatusEvent};

const S1: &str = "skchr_acsupo_1";
const S2: &str = "skchr_acsupo_2";
const S3: &str = "skchr_acsupo_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];
const SYNC: &str = "acsupo:t1";

#[derive(Clone, Copy, Debug)]
struct Raidian {
    ally_speed: f64,
    boost: f64,
    phys_cut: f64,
    arts_cut: f64,
    fragile: f64,
    atk_ratio: f64,
    module_sp: f64,
}

#[derive(Debug, Default)]
struct LureOwners(Vec<usize>);

#[derive(Debug)]
struct LureRoll {
    attack: u32,
    miss: bool,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let raw = &d["skill"];
    let bb = &raw["bb"];
    let sync = &d["namedTalents"][0]["bb"];
    let lure = &d["namedTalents"][1]["bb"];
    let own_speed = n(sync, "attack_speed", 0.);
    let boost = n(bb, "talent_scale", 1.);
    match skill.id.as_str() {
        S1 => {
            attack_bonus(skill, bb);
            skill.max_targets = Some(n(bb, "attack@max_target", 2.).max(1.) as usize);
        }
        S2 => {
            bat_layered(
                &d["skill"],
                &mut skill.mods,
                bat_mod(n(bb, "base_attack_time", 0.), unit.stats.bat, false),
            );
            skill.max_targets = Some(n(bb, "attack@max_target", 3.).max(1.) as usize);
            skill.attack.enabled = true;
            skill.attack.hit_status = Some(status(Status::Sluggish, n(bb, "attack@sluggish", 1.1)));
        }
        S3 => {
            push_mod(&mut skill.mods, "atkPct", n(bb, "acsupo_s_3.atk", 0.));
            push_mod(&mut skill.mods, "aspd", own_speed * (boost - 1.));
            skill.range = grid(&raw["rangeGrid"]);
        }
        _ => unreachable!(),
    }
    if own_speed != 0. {
        unit.talents.push(Talent::Permanent {
            key: "talent:acsupo".into(),
            mods: vec![("aspd".into(), own_speed)],
        });
    }
    unit.kit_config = Some(std::sync::Arc::new(Raidian {
        ally_speed: n(sync, "acsupo_t_1[ally].attack_speed", 0.),
        boost,
        phys_cut: n(lure, "damage_hitrate_physical", 0.).abs(),
        arts_cut: n(lure, "damage_hitrate_magical", 0.).abs(),
        fragile: n(bb, "damage_scale", 1.) - 1.,
        atk_ratio: n(bb, "atk", 1.),
        module_sp: n(&d["moduleTalents"], "sp_recovery_per_sec", 0.),
    }));
    unit.install_owned_hooks = Some(install_raidian);
    Ok(())
}

fn s3_active(b: &Battle, i: usize) -> bool {
    let u = &b.actors()[i];
    u.active && u.skill_definition().is_some_and(|s| s.id == S3)
}

fn hold_enemies(b: &mut Battle, i: usize, c: Raidian) {
    let foes = if s3_active(b, i) && !b.actors()[i].is_hidden() {
        b.range_targets_in_index_order(i, false)
    } else {
        Vec::new()
    };
    if c.fragile > 0. {
        b.lease_status_on(&foes, Status::Fragile, i, c.fragile);
    }
    if c.atk_ratio > 0. && c.atk_ratio < 1. {
        let mut effect = StatusEvent::new(Status::Weaken, f64::INFINITY);
        effect.value = Some(1. - c.atk_ratio);
        effect.rank = Some(c.atk_ratio);
        let all = 0..b.actors().len();
        b.lease_status_by(all, Status::Weaken.key(), i, |_, j| foes.contains(&j).then_some(effect));
    }
}

fn hold_allies(b: &mut Battle, i: usize, c: Raidian) {
    let u = &b.actors()[i];
    let (r, col) = u.tile();
    let on = u.is_alive() && !u.is_hidden();
    let speed = c.ally_speed * if s3_active(b, i) { c.boost } else { 1. };
    let all = 0..b.actors().len();
    b.lease_strongest(
        all,
        SYNC,
        i,
        speed,
        |b, j| {
            let a = &b.actors()[j];
            let (ar, ac) = a.tile();
            on && j != i
                && a.is_operator()
                && a.is_alive()
                && !a.is_device()
                && !a.is_isolated()
                && (r - ar).abs() + (col - ac).abs() == 1
        },
        |_, _| json!({"aspd":speed}),
    );
}

fn lure_hit(b: &mut Battle, _: usize, d: &mut DamageEvent) {
    let Some(LureOwners(owners)) = b.content().get::<LureOwners>() else {
        return;
    };
    let Some(i) = d.source else { return };
    let e = &b.actors()[i];
    if !e.is_enemy()
        || !d.is_attack
        || d.cancel
        || !matches!(d.kind, DamageType::Phys | DamageType::Arts)
    {
        return;
    }
    let prev = d.source_attack.and_then(|attack| {
        e.content()
            .get::<LureRoll>()
            .filter(|roll| roll.attack == attack)
    });
    let miss = if let Some(roll) = prev {
        roll.miss
    } else {
        let mut cut: f64 = 0.;
        for &j in owners {
            let unit = &b.actors()[j];
            if let Some(c) = unit.unit_config::<Raidian>()
                && unit.is_alive()
                && !unit.is_hidden()
                && b.can_target_with_profile(j, i)
                && b.body_in_current_range(j, i)
            {
                cut = cut.max(if d.kind == DamageType::Arts {
                    c.arts_cut
                } else {
                    c.phys_cut
                });
            }
        }
        let miss = cut > 0. && b.rng_draw() < cut.min(1.);
        if let Some(attack) = d.source_attack {
            b.actor_mut(i)
                .content_mut()
                .insert(LureRoll { attack, miss });
        }
        miss
    };
    if miss && d.cancel_for(DamageCancellation::Miss) {
        b.stop_propagation();
    }
}

fn install_raidian(b: &mut Battle, i: usize) {
    let u = &b.actors()[i];
    let c = *u.unit_config::<Raidian>().unwrap();
    let has_s3 = u.skill_definition().is_some_and(|s| s.id == S3);
    if c.ally_speed != 0. {
        b.hold_aura_on(i, Watch::ALLIES, move |b| hold_allies(b, i, c));
    }
    if c.phys_cut > 0. || c.arts_cut > 0. {
        if b.content().get::<LureOwners>().is_none() {
            // Registered once, when the first owner is installed, which fixes its place among equal priorities.
            b.hooks_mut().on_damage_hit.on(300, false, lure_hit);
        }
        b.content_mut().get_or_default::<LureOwners>().0.push(i);
    }
    if has_s3 {
        b.hold_aura_on(i, Watch::ANYONE, move |b| hold_enemies(b, i, c));
    }

    super::tier1::sp_time_bonus(b, i, c.module_sp, super::tier1::enemy_in_range);
    if has_s3 {
        b.hooks_mut()
            .on_skill_open
            .on_owned(i, 0, false, |b, i, skill| {
                if b.hook_owner() == Some(i) && skill.id == S3 {
                    let c = *b.actors()[i].unit_config::<Raidian>().unwrap();
                    hold_enemies(b, i, c);
                }
            });
    }
}
