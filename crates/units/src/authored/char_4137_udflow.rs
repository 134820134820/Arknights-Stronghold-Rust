use simcore_engine::engine::Cadence;
use super::*;
use simcore_engine::engine::{AttackType, Battle, Buff, DamageEvent};

pub(super) const SKILLS: &[&str] = &["skchr_udflow_1", "skchr_udflow_2"];

#[derive(Clone, Copy, Debug)]
struct Udflow {
    damage: f64,
    seamonster_damage: f64,
    duration: f64,
    interval: f64,
    sluggish: f64,
    reveal: bool,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let raw = &d["skill"];
    let bb = &raw["bb"];
    let talent = &d["namedTalents"][0]["bb"];
    let damage = n(talent, "damage", 0.);
    let mut sluggish = 0.;
    attack_bonus(skill, bb);
    if skill.id == SKILLS[0] {
        push_mod(&mut skill.mods, "defPct", n(bb, "def", 0.));
    } else {
        push_mod(&mut skill.mods, "aspd", n(bb, "attack_speed", 0.));
        skill.range = grid(&raw["rangeGrid"]);
        skill.max_targets = Some(n(bb, "attack@max_target", 1.) as usize);
        skill.attack.enabled = true;
        skill.target_priority = Some(TargetPriority::Forward);
        sluggish = n(bb, "attack@sluggish", 1.);
    }
    unit.install_owned_hooks = Some(install_udflow);
    unit.kit_config = Some(std::sync::Arc::new(Udflow {
        damage,
        seamonster_damage: n(talent, "damage_seamonster", damage * 2.),
        duration: n(talent, "duration", 0.),
        interval: n(talent, "interval", 1.),
        sluggish,
        reveal: d["moduleActive"] == true && d["golden"] == true,
    }));
    Ok(())
}

fn dot_tick(b: &mut Battle, target: usize, buff: &Buff) {
    let i = buff.source.expect("Udflow's talent buff has a source");
    let cfg = b.actors()[i].unit_config::<Udflow>().unwrap();
    let sea = b.actors()[target]
        .enemy_definition()
        .is_some_and(|e| e.tags.iter().any(|tag| tag == "seamonster"));
    let amount = if sea {
        cfg.seamonster_damage
    } else {
        cfg.damage
    };
    let mut dot = DamageEvent::classified(
        Some(i), DamageType::Arts, amount,
        DamagePath::NotApplicable,
        AttackType::Normal,
    );
    dot.tags = vec!["dot"];
    b.deal_damage(target, dot);
}

pub(super) fn install(h: &mut Hooks) {
    h.on_attack_buffs.on(0, false, |b, i, j, impact| {
        if impact.is_skill()
            && let Some(cfg) = b.actors()[i].unit_config::<Udflow>().copied()
            && cfg.sluggish > 0.
        {
            b.status(i, j, Status::Sluggish, cfg.sluggish);
        }
    });
}

fn install_udflow(b: &mut Battle, unit: usize) {
    let cfg = *b.actors()[unit].unit_config::<Udflow>().unwrap();
    if cfg.duration > 0. && cfg.damage > 0. {
        b.hooks_mut()
            .on_damage_taken
            .from_unit(unit, 0, false, |b, i, j, hit, _| {
                if !hit.is_attack()
                    || !b.actors()[j].is_enemy()
                    || !b.actors()[j].alive
                {
                    return;
                }
                let cfg = *b.actors()[i].unit_config::<Udflow>().unwrap();
                // One poison for every 深巡: hers who poisoned the enemy first
                let mut buff = Buff::new("udflow:dot", Value::Null);
                buff.left = cfg.duration;
                buff.source = Some(i);
                buff.ticker = Some(Cadence::delayed(cfg.interval).ticker(0., dot_tick));
                b.actor_mut(j).put_or_extend(buff);
            });
    }
    if cfg.reveal {
        // Refresh the module aura every simulation tick.
        super::tier1::reveal_aura(b, unit);
    }
}
