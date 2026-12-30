use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, StatusEvent, hooks::Hooks};

pub(super) const SKILLS: &[&str] = &["skchr_slbell_1", "skchr_slbell_2"];
const S1: &str = "skchr_slbell_1";
const SHRED: &str = "skill:slbell_shred";
const SLOW: &str = "skill:slbell_aspd";

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    // Both skills hit directly, without a projectile.
    skill.attack.projectile = Some(Projectile::None);
    // S2 自然震慑: DEF / RES cut on every enemy in range; S1 传音回响: 2 targets, enemy ASPD cut.
    let skill_mods = if skill.id == S1 {
        skill.max_targets = Some(
            n(bb, "attack@max_target", n(bb, "max_target", 1.0))
                .floor()
                .max(1.0) as usize,
        );
        json!({"aspd": n(bb, "attack_speed", 0.0)})
    } else {
        // S2 multiplies both defense and resistance
        // by one plus the negative modifier.
        let mut m = json!({"defMul": crate::layers::final_scaler(n(bb, "def", 0.0))});
        let mr = n(bb, "magic_resistance", 0.0);
        if mr != 0.0 {
            if mr.abs() < 1.0 {
                m["resMul"] = json!((1.0 + mr).max(0.0));
            } else {
                m["resFlat"] = json!(mr);
            }
        }
        m
    };
    // 双响: the trait's target count
    let mt = n(t1, "attack@max_target", 1.0).floor();
    if mt > 1.0 {
        unit.profile.max_targets = mt as usize;
    }
    unit.install_owned_hooks = Some(install_fragile);
    unit.kit_config = Some(std::sync::Arc::new(Slbell {
        key: if skill.id == S1 { SLOW } else { SHRED },
        skill_mods,
        hp_ratio: n(t0, "hp_ratio", 0.4),
        fragile: n(t0, "damage_scale", 1.0),
        weaken: match (&d["traitBb"]["atk"], &d["traitBb"]["duration"]) {
            (atk, duration) if !atk.is_null() && !duration.is_null() => {
                Some((num(atk).unwrap_or(0.1).abs(), num(duration).unwrap_or(2.0)))
            }
            _ => None,
        },
    }));
    Ok(())
}

#[derive(Debug)]
struct Slbell {
    key: &'static str,
    skill_mods: Value,
    hp_ratio: f64,
    fragile: f64,
    weaken: Option<(f64, f64)>,
}

fn covered(battle: &mut Battle, i: usize, aura: &'static str, on: bool) -> Vec<usize> {
    battle.aura_foes(i, aura, on, |e| !e.device && !e.is_target_free())
}

/// One frame of the skill aura, held while she is up and the skill runs. Each 初雪 applies her own
/// instance, and all of them count.
fn skill_aura(battle: &mut Battle, i: usize) {
    let Some(c) = battle.actors()[i].unit_config::<Slbell>() else {
        return;
    };
    let (key, m) = (c.key, c.skill_mods.clone());
    let a = &battle.actors()[i];
    let on = a.alive && !a.hidden && a.active;
    let foes = covered(battle, i, key, on);
    let enemies: Vec<usize> = (0..battle.actors().len()).filter(|&j| battle.actors()[j].is_enemy()).collect();
    battle.lease_aura(enemies, key, None, Some(i), |_, j| foes.contains(&j), || {
        let mut buff = Buff::new(key, m.clone());
        buff.source = Some(i);
        buff
    });
}

/// One frame of the talent aura: Fragile on each enemy in range below the `hp_ratio` threshold. It is held
/// from the frame the enemy qualifies to the frame it no longer does, leaves, or she goes.
/// With several sources only the strongest Fragile counts.
fn fragile_aura(battle: &mut Battle, i: usize) {
    let Some(c) = battle.actors()[i].unit_config::<Slbell>() else {
        return;
    };
    let (thr, value) = (c.hp_ratio, c.fragile - 1.0);
    if value <= 0.0 {
        return;
    }
    let holder = &battle.actors()[i];
    let on = holder.alive && !holder.hidden;
    let foes = covered(battle, i, "slbell:fragile", on);
    first_aura(battle, i, "slbell:fragile", &foes);
    let enemies: Vec<usize> = (0..battle.actors().len()).filter(|&j| battle.actors()[j].is_enemy()).collect();
    battle.lease_status(enemies, Status::Fragile, i, value, |b, j| {
        b.actors()[j].buff("slbell:fragile").is_some_and(|p| p.source == Some(i))
            && b.actors()[j].hp_ratio() < thr
    });
}

pub(super) fn install(hooks: &mut Hooks) {
    hooks.on_damage_output.from_kit::<Slbell>(0, false, |b, target, hit, _| {
        if let Some(unit) = hit.source
            && let Some((value, duration)) = b.actors()[unit]
                .unit_config::<Slbell>()
                .and_then(|c| c.weaken)
        {
            let mut event = StatusEvent::new(Status::Weaken, duration);
            event.value = Some(value);
            b.apply_status(Some(unit), target, event);
        }
    });
}

fn install_fragile(b: &mut Battle, i: usize) {
    b.hooks_mut().on_tick.watch(i, Watch::ANYONE | Watch::HEALTH, move |b, _| {
        fragile_aura(b, i);
        skill_aura(b, i);
    });
}
