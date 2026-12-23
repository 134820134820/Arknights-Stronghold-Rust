use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DT, DamageEvent, HealOptions};
use std::rc::Rc;

const S1: &str = "skchr_billro_1";
const S2: &str = "skchr_billro_2";
const S3: &str = "skchr_billro_3";
const MARK: &str = "billro:mark";
const RAMP: &str = "billro:s3atk";
const RAMP_SECONDS: f64 = 20.; // S3: time to reach the full ATK bonus
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

#[derive(Debug, Default)]
struct Cast {
    charged: bool,
    ramp: f64,
    marked: Vec<usize>,
}

#[derive(Clone, Copy, Debug)]
struct Billro {
    sand_chains: bool,
    atk: f64,
    mark_scale: f64,
    crowd_scale: f64,
    crowd_cap: usize,
    sluggish: f64,
    heal: f64,
    charged_heal: f64,
    sp: f64,
    hit_sluggish: f64,
    hit_root: f64,
    keep_def: f64,
    keep_res: f64,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let raw = &d["skill"];
    let bb = &raw["bb"];
    let tb = &d["traitBb"];
    let mb = &d["moduleTalents"];
    // 沙缚镣锁 keeps its own behaviour when a skill change selects it.
    let sand_chains = skill.id == S2 && !yes(d, "otherBody");
    match skill.id.as_str() {
        S1 => {
            skill.trigger_allies = false;
            skill.ally_targets = Some(false);
            attack_bonus(skill, bb);
            push_mod(&mut skill.mods, "defPct", n(bb, "def", 0.));
            unit.attack_condition = Some(|b, i, check| {
                matches!(check, AttackCheck::Target(_))
                    || !b.actors()[i]
                        .content
                        .get::<Cast>()
                        .is_some_and(|cast| cast.charged)
            });
        }
        S3 => skill.range = grid(&raw["rangeGrid"]),
        _ => {
            if !sand_chains {
                attack_bonus(skill, bb);
            }
            let base = if sand_chains { unit.stats.bat } else { 1. };
            bat_layered(
                &d["skill"],
                &mut skill.mods,
                bat_mod(n(bb, "base_attack_time", 0.), base, false),
            );
        }
    }
    let t0 = &d["namedTalents"][0]["bb"];
    unit.install_owned_hooks = Some(install_owner);
    unit.kit_config = Some(Rc::new(Billro {
        sand_chains,
        atk: n(bb, "atk", 0.),
        mark_scale: n(bb, "attack@damage_scale", 0.2), // S3 mark
        crowd_scale: n(mb, "damage_scale", 0.),
        crowd_cap: n(mb, "max_valid_stack_cnt", 5.) as usize, // module PLX-Y
        sluggish: n(bb, "attack@sluggish", 0.3), // S2 slow
        heal: n(t0, "heal_scale", 0.4), // 生命之餐
        charged_heal: n(t0, "billro_t_1[enhance].heal_scale", 0.8), // 生命之餐, cast with all charges stored
        sp: n(&d["namedTalents"][1]["bb"], "sp_recovery_per_sec", 0.6), // 蓄势待发
        hit_sluggish: n(bb, "attack@sluggish", 0.),
        hit_root: n(bb, "attack@root", 0.),
        keep_def: n(tb, "billro_e_002[buff].def", 0.0),
        keep_res: n(tb, "billro_e_002[buff].magic_resistance", 0.0),
    }));
    Ok(())
}

fn kit(b: &Battle, i: usize) -> Option<Billro> {
    b.actors()[i].unit_config::<Billro>().copied()
}

/// Asked at skill start, when the cast has already spent its charge, hence the +1.
fn is_charged(b: &Battle, i: usize, skill: &SkillContent) -> bool {
    skill.charges > 1 && b.actors()[i].charges() + 1 >= skill.charges
}

