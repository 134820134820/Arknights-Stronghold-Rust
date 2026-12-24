use super::*;
use simcore_engine::engine::{Attr, Battle, Buff, DamageEvent, RadiusOrder};
use simcore_engine::engine::{SpGainOptions, SpSource};
use simcore_model::projectile_flight::flight;

pub(super) const SKILLS: &[&str] = &["skchr_archet_1", "skchr_archet_2", "skchr_archet_3"];

const GROUND: &str = "trait:archet_ground";
const SHIELD: &str = "talent:archet_shield";

#[derive(Debug, Clone, Copy)]
struct Archet {
    pursuit_hits: usize,
    pursuit_scale: f64,
    scatter_count: usize,
    scatter_scale: f64,
    tactics_interval: f64,
    tactics_sp: f64,
    shield_sp: f64,
    fly_scale: f64,
    ground_aspd: f64,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    match skill.id.as_str() {
        "skchr_archet_1" => {
            skill.kind = instant_kind(skill.charges);
            skill.attack.enabled = true;
            skill.attack.attack_scale = Some(n(bb, "atk_scale", 1.));
        }
        "skchr_archet_2" => skill.kind = instant_kind(skill.charges),
        _ => {
            attack_bonus(skill, bb);
            skill.attack.enabled = true;
            skill.attack.hits = Some(n(bb, "attack@times", 1.).max(1.) as usize);
            let extend = n(bb, "ability_range_forward_extend", 0.);
            if extend > 0. {
                skill.range_extend = Some(extend.round() as i32);
            }
            let targets = n(bb, "attack@max_target", 1.) as usize;
            if targets > 1 {
                skill.max_targets = Some(targets);
            }
        }
    }
    let talents = &d["namedTalents"];
    unit.install_owned_hooks = Some(install_archet);
    unit.kit_config = Some(std::sync::Arc::new(Archet {
        pursuit_hits: n(bb, "times", 5.).max(1.) as usize,
        pursuit_scale: n(bb, "atk_scale", 1.),
        scatter_count: if skill.id == "skchr_archet_1" {
            (n(bb, "max_target", 4.) as usize).saturating_sub(1)
        } else {
            0
        },
        scatter_scale: n(bb, "atk_scale_2", 1.),
        tactics_interval: n(&talents[0]["bb"], "interval", 2.5),
        tactics_sp: n(&talents[0]["bb"], "sp", 1.),
        shield_sp: n(&talents[1]["bb"], "sp", 0.),
        fly_scale: unit.profile.fly_scale,
        ground_aspd: n(&d["moduleTalents"], "attack_speed", 0.),
    }));
    Ok(())
}

fn tactics(b: &mut Battle, i: usize, sp: f64) {
    let seat = b.actors()[i].field_seat();
    let units = &b.actors()[..=i];
    if units.iter().position(|a| {
        a.field_seat() == seat && a.alive && a.unit_config::<Archet>().is_some()
    }) != Some(i)
    {
        return;
    }
    for j in 0..b.actors().len() {
        let ally = &b.actors()[j];
        if ally.field_seat() == seat
            && ally.alive
            && ally.is_operator()
            && ally.profession() == Some("SNIPER")
            && ally.skill_sp_type() == Some(SpType::Attack)
        {
            b.gain_skill_points(j, sp, SpSource::Talent, SpGainOptions::default());
        }
    }
}

// On arrival the target takes one hit and the rest at a fixed interval, while the arrow at once goes on to the
// next with one hit fewer.
const HIT_INTERVAL: f64 = 0.15;

fn pursuit_hit(b: &mut Battle, source: usize, j: usize, cfg: Archet) {
    let mul = if b.actors()[j].is_flying() { cfg.fly_scale } else { 1. };
    let mut damage = DamageEvent::new(
        Some(source),
        DamageType::Phys,
        b.actors()[source].attack() * cfg.pursuit_scale * mul,
    );
    damage.is_skill = true;
    damage.tags = vec!["skill", "archetPursuit"];
    b.deal_damage(j, damage);
}

