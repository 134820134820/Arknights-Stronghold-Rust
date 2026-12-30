use super::*;
use simcore_engine::engine::{Battle, Buff, Flag, hooks::Hooks};

pub(super) const SKILLS: &[&str] = &["skchr_ctrail_1", "skchr_ctrail_2"];

#[derive(Debug)]
struct Flight {
    air_scale: f64,
    ground_def: f64,
    ground_cap: usize,
    total_cap: usize,
    sluggish: f64,
    second: bool,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    k: &mut SkillContent,
) -> Result<(), String> {
    let skill = &d["skill"];
    let bb = &skill["bb"];
    let t = &d["namedTalents"][0]["bb"];
    let second = k.id == SKILLS[1];
    let total_cap = n(bb, "attack@max_target", 3.).max(1.) as usize;
    unit.profile.trait_behavior = None;
    attack_bonus(k, bb);
    k.range = grid(&skill["rangeGrid"]);
    if second {
        k.max_targets = Some(total_cap);
    } else {
        k.activate_on_deploy = true;
        k.rule = SkillTrigger::Never;
        k.cost = 0.;
        k.sp_type = SpType::None;
        push_mod(&mut k.mods, "dodgePhys", n(bb, "prob", 0.));
    }
    unit.kit_config = Some(std::sync::Arc::new(Flight {
        air_scale: n(t, "atk_scale", 1.),
        ground_def: n(t, "def", 0.),
        ground_cap: n(bb, "attack@max_walk_target", 2.).max(0.) as usize,
        total_cap,
        sluggish: n(bb, "attack@sluggish", 0.),
        second,
    }));
    Ok(())
}

fn ground(b: &mut Battle, i: usize) {
    let actor = b.actor_mut(i);
    let Some(c) = actor.unit_config::<Flight>() else {
        return;
    };
    let def = c.ground_def;
    let want = actor.alive && !actor.hidden && !actor.flag(Flag::Liftoff) && def != 0.;
    let has = actor.buffs.iter().any(|f| f.key == "ctrail:ground");
    if want && !has {
        actor.put(Buff::new(
            "ctrail:ground",
            serde_json::json!({"defPct":def}),
        ));
    } else if has && !want {
        actor.remove("ctrail:ground");
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.on_battle_start.on(0, false, |b| {
        for i in b.initial_roster() {
            ground(b, i);
        }
    });
    on_kit_tick::<Flight>(h, |b, _, slots| {
        for &i in slots {
            ground(b, i);
        }
    });
    // On initial deployment this runs before the addon bonds' deploy listeners.
    h.on_deploy.on(1, false, |b, i, _| ground(b, i));
    h.on_skill_open.on(0, false, |b, i, _| {
        if b.actors()[i].unit_config::<Flight>().is_some() {
            let key = format!("skill:{}", i + 1);
            let a = b.actor_mut(i);
            let flags = serde_json::json!({"liftoff":true,"blockFly":true});
            let mut buff = a
                .buffs()
                .iter()
                .find(|f| f.key == key)
                .cloned()
                .unwrap_or_else(|| Buff::new(&key, Value::Null));
            buff.flags = flags;
            a.put(buff);
            b.release(i);
        }
    });
    h.on_skill_end.on(0, false, |b, i, _| {
        if b.actors()[i].unit_config::<Flight>().is_some() {
            b.release(i);
        }
    });
    h.on_damage_hit.from_kit::<Flight>(0, false, |b, _, hit| {
        // While airborne, scale damage before defence, including damage outside ordinary attacks.
        if let Some(i) = hit.source {
            let a = &b.actors()[i];
            if let Some(c) = a
                .unit_config::<Flight>()
                .filter(|_| a.alive && a.flag(Flag::Liftoff))
            {
                hit.amount *= c.air_scale;
            }
        }
    });
    h.on_before_attack.on(0, false, |b, i, targets, _, p| {
        let a = &b.actors()[i];
        let Some(c) = a.unit_config::<Flight>().filter(|c| c.second && a.active) else {
            return;
        };
        let mut grounds = 0;
        let selected: Vec<_> = b
            .attack_candidates(i, p.priority)
            .into_iter()
            .filter(|&j| {
                if b.actors()[j].is_flying() {
                    return true;
                }
                grounds += 1;
                grounds <= c.ground_cap
            })
            .take(c.total_cap)
            .collect();
        if !selected.is_empty() {
            *targets = selected;
        }
    });
    h.on_attack_buffs.on(0, false, |b, i, j, impact| {
        if let Some(c) = b.actors()[i]
            .unit_config::<Flight>()
            .filter(|c| c.second && impact.is_skill())
            && c.sluggish > 0.
            && b.actors()[j].is_flying()
            && b.actors()[j].alive
        {
            b.status(i, j, Status::Sluggish, c.sluggish);
        }
    });
}
