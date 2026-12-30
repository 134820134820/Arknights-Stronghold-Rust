use simcore_engine::engine::Cadence;
use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DamageEvent, Flag, HealOptions};

const S1: &str = "skchr_haak_1";
const S2: &str = "skchr_haak_2";
const S3: &str = "skchr_haak_3";
/// Seconds between the shots of one cast: one per frame.
const SHOT_DELTA: f64 = 0.03;
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];
const RECOVERY: &str = "module:haak:sp";

#[derive(Debug)]
struct Haak {
    stimulant: Option<Stimulant>,
    dice: Dice,
    deploy_heal: f64,
    recovery: f64,
}

#[derive(Debug)]
struct Stimulant {
    key: &'static str,
    mods: Value,
    damage: f64,
    shots: usize,
}

#[derive(Clone, Copy, Debug)]
struct Dice {
    heal: f64,
    attack: f64,
    slow: f64,
    stun: f64,
    all: f64,
}

#[derive(Debug)]
struct Roll {
    attack: Option<u32>,
    raises_damage: bool,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let raw = &d["skill"];
    let bb = &raw["bb"];
    let mix = &d["namedTalents"][0]["bb"];
    let heal = &d["namedTalents"][1]["bb"];
    let healing = n(heal, "heal_scale", 1.);
    if healing != 1. {
        unit.talents.push(Talent::Permanent {
            key: "talent:haak:heal".into(),
            mods: vec![("healingTakenMul".into(), healing)],
        });
    }
    let stimulant = if skill.id == S1 {
        push_mod(&mut skill.mods, "aspd", n(bb, "attack_speed", 0.));
        None
    } else {
        let (key, mods) = if skill.id == S2 {
            (
                "haak:s2",
                json!({"hpPct":n(bb, "max_hp", 0.), "defPct":n(bb, "def", 0.)}),
            )
        } else {
            (
                "haak:s3",
                json!({"atkPct":n(bb, "atk", 0.), "aspd":n(bb, "attack_speed", 0.)}),
            )
        };
        let desc = raw["description"].as_str().unwrap_or_default();
        let shots = desc
            .match_indices("攻击")
            .find_map(|(offset, word)| {
                let (count, _) = desc[offset + word.len()..].split_once('次')?;
                count.parse::<usize>().ok()
            })
            .unwrap_or(15)
            .max(1);
        Some(Stimulant {
            key,
            mods,
            damage: n(bb, "damage", 500.),
            shots,
        })
    };
    unit.kit_config = Some(std::sync::Arc::new(Haak {
        stimulant,
        dice: Dice {
            heal: n(mix, "hp_ratio", 0.),
            attack: n(mix, "atk_scale", 1.),
            slow: n(mix, "sluggish", 0.),
            stun: n(mix, "stun", 0.),
            all: n(mix, "prob", 0.),
        },
        deploy_heal: n(heal, "healinrange.heal_scale", 0.),
        recovery: if d["moduleActive"] == true {
            n(&d["moduleTalents"], "sp_recovery_per_sec", 0.)
        } else {
            0.
        },
    }));
    Ok(())
}

fn front_ally(b: &Battle, i: usize, heal: bool) -> Option<usize> {
    let source = &b.actors()[i];
    let (r, c) = source.tile();
    let (fr, fc) = source.front_tile();
    let facing = (fr - r, fc - c);
    b.actors()
        .iter()
        .enumerate()
        .filter(|&(j, a)| {
            j != i
                && !a.is_enemy()
                && a.is_alive()
                && !a.is_hidden()
                && !a.is_device()
                && b.range_tiles_of(i).any(|tile| tile == a.tile())
                && !a.is_isolated()
                && (!heal || (!a.healing_blocked() && !a.flag(Flag::HealFree)))
        })
        .map(|(j, a)| {
            let (tr, tc) = a.tile();
            let (dr, dc) = (tr - r, tc - c);
            let ahead = dr * facing.1 == dc * facing.0 && dr * facing.0 + dc * facing.1 > 0;
            (j, !ahead, dr * dr + dc * dc)
        })
        .min_by(|&(j, a, distance), &(k, d, other_distance)| {
            let (p, q) = (&b.actors()[j], &b.actors()[k]);
            a.cmp(&d)
                .then(distance.cmp(&other_distance))
                .then(q.s.taunt.total_cmp(&p.s.taunt))
                .then(q.aggro_order().cmp(&p.aggro_order()))
                .then(j.cmp(&k))
        })
        .map(|(j, _, _)| j)
}

