use super::*;
use std::num::NonZeroUsize;

const S2: &str = "skchr_malist_2";
pub(super) const SKILLS: &[&str] = &["skcom_quickattack[3]", S2];

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let talent = &d["namedTalents"][0]["bb"];
    // Roll the attack bonus separately for every damage instance before defence.
    // The body and drone can therefore get different results in the same volley.
    unit.kit_config = Some(std::sync::Arc::new(Insight {
        chance: n(talent, "prob", 0.),
        scale: n(talent, "atk_scale", 1.),
    }));
    unit.install_owned_hooks = Some(install_owned);
    if skill.id == S2 {
        // S2 hits twice.
        const HITS: usize = 2;
        skill.kind = instant_kind(skill.charges);
        skill.attack.enabled = true;
        skill.attack.damage = Some(DamageType::Arts);
        skill.attack.attack_scale = Some(n(bb, "atk_scale", 1.));
        skill.attack.hits = Some(HITS);
        skill.attack.funnel_attack =
            NonZeroUsize::new(HITS).map_or(FunnelAttack::Standard, FunnelAttack::BodyHits);
    } else {
        // S1 keeps the normal drone attack.
        skill.kind = SkillKind::Duration;
        attack_bonus(skill, bb);
        push_mod(&mut skill.mods, "aspd", n(bb, "attack_speed", 0.));
    }
    Ok(())
}

#[derive(Debug, Clone, Copy)]
struct Insight {
    chance: f64,
    scale: f64,
}

fn install_owned(b: &mut Battle, unit: usize) {
    super::tier3::install_funnel_prune(b.hooks_mut(), unit);
    b.hooks_mut()
        .on_damage_hit
        .on_owned(unit, 0, false, |b, j, hit| {
            let i = b.hook_owner().unwrap();
            if hit.source != Some(i) || !b.actors()[j].is_enemy() || !b.actors()[j].alive {
                return;
            }
            let Some(c) = b.actors()[i].unit_config::<Insight>().copied() else {
                return;
            };
            if c.chance > 0. && b.rng_draw() < c.chance {
                hit.amount *= c.scale;
            }
        });
}
