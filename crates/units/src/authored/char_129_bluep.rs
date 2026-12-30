use simcore_engine::engine::Cadence;
use super::*;
use simcore_engine::engine::{
    AttackType, Battle, Buff, DamageEvent, hooks::Hooks,
};

pub(super) const SKILLS: &[&str] = &["skchr_bluep_1", "skchr_bluep_2"];

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let raw = &d["skill"];
    let bb = &raw["bb"];
    // The number of extra targets is read from the skill text ("额外攻击N个目标" / "额外攻击一个目标").
    let desc = string(raw, "description", "");
    let extra = desc
        .split_once("额外攻击")
        .and_then(|(_, rest)| rest.split_once("个目标"))
        .map(|(n, _)| {
            if n == "一" {
                1
            } else {
                n.parse().unwrap_or(0)
            }
        })
        .unwrap_or(0);
    if extra > 0 {
        skill.max_targets = Some(1 + extra);
    }
    if skill.id == "skchr_bluep_1" {
        skill.kind = SkillKind::Instant;
        skill.attack.enabled = true;
        skill.attack.attack_scale = Some(n(bb, "atk_scale", 1.0));
    } else {
        attack_bonus(skill, bb);
    }
    let t = &d["namedTalents"][0]["bb"];
    unit.kit_config = Some(std::sync::Arc::new(Poison {
        duration: n(t, "duration", 0.0),
        damage: n(t, "poison_damage", 0.0),
        // MAR-Y module: attack speed while a ground enemy is in range.
        ground: n(&d["moduleTalents"], "attack_speed", 0.0),
    }));
    Ok(())
}

#[derive(Clone, Copy, Debug)]
struct Poison {
    duration: f64,
    damage: f64,
    ground: f64,
}

const GROUND: &str = "bluep:ground";

fn poison_tick(battle: &mut Battle, bearer: usize, buff: &Buff) {
    let t = &battle.actors()[bearer];
    if !t.alive {
        return;
    }
    let mut dmg = DamageEvent::classified_sourceless(
        DamageType::Arts, buff.ticker.unwrap().data, None, buff.source,
        DamagePath::NotApplicable,
        AttackType::Buff,
    );
    dmg.tags = vec!["talent", "dot", "bluep:poison"];
    battle.deal_damage(bearer, dmg);
}

// 神经毒素: every main attack hit (re)applies a 1 s arts tick, refresh 'extend' (the clock is kept).
fn poison_hit(battle: &mut Battle, target: usize, d: &mut DamageEvent) {
    let Some(i) = d.source.filter(|_| d.is_attack()) else {
        return;
    };
    let Some(c) = battle.actors()[i].unit_config::<Poison>().copied() else {
        return;
    };
    let t = &battle.actors()[target];
    if !(c.duration > 0.0 && c.damage > 0.0) || !t.is_enemy() || !t.alive {
        return;
    }
    let mut buff = Buff::new("bluep:poison", Value::Null);
    buff.left = c.duration;
    buff.source = Some(i);
    buff.ticker = Some(Cadence::delayed(1.0).ticker(c.damage * if d.is_skill {
            battle.actors()[i].skill_definition().and_then(|s| s.attack.attack_scale).unwrap_or(1.)
        } else {
            1.
        }, poison_tick));
    battle.actor_mut(target).put_or_extend(buff);
}

pub(super) fn install(hooks: &mut Hooks) {
    hooks.on_damage_hit.from_kit::<Poison>(0, false, poison_hit);
    hooks.install_unit.on(0, false, |b, i| {
        if let Some(c) = b.actors()[i].unit_config::<Poison>().copied() {
            install_ground_aspd(b, i, GROUND, None, 1, c.ground);
        }
    });
}