// S3: the mark is shared, and its first source owns it and sets its multiplier.
fn mark_hit(b: &mut Battle, i: usize, target: usize, hit: &mut DamageEvent, k: Billro) {
    let mut mark = b.actors()[target]
        .buffs()
        .iter()
        .find(|v| v.key == MARK)
        .cloned();
    let a = &b.actors()[i];
    if hit.is_attack && a.active && a.content().get::<Cast>().is_some_and(|cast| cast.charged) {
        let new = mark.is_none();
        let mut updated = mark.unwrap_or_else(|| {
            let mut v = Buff::new(MARK, Value::Null);
            v.left = (a.time_left + 0.1).max(0.1); // the mark outlasts the skill by 0.1 s
            v.source = Some(i);
            v
        });
        if new {
            b.actor_mut(i)
                .content_mut()
                .get_or_default::<Cast>()
                .marked
                .push(target);
        } else {
            updated.stacks = (updated.stacks + 1).min(5); // at most 5 stacks
        }
        b.actor_mut(target).put(updated.clone());
        mark = Some(updated);
    }
    if let Some(mark) = mark.filter(|v| v.source == Some(i)) {
        hit.multiplier *= 1. + k.mark_scale * mark.stacks as f64;
    }
}

// S2: one bind or slow for each enemy that survives the hit.
fn bind_or_slow(b: &mut Battle, target: usize, hit: &DamageEvent) {
    let i = b.hook_owner().unwrap();
    if hit.source != Some(i) {
        return;
    }
    let Some(k) = kit(b, i) else {
        return;
    };
    if b.actors()[i].skill_definition().is_none_or(|s| s.id != S2)
        || !hit.is_attack
        || !b.actors()[target].is_enemy()
        || !b.actors()[target].alive
        || !b.actors()[i].active
    {
        return;
    }
    let charged = b.actors()[i]
        .content()
        .get::<Cast>()
        .is_some_and(|cast| cast.charged);
    let (status, span) = if charged {
        (Status::Bind, k.hit_root.max(0.3))
    } else {
        (Status::Sluggish, k.sluggish)
    };
    b.status(i, target, status, span);
}

