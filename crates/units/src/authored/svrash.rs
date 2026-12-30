use super::*;
use simcore_engine::engine::{AttackType, Attr, Battle, Buff, DamageEvent};

const S1: &str = "skchr_svrash_1";
const S2: &str = "skchr_svrash_2";
const S3: &str = "skchr_svrash_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

#[derive(Debug)]
struct SilverAsh {
    arts: f64,
    elite_scale: f64,
    skill_scale: f64,
    /// Redeployment time of the allies around him.
    redeploy: f64,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    def: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &def["skill"]["bb"];
    let talent = &def["namedTalents"][0]["bb"];
    match skill.id.as_str() {
        S1 => {
            skill.kind = if skill.charges > 1 {
                SkillKind::Charges
            } else {
                SkillKind::Instant
            };
            skill.attack.enabled = true;
            skill.attack.attack_scale = Some(n(bb, "atk_scale", 2.05));
            skill.attack.ignore_ranged_scale = true;
            skill.attack.ranged_scale_at_launch = true;
        }
        S2 => {
            skill.kind = SkillKind::Toggle;
            skill.attack.can_hit_fly = Some(false);
            skill.attack.ignore_ranged_scale = true;
            skill.attack.ranged_scale_at_launch = true;
            skill.range = grid(&def["skill"]["rangeGrid"]);
            push_mod(&mut skill.mods, "defPct", n(bb, "def", 0.));
            push_mod(
                &mut skill.mods,
                "hpRegenRatio",
                n(bb, "hp_recovery_per_sec_by_max_hp_ratio", 0.),
            );
        }
        S3 => {
            skill.kind = SkillKind::Duration;
            skill.range = grid(&def["skill"]["rangeGrid"]);
            skill.max_targets = Some(n(bb, "attack@max_target", 4.).max(1.) as usize);
            attack_bonus(skill, bb);
            // S3 reduces defense to 30% of its previous value.
            push_mod(
                &mut skill.mods,
                "defMul",
                crate::layers::final_scaler(n(bb, "def", 0.)),
            );
            skill.attack.enabled = true;
            skill.attack.projectile = Some(Projectile::None);
            skill.attack.ignore_ranged_scale = true;
        }
        _ => return Err(format!("unsupported SilverAsh skill {}", skill.id)),
    }
    unit.talents.push(Talent::Permanent {
        key: "svrash:t1".into(),
        mods: vec![("atkPct".into(), n(talent, "atk", 0.1))],
    });
    unit.talents.push(Talent::RosterPermanent {
        key: "svrash:leader".into(),
        covers: |_, _, _| true,
        sourced: false,
        at_least: 0,
        adds: false,
        mods: vec![(
            "redeployMul".into(),
            (1. + n(talent, "respawn_time", -0.1)).max(0.),
        )],
    });
    unit.kit_config = Some(std::sync::Arc::new(SilverAsh {
        arts: n(&def["traitBb"], "atk_scale_m", 0.),
        elite_scale: n(&def["moduleTalents"], "atk_scale", 1.),
        skill_scale: n(bb, "atk_scale", 1.),
        redeploy: (1. + n(&def["moduleTalents"], "respawn_time", 0.)).max(0.),
    }));
    unit.install_owned_hooks = Some(install_silverash);
    Ok(())
}

const REDEPLOY: &str = "svrash:redeploy";

/// Nearby allies retain the redeployment bonus until their next deployment or the source’s departure.
fn redeploy_aura(b: &mut Battle, i: usize, scale: f64) {
    b.hold_aura_on(i, Watch::ANYONE, move |b| {
        let ours = |f: &Buff| f.key == REDEPLOY && f.source == Some(i);
        let up = b.actors()[i].alive && !b.actors()[i].hidden;
        let (row, col) = b.actors()[i].tile();
        for j in b.initial_roster() {
            let a = &b.actors()[j];
            if !up {
                if a.buffs().iter().any(ours) {
                    b.actor_mut(j).remove(REDEPLOY);
                }
                continue;
            }
            let (r, c) = a.tile();
            let near = (r - row).abs().max((c - col).abs()) <= 1;
            if near && a.is_operator() && a.alive && !a.hidden && !a.buffs().iter().any(|f| f.key == REDEPLOY) {
                let mut buff = Buff::stats(REDEPLOY, [(Attr::RedeployMul, scale)]);
                buff.source = Some(i);
                buff.persist = j != i;
                b.actor_mut(j).put(buff);
            }
        }
    });
    b.hooks_mut().on_deploy.on_owned(i, 0, false, |b, j, _| {
        let i = b.hook_owner().unwrap();
        if b.actors()[j].buffs().iter().any(|f| f.key == REDEPLOY && f.source == Some(i)) {
            b.actor_mut(j).remove(REDEPLOY);
        }
    });
}

fn install_silverash(b: &mut Battle, i: usize) {
    // The talent's reveal is refreshed every tick while an enemy is within attack range.
    super::tier1::reveal_aura(b, i);
    let redeploy = b.actors()[i].unit_config::<SilverAsh>().unwrap().redeploy;
    if redeploy != 1. {
        redeploy_aura(b, i, redeploy);
    }
    let cfg = b.actors()[i].unit_config::<SilverAsh>().unwrap();
    if cfg.arts <= 0. {
        return;
    }
    let has_elite_scale = cfg.elite_scale != 1.;
    let hooks = b.hooks_mut();
    if has_elite_scale {
        hooks
            .on_damage_calculate
            .from_unit(i, 0, false, |b, source, target, d| {
                if b.actors()[target].elite_or_boss() {
                    d.amount *= b.actors()[source]
                        .unit_config::<SilverAsh>()
                        .unwrap()
                        .elite_scale;
                }
            });
    }
    hooks
        .on_damage_calculate
        .from_unit(i, 0, false, |b, source, target, d| {
            let a = &b.actors()[source];
            let Some(cfg) = a.unit_config::<SilverAsh>() else {
                return;
            };
            let t = &b.actors()[target];
            let elite_scale = if t.elite_or_boss() {
                cfg.elite_scale
            } else {
                1.
            };
            if t.is_enemy() && t.alive && t.hp() > 0. {
                let skill_scale = if a.active || (d.is_attack() && d.is_skill) {
                    cfg.skill_scale
                } else {
                    1.
                };
                let amount = a.s.atk * (cfg.arts * skill_scale * elite_scale);
                if amount > 0. {
                    let mut child = DamageEvent::from_value(
                        source, DamageType::Arts, amount,
                        DamagePath::NotApplicable,
                        AttackType::Addition,
                    );
                    child.tags = vec!["module", "addition"];
                    b.deal_damage(target, child);
                }
            }
        });
}