/// The shots of one S2/S3 cast still to land on its ally.
#[derive(Debug)]
struct Volley {
    target: usize,
    shots: usize,
    damage: f64,
}

// S2 and S3 take their ally at the cast's start; the first shot lands on the strike and 14 more follow 0.03 s
// apart. Aak's own buff follows once the attack is over; a stun or either's death ends the attack with neither
// the shots still to come nor the buff.
fn stimulant(b: &mut Battle, i: usize) {
    let Some(target) = b
        .spell_targets(i)
        .first()
        .copied()
        .filter(|&t| b.actors()[t].is_alive())
    else {
        return;
    };
    let Some(stim) = b.actors()[i]
        .unit_config::<Haak>()
        .and_then(|c| c.stimulant.as_ref())
    else {
        return;
    };
    let mut volley = Volley {
        target,
        shots: stim.shots,
        damage: stim.damage,
    };
    let owner = b.actors()[i].deployment();
    let ally = b.actors()[target].deployment();
    shot(b, i, &mut volley);
    b.schedule_periodic(Cadence::delayed(SHOT_DELTA.max(b.dt())), Some(i), move |b| {
        if !b.actors()[i].is_alive()
            || b.actors()[i].deployment() != owner
            || b.actors()[volley.target].deployment() != ally
            || b.actors()[i].cannot_use_abilities()
            || !b.actors()[volley.target].is_alive()
        {
            return false;
        }
        if volley.shots > 0 {
            shot(b, i, &mut volley);
            return true;
        }
        if b.actors()[i].in_skill_state() {
            return true;
        }
        inject(b, i, i);
        false
    });
}

fn shot(b: &mut Battle, i: usize, volley: &mut Volley) {
    let needle = b.payload(i);
    let damage = volley.damage;
    volley.shots -= 1;
    let last = volley.shots == 0;
    let from = b.actors()[i].position();
    let speed = simcore_model::projectile_flight::flight("projectile_haak_s_fake").speed;
    b.projectile_from(
        i,
        from,
        volley.target,
        speed,
        false,
        move |b, target, _, _| {
            let Some(j) = target else { return };
            let mut hit = needle.hit(
                b, DamageType::Phys, damage,
                DamagePath::NotApplicable,
                AttackType::Normal,
            );
            hit.is_skill = true;
            hit.tags = vec!["skill", "haak:stim"];
            b.deal_damage(j, hit);
            if last && b.actors()[j].is_alive() && let Some(i) = needle.source(b) {
                inject(b, i, j);
            }
        },
    );
}

fn inject(b: &mut Battle, i: usize, target: usize) {
    let duration = b.actors()[i]
        .skill_definition()
        .map_or(0., |skill| skill.duration);
    let Some(stim) = b.actors()[i]
        .unit_config::<Haak>()
        .and_then(|c| c.stimulant.as_ref())
    else {
        return;
    };
    let (key, mods) = (stim.key, stim.mods.clone());
    if duration > 0. {
        let suffix = if target == i {
            "self".into()
        } else {
            (i + 1).to_string()
        };
        let mut buff = Buff::new(&format!("{key}:{suffix}"), mods);
        buff.source = Some(i);
        buff.left = duration;
        b.actor_mut(target).put(buff);
    }
}