fn pursuit(
    b: &mut Battle,
    source: usize,
    from: (f64, f64),
    target: usize,
    hits: usize,
    mut seen: Vec<usize>,
    cfg: Archet,
) {
    let arrow = flight("projectile_chr_archet_s2");
    let speed = if seen.is_empty() { arrow.speed } else { arrow.rebound };
    seen.push(target);
    b.projectile_from(source, from, target, speed, true, move |b, target, x, y| {
        if let Some(j) = target {
            for k in 1..hits {
                b.after_effect(HIT_INTERVAL * k as f64, false, move |b| {
                    if b.actors()[j].alive {
                        pursuit_hit(b, source, j, cfg);
                    }
                });
            }
            pursuit_hit(b, source, j, cfg);
        }
        if hits > 1
            && let Some(&next) = b
                .ordered_overlapping_foes((x, y), 1.5, &seen, RadiusOrder::Body)
                .first()
        {
            pursuit(b, source, (x, y), next, hits - 1, seen.clone(), cfg);
        }
    });
}

fn install_archet(b: &mut Battle, i: usize) {
    let cfg = *b.actors()[i].unit_config::<Archet>().unwrap();
    b.every_owned_effect(i, cfg.tactics_interval, false, move |b| {
        tactics(b, i, cfg.tactics_sp);
        true
    });
    // Register the module's ground attack-speed
    // bonus once, after the talent effects,
    // so the updates run in deployment order.
    if cfg.ground_aspd > 0. {
        b.hold_aura_on(i, Watch::ANYONE, move |b| {
            let a = &b.actors()[i];
            let want = a.alive && !a.hidden && b.range_has(i, true, 1);
            b.hold_stats(i, GROUND, want.then(|| [(Attr::Aspd, cfg.ground_aspd)]));
        });
    }
    let hooks = b.hooks_mut();
    hooks.on_deploy.on_owned(i, 1, false, |b, i, _| {
        if b.hook_owner() == Some(i) {
            let mut shield = Buff::new(SHIELD, Value::Null);
            shield.shield = 1;
            shield.on_injury_remove = Some(|b, j, buff| {
                let unit = &b.actors()[j];
                if unit.alive
                    && buff.shield == 0
                    && let Some(cfg) = unit.unit_config::<Archet>()
                {
                    let sp = cfg.shield_sp;
                    b.gain_skill_points(j, sp, SpSource::Talent, SpGainOptions::default());
                }
            });
            b.actor_mut(i).put(shield);
        }
    });
    // S2 is aimed and fired when its spell lands, not at the cast's start.
    hooks.on_skill_spell.on_owned(i, 0, false, |b, i, sk| {
        if b.hook_owner() != Some(i) || sk.id != "skchr_archet_2" {
            return;
        }
        // The target is picked at the spell; with none in range nothing is fired.
        let Some(&first) = b.current_range_targets(i, true, false, None, 1).first() else {
            b.spell_found_no_target(i);
            return;
        };
        if let Some(cfg) = b.actors()[i].unit_config::<Archet>().copied() {
            pursuit(
                b,
                i,
                b.actors()[i].position(),
                first,
                cfg.pursuit_hits,
                Vec::new(),
                cfg,
            );
        }
    });
    hooks
        .on_attack_landed
        .on_owned(i, 0, false, |b, i, point, impact| {
            if b.hook_owner() != Some(i) || !impact.is_skill() {
                return;
            }
            let Some(cfg) = b.actors()[i].unit_config::<Archet>().copied() else {
                return;
            };
            if cfg.scatter_count == 0 {
                return;
            }
            for j in b
                .ordered_overlapping_foes(point, 1.5, impact.main_target().as_slice(), RadiusOrder::Body)
                .into_iter()
                .take(cfg.scatter_count)
            {
                let profile_mul = if b.actors()[j].is_flying() {
                    cfg.fly_scale
                } else {
                    1.
                };
                let amount = b.actors()[i].attack() * cfg.scatter_scale * profile_mul;
                let mut damage = DamageEvent::new(Some(i), DamageType::Phys, amount);
                damage.is_skill = true;
                damage.tags = vec!["skill", "archetScatter"];
                b.deal_damage(j, damage);
            }
        });
}