fn install_owner(b: &mut Battle, owner: usize) {
    let k = kit(b, owner).unwrap();
    let skill = b.actors()[owner].skill_definition().unwrap().id.as_str();
    let (s2, s3) = (skill == S2, skill == S3);
    let h = b.hooks_mut();
    // 生命之餐 runs before module PLX-X.
    h.on_skill_start.on_owned(owner, 0, false, |b, i, sk| {
        if b.hook_owner() != Some(i) {
            return;
        }
        // Charged: cast with every charge stored.
        let charged = is_charged(b, i, sk);
        let k = kit(b, i).unwrap();

        let scale = if charged { k.charged_heal } else { k.heal };
        let amount = b.actors()[i].max_hp() * scale;
        b.heal_with_options(i, i, amount, HealOptions::SELF);
    });
    let i = owner;
    b.every_owned_effect(owner, 0.1, false, move |b| {
        let a = &b.actors()[i];
        if !a.alive || a.hidden {
            return true;
        }
        let on = a.charges() >= 1 && !a.active;
        let has = a.buffs().iter().any(|x| x.key == "billro:t2");
        if on && !has {
            b.actor_mut(i)
                .put(Buff::new("billro:t2", json!({"spRecoveryFlat": k.sp})));
        } else if !on && has {
            b.actor_mut(i).remove("billro:t2");
        }
        true
    });
    let h = b.hooks_mut();
    if k.keep_def != 0. || k.keep_res != 0. {
        h.on_skill_start.on_owned(owner, 0, false, |b, i, sk| {
            if b.hook_owner() != Some(i) || (sk.id == S1 && is_charged(b, i, sk)) {
                return;
            }
            let k = kit(b, i).unwrap();
            b.actor_mut(i).put(Buff::new(
                "billro:keep",
                json!({"defPct": k.keep_def, "resFlat": k.keep_res}),
            ));
        });
        h.on_skill_end.on_owned(owner, 0, false, |b, i, emits| {
            if emits && b.hook_owner() == Some(i) {
                b.actor_mut(i).remove("billro:keep");
            }
        });
    }
    if k.crowd_scale > 0. {
        h.on_damage_hit.on_owned(owner, 0, false, |b, j, hit| {
            let i = b.hook_owner().unwrap();
            if hit.source != Some(i) || !b.actors()[j].is_enemy() {
                return;
            }
            let k = kit(b, i).unwrap();
            let count = b
                .actors()
                .iter()
                .enumerate()
                .filter(|(e, actor)| {
                    actor.is_enemy()
                        && actor.alive
                        && !actor.hidden
                        && b.body_in_current_range(i, *e)
                })
                .count();
            hit.multiplier *= 1. + k.crowd_scale * count.min(k.crowd_cap) as f64;
        });
    }
    if s3 {
        h.on_damage_hit.on_owned(owner, 0, false, |b, j, hit| {
            let i = b.hook_owner().unwrap();
            if hit.source == Some(i) && b.actors()[j].is_enemy() {
                mark_hit(b, i, j, hit, kit(b, i).unwrap());
            }
        });
    }
    if s2 {
        h.on_damage_taken.on_owned(owner, 0, false, |b, j, hit, _| {
            bind_or_slow(b, j, hit);
        });
    }
    h.on_skill_open.on_owned(owner, 0, false, |b, i, sk| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let Some(k) = kit(b, i) else { return };
        if sk.id == S2 && !k.sand_chains {
            return;
        }
        // Read the charge state before paying the skill's SP cost.
        let charged = sk.charges > 1 && b.actors()[i].charges() >= sk.charges;
        let a = b.actor_mut(i);
        a.content_mut().insert(Cast {
            charged,
            ..Cast::default()
        });
        if sk.id == S3 {
            a.put(Buff::new(RAMP, json!({"atkPct": 0.})));
        } else if sk.id == S1 && charged {
            if let Some(TraitBehavior::Phalanx { def, res }) =
                a.unit_content().and_then(|u| u.profile.trait_behavior)
            {
                a.put(Buff::new(
                    "billro:s1guard",
                    json!({"defPct": def, "resFlat": res}),
                ));
            }
        } else if sk.id == S2 && charged {
            a.put(Buff::new("billro:charged", json!({"atkPct": k.atk})));
        }
    });
    // S3: ATK is updated once per full second.
    h.on_skill_tick.on_owned(owner, 0, false, |b, i, sk| {
        if b.hook_owner() != Some(i) {
            return;
        }
        if sk.id != S3 {
            return;
        }
        let Some(k) = kit(b, i) else { return };
        let a = b.actor_mut(i);
        let cast = a.content_mut().get_or_default::<Cast>();
        let prev = (cast.ramp + 1e-9).floor().min(RAMP_SECONDS);
        cast.ramp += DT;
        let step = (cast.ramp + 1e-9).floor().min(RAMP_SECONDS);
        if step != prev {
            a.put(Buff::new(
                RAMP,
                json!({"atkPct": k.atk * step / RAMP_SECONDS}),
            ));
        }
    });
    // Runs before the skill-end listeners.
    h.on_before_skill_cleanup.on_owned(owner, 0, false, |b, i| {
        if b.hook_owner() != Some(i) {
            return;
        }
        if kit(b, i).is_none() {
            return;
        }
        let a = b.actor_mut(i);
        let Some(cast) = a.content_mut().get_mut::<Cast>() else {
            return;
        };
        let Cast { marked, .. } = std::mem::take(cast);
        a.remove(RAMP);
        a.remove("billro:s1guard");
        a.remove("billro:charged");
        for j in marked {
            let a = b.actor_mut(j);
            if a.buffs()
                .iter()
                .any(|v| v.key == MARK && v.source == Some(i))
            {
                a.remove(MARK);
            }
        }
    });
    // On-hit effect of the alternate S2 (`sand_chains`).
    h.on_attack_hit.on_owned(owner, 0, false, |b, i, j, _| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let Some(k) = kit(b, i) else {
            return;
        };
        if k.sand_chains
            || b.actors()[i].skill_definition().is_none_or(|s| s.id != S2)
            || !b.actors()[i].active
            || !b.actors()[j].alive
        {
            return;
        }
        for (status, span) in [
            (Status::Sluggish, k.hit_sluggish),
            (Status::Bind, k.hit_root),
        ] {
            if span > 0.0 {
                b.status(i, j, status, span);
            }
        }
    });
}
