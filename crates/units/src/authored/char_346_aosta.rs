use simcore_engine::engine::Cadence;
use super::*;
use simcore_engine::engine::{AttackType, Battle, Buff, DamageEvent};

pub(super) const SKILLS: &[&str] = &["skcom_quickattack[3]", "skchr_aosta_2"];

#[derive(Clone, Copy, Debug)]
struct Aosta {
    bleed: f64,
    duration: f64,
    boost: f64,
    bind: f64,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let talent = &d["namedTalents"][0]["bb"];
    unit.profile.all_in_range = true;
    unit.profile.front_scale = Some((
        grid(&d["traitRange"]).ok_or("aosta trait front grid missing")?,
        n(&d["traitBb"], "atk_scale", 1.5),
    ));
    unit.install_owned_hooks = Some(|b, i| hold_front(b, i, |_| true));
    attack_bonus(skill, bb);
    if skill.id == SKILLS[1] {
        skill.attack.enabled = true;
        bat_layered(&d["skill"], &mut skill.mods, n(bb, "base_attack_time", 0.0));
    } else {
        push_mod(&mut skill.mods, "aspd", n(bb, "attack_speed", 0.0));
    }
    unit.kit_config = Some(std::sync::Arc::new(Aosta {
        bleed: n(talent, "atk_scale", 0.0),
        duration: n(talent, "duration", 0.0),
        boost: n(bb, "talent_scale", 1.0),
        bind: n(bb, "attack@frozen_duration", 0.0),
    }));
    Ok(())
}

fn pulse(battle: &mut Battle, target: usize, buff: &Buff) {
    // The bleed checks the target alone: it goes on without its source.
    if battle.actors()[target].blocker().is_some() {
        return;
    }
    let mut damage =
        DamageEvent::classified_sourceless(
            DamageType::Arts, buff.ticker.as_ref().unwrap().data, None, buff.source,
            DamagePath::NotApplicable,
            AttackType::Buff,
        );
    damage.is_skill = true;
    damage.tags = vec!["aosta:bleed", "dot"];
    battle.deal_damage(target, damage);
}

pub(super) fn install(hooks: &mut Hooks) {
    hooks.on_damage_hit.from_kit::<Aosta>(0, false, |battle, target, damage| {
        let Some(source) = damage.source else { return };
        let Some(config) = battle.actors()[source].unit_config::<Aosta>() else {
            return;
        };
        let actor = &battle.actors()[target];
        if config.bleed > 0.0
            && config.duration > 0.0
            && damage.is_attack()
            && !damage.off_target
            && !damage.tags.contains(&"chain")
            && actor.is_enemy()
            && actor.alive
        {
            // A refreshed bleed keeps its first source but takes the new values.
            let mut buff = Buff::new("aosta:bleed", Value::Null);
            let original = actor
                .buffs()
                .iter()
                .find(|b| b.key == buff.key)
                .and_then(|b| b.source)
                .unwrap_or(source);
            buff.source = Some(original);
            buff.left = config.duration;
            let attacker = &battle.actors()[original];
            let scale = if battle.actors()[source].active {
                config.boost
            } else {
                1.0
            };
            buff.ticker = Some(Cadence::delayed(1.).ticker(attacker.s.atk * config.bleed * scale, pulse));
            battle.actor_mut(target).extend_periodic(buff);
        }
    });
    hooks
        .on_attack_buffs
        .on(0, false, |battle, source, target, impact| {
            if let Some(config) = battle.actors()[source].unit_config::<Aosta>() {
                if impact.is_skill() && config.bind > 0.0 {
                    battle.status(source, target, Status::Bind, config.bind);
                }
            }
        });
}
