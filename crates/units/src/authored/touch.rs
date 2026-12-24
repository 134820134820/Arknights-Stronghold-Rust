// Touch, the medic who comes with the map or as a 补位 stand-in.
use super::*;
use simcore_engine::engine::{Battle, Flag, HealFilter, SpGainOptions, SpSource};

pub(super) const SKILLS: &[&str] = &["skchr_acmedc_3"];
#[derive(Debug, Clone, Copy)]
struct Touch {
    healing_sp: f64,
    death_sp: f64,
    threshold: f64,
    boost: f64,
    extra: f64,
    module_threshold: f64,
    module_boost: f64,
}

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    attack_bonus(s, bb);
    s.range = grid(&d["skill"]["rangeGrid"]);
    s.trigger_range = s.range.clone();
    // Without the official auto-cast rule in the data, the skill casts when a target is in its range.
    if s.rule != SkillTrigger::Official {
        s.rule = SkillTrigger::ActiveRange;
    }
    s.trigger_heal = Some(true);
    s.max_targets = Some(n(bb, "attack@max_target", 1.).floor() as usize);
    let mut c = Touch {
        healing_sp: 0.,
        death_sp: 0.,
        threshold: n(bb, "hp_ratio", 0.),
        boost: n(bb, "heal_scale", 1.),
        extra: n(bb, "attack@addition_heal_scale", 0.),
        module_threshold: n(&d["traitBb"], "hp_ratio", 0.),
        module_boost: n(&d["traitBb"], "heal_scale", 1.),
    };
    for t in d["talents"].as_array().into_iter().flatten() {
        let text = t["description"].as_str().unwrap_or("");
        if text.contains("治疗") && text.contains("技力") {
            c.healing_sp = n(&t["bb"], "sp", 0.);
        }
        if text.contains("被击倒") {
            c.death_sp = n(&t["bb"], "sp", 0.);
        }
    }
    u.install_owned_hooks = Some(install_touch);
    u.kit_config = Some(std::sync::Arc::new(c));
    Ok(())
}
fn install_touch(b: &mut Battle, unit: usize) {
    let c = *b.actors()[unit].unit_config::<Touch>().unwrap();
    let h = b.hooks_mut();
    if c.healing_sp > 0. {
        h.on_heal
            .on_owned(unit, -200, false, |b, source, j, _, opts| {
                let i = b.hook_owner().unwrap();
                if source == Some(i) && !opts.regen && !b.actors()[j].device {
                    let c = *b.actors()[i].unit_config::<Touch>().unwrap();
                    b.gain_skill_points(
                        j,
                        c.healing_sp,
                        SpSource::Talent,
                        SpGainOptions::default(),
                    );
                }
            });
    }
    if c.death_sp > 0. {
        h.on_death_context
            .on_owned(unit, 0, false, |b, dead, reason, _, dying| {
                use simcore_engine::engine::DeathReason;

                let i = b.hook_owner().unwrap();
                let actor = &b.actors()[i];
                let target = &b.actors()[dead];
                if !(reason == DeathReason::Killed || reason == DeathReason::Retreat && dying)
                    || i == dead
                    || target.is_enemy()
                    || target.device
                    || target.is_summon()
                    || !actor.alive
                    || actor.field_seat() != target.field_seat()
                {
                    return;
                }
                let (r, c) = target.tile();
                if actor.range_keys().contains(&((r * 21 + c) as u16)) {
                    let c = *actor.unit_config::<Touch>().unwrap();
                    b.gain_skill_points(i, c.death_sp, SpSource::Talent, SpGainOptions::default());
                }
            });
    }
    // PHY-X applies to the recipient of each heal, except regeneration.
    if c.module_threshold > 0. && c.module_boost != 1. {
        h.on_heal
            .on_owned(unit, 10, false, |b, source, j, amount, opts| {
                let i = b.hook_owner().unwrap();
                let c = b.actors()[i].unit_config::<Touch>().unwrap();
                if source == Some(i)
                    && !opts.regen
                    && b.actors()[j].hp_ratio() < c.module_threshold - 1e-9
                {
                    *amount *= c.module_boost;
                }
            });
    }
    h.on_heal
        .on_owned(unit, 0, false, |b, source, j, amount, opts| {
            let i = b.hook_owner().unwrap();
            let c = b.actors()[i].unit_config::<Touch>().unwrap();
            if source == Some(i)
                && !opts.regen
                && b.actors()[i].active
                && b.actors()[j].hp_ratio() < c.threshold - 1e-9
            {
                *amount *= c.boost;
            }
        });
    h.on_attack_heal
        .on_owned(unit, 0, false, |b, i, j, _, amount, first| {
            if b.hook_owner() != Some(i) || !first || amount <= 0. || !b.actors()[i].active {
                return;
            }
            let Some(cfg) = b.actors()[i].unit_config::<Touch>().copied() else {
                return;
            };
            if cfg.extra <= 0. {
                return;
            }
            let primary = &b.actors()[j];
            let (r, c) = primary.tile();
            // S3's extra heal: the lowest ally around the patient, the patient included and Touch herself left
            // out.
            let mut best = (j != i).then_some(j);
            for (k, a) in b.actors().iter().enumerate() {
                let (dx, dy) = (a.x - primary.x, a.y - primary.y);
                // The other allies within radius 1 of the healed target.
                if a.is_enemy()
                    || !a.alive
                    || a.hidden
                    || a.device
                    || dx * dx + dy * dy > 1. + 1e-9
                    || k == j
                    || k == i
                {
                    continue;
                }
                if a.is_isolated()
                    || a.flag(Flag::NoHeal)
                    || a.unit_content().is_some_and(|u| u.profile.no_heal)
                {
                    continue;
                }
                let (y, x) = a.tile();
                if (y - r).abs() + (x - c).abs() == 1
                    && best.is_none_or(|best| b.heal_order(HealFilter::HpRatio, k, best).is_lt())
                {
                    best = Some(k);
                }
            }
            if let Some(best) = best {
                b.heal(i, best, amount * cfg.extra, false);
            }
        });
}