fn dice_hit(b: &mut Battle, j: usize, hit: &mut DamageEvent) {
    let Some(i) = hit.source.filter(|_| {
        hit.is_attack()
            && hit.kind != DamageType::Element
            && !hit.off_target
            && b.actors()[j].is_enemy()
    }) else {
        return;
    };
    let Some(dice) = b.actors()[i]
        .unit_config::<Haak>()
        .map(|config| config.dice)
    else {
        return;
    };
    let prior = b.actors()[i]
        .content()
        .get::<Roll>()
        .filter(|roll| hit.source_attack().is_some() && roll.attack == hit.source_attack());
    let raises = if let Some(prior) = prior {
        prior.raises_damage
    } else {
        // The effects are ATK, sluggish, stun and heal. One roll may grant all of them; otherwise a second draw
        // picks one.
        let all = dice.all > 0. && b.rng_draw() < dice.all;
        let choice = if all { 0 } else { (b.rng_draw() * 4.) as usize };
        if (all || choice == 1) && dice.slow > 0. {
            b.status(i, j, Status::Sluggish, dice.slow);
        }
        if (all || choice == 2) && dice.stun > 0. {
            b.status(i, j, Status::Stun, dice.stun);
        }
        if (all || choice == 3) && dice.heal > 0. {
            b.heal_with_options(i, i, b.actors()[i].max_hp() * dice.heal, HealOptions::SELF);
        }
        let raises_damage = all || choice == 0;
        b.actor_mut(i).content_mut().insert(Roll {
            attack: hit.source_attack(),
            raises_damage,
        });
        raises_damage
    };
    if raises {
        hit.amount *= dice.attack;
    }
}

fn recovery(b: &mut Battle, i: usize) {
    let a = b.actor_mut(i);
    let Some(amount) = a
        .unit_config::<Haak>()
        .map(|c| c.recovery)
        .filter(|&sp| sp > 0.)
    else {
        return;
    };
    // Active while HP is at least 80%.
    let want = a.is_alive() && !a.is_hidden() && a.hp() >= a.max_hp() * 0.8 - 1e-9;
    let has = a.buffs().iter().any(|buff| buff.key == RECOVERY);
    if want && !has {
        a.put(Buff::new(RECOVERY, json!({"spRecoveryFlat":amount})));
    } else if !want && has {
        a.remove(RECOVERY);
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.on_damage_hit.from_kit::<Haak>(0, false, dice_hit);
    h.on_skill_open.on(0, false, |b, i, k| {
        if matches!(k.id.as_str(), S2 | S3) && b.actors()[i].unit_config::<Haak>().is_some() {
            let target = front_ally(b, i, false);
            b.set_spell_targets(i, target.into_iter().collect());
        }
    });
    h.on_skill_spell.on(0, false, |b, i, k| {
        if matches!(k.id.as_str(), S2 | S3) && b.actors()[i].unit_config::<Haak>().is_some() {
            stimulant(b, i);
        }
    });
    h.on_deploy.on(-10, false, |b, i, _| {
        let a = &b.actors()[i];
        let Some(amount) = a.unit_config::<Haak>().map(|c| c.deploy_heal) else {
            return;
        };
        if amount > 0.
            && a.is_alive()
            && !a.is_move_deployment()
            && let Some(j) = front_ally(b, i, true)
        {
            b.heal(i, j, b.actors()[i].attack() * amount, false);
        }
    });
    h.on_deploy.on(0, false, |b, i, _| recovery(b, i));
    h.on_battle_start.on(0, false, |b| {
        for i in b.initial_roster() {
            recovery(b, i);
        }
    });
    h.install_unit.on(0, false, |b, i| {
        if b.actors()[i]
            .unit_config::<Haak>()
            .is_some_and(|c| c.recovery > 0.)
        {
            b.hooks_mut().on_tick.on_owned(i, 0, false, |b, _| {
                if let Some(i) = b.hook_owner() {
                    recovery(b, i);
                }
            });
        }
    });
}
