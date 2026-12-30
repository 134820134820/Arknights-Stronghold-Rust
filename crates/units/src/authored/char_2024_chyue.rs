use super::*;
use serde_json::json;
use simcore_engine::engine::{
    Battle, Buff, DamageEvent, Flag, SkillActivation, SpGainOptions, SpSource,
    StatusEvent, hooks::Hooks,
};
use simcore_engine::engine::{EnemyTiles, TileCoverage};

const S1: &str = "skchr_chyue_1";
const S2: &str = "skchr_chyue_2";
const S3: &str = "skchr_chyue_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

// Target grids, the S3 splash radius, and S2's levitation time and the delay before its second strike.
const X4: &[[i32; 2]] = &[
    [1, -1],
    [1, 0],
    [1, 1],
    [0, -1],
    [0, 0],
    [0, 1],
    [-1, -1],
    [-1, 0],
    [-1, 1],
];
const X6: &[[i32; 2]] = &[
    [2, 0],
    [1, 0],
    [0, -2],
    [0, -1],
    [0, 0],
    [0, 1],
    [0, 2],
    [-1, 0],
    [-2, 0],
];
const SPLASH: f64 = 0.8;
const LEVITATE: f64 = 2.;
const SECOND_DELAY: f64 = 25. / 30. + 1. / 30. - 11. / 30.;
const ASPD: &str = "trait:chyue:aspd";

#[derive(Debug)]
struct Chongyue {
    scale: f64,
    hits: usize,
    s2_grid: Range,
    s2_targets: usize,
    s2_down_scale: f64,
    casts_to_awaken: usize,
    mark_chance: f64,
    mark_scale: f64,
    mark_duration: f64,
    kill_sp: f64,
    no_kill_sp: f64,
    aspd: f64,
    aspd_hp: f64,
}

#[derive(Debug, Default)]
struct State {
    casts: usize,
    /// S3: the counted casts are done, the next one is the charge
    charging: bool,
    /// Two-hit attacks on the wider range that give SP
    changed: bool,
    /// The skill casts itself, with the additional hit
    charged: bool,
    full_cast: bool,
    refund: Option<bool>,
}

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let raw = &d["skill"];
    let bb = &raw["bb"];
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    let trait_bb = &d["traitBb"];
    let scale = n(bb, "atk_scale", 1.);
    s.kind = match s.id.as_str() {
        S1 => SkillKind::Charges,
        S2 if s.charges > 1 => SkillKind::Charges,
        _ => SkillKind::Instant,
    };
    if s.id != S2 {
        s.attack.enabled = true;
        s.attack.attack_scale = Some(scale);
    }
    if s.id == S3 {
        s.attack.splash_radius = Some(SPLASH);
    }
    let dodge = n(trait_bb, "prob", 0.);
    if dodge > 0. {
        u.talents.push(Talent::Permanent {
            key: "trait:chyue:dodge".into(),
            mods: vec![("dodgePhys".into(), dodge)],
        });
    }
    u.kit_config = Some(std::sync::Arc::new(Chongyue {
        scale,
        hits: n(bb, "times", s.charges as f64).floor().max(1.) as usize,
        s2_grid: grid(&raw["rangeGrid"])
            .filter(|g| !g.is_empty())
            .unwrap_or_else(|| X4.to_vec()),
        s2_targets: n(bb, "max_target", 4.).floor().max(1.) as usize,
        s2_down_scale: n(bb, "atk_scale_down", 1.),
        casts_to_awaken: n(bb, "cast_cnt", 5.).floor().max(1.) as usize,
        mark_chance: n(t0, "prob", 0.),
        mark_scale: n(t0, "damage_scale", 1.),
        mark_duration: n(t0, "up_duration", 2.5),
        kill_sp: n(t1, "sp", 0.),
        no_kill_sp: n(&d["moduleTalents"], "sp", 0.),
        aspd: n(trait_bb, "attack_speed", 0.),
        aspd_hp: n(trait_bb, "hp_ratio", 0.5),
    }));
    Ok(())
}

fn state(b: &mut Battle, i: usize) -> &mut State {
    b.actor_mut(i).content_mut().get_or_default::<State>()
}

fn changed(b: &Battle, i: usize) -> bool {
    b.actors()[i]
        .content()
        .get::<State>()
        .is_some_and(|s| s.changed)
}

fn charged(b: &Battle, i: usize) -> bool {
    b.actors()[i]
        .content()
        .get::<State>()
        .is_some_and(|s| s.charged)
}

fn has_mark(b: &Battle, j: usize) -> bool {
    b.actors()[j].buffs().iter().any(|f| f.key.starts_with("talent:chyue:mark#"))
}

fn mark_key(i: usize) -> String {
    format!("talent:chyue:mark#{}", i + 1)
}

fn marked(b: &Battle, i: usize, j: usize) -> bool {
    let key = mark_key(i);
    b.actors()[j].buffs().iter().any(|buff| buff.key == key)
}

fn mark(b: &mut Battle, i: usize, j: usize, duration: f64) {
    let target = b.actor_mut(j);
    if target.alive && target.hp() > 0. {
        let mut buff = Buff::new(&mark_key(i), Value::Null);
        buff.left = duration;
        buff.source = Some(i);
        target.put(buff);
    }
}

fn settle(b: &mut Battle, i: usize) {
    let Some(killed) = state(b, i).refund.take() else { return };
    let a = &b.actors()[i];
    if let Some(c) = a.unit_config::<Chongyue>() {
        if a.alive && !a.hidden {
            let sp = if killed { c.kill_sp } else { c.no_kill_sp };
            b.gain_skill_points(i, sp, SpSource::Init, SpGainOptions::IGNORE_LOCK);
        }
    }
}

fn skill_hit(b: &mut Battle, i: usize, j: usize, amount: f64, off_target: bool, path: DamagePath) {
    let mut hit = DamageEvent::classified(
        Some(i), DamageType::Phys, amount,
        path,
        AttackType::Normal,
    );
    hit.is_skill = true;
    hit.off_target = off_target;
    hit.tags = vec!["skill"];
    b.deal_damage(j, hit);
}

fn second_segment(b: &mut Battle, i: usize, deployment: u32) {
    let a = &b.actors()[i];
    let Some(c) = a.unit_config::<Chongyue>() else {
        return;
    };
    if !a.alive || a.hidden || a.deployment() != deployment {
        return;
    }
    let targets = b.enemies_on_tiles(
        EnemyTiles::Relative {
            origin: a.tile(),
            facing: a.direction(),
            grid: &c.s2_grid,
        },
        TileCoverage::Collider,
        true,
    );
    let amount = a.attack() * c.s2_down_scale;
    let duration = c.mark_duration;
    settle(b, i);
    // Lock the lifted targets before removing any levitation or dealing damage.
    let lifted: Vec<_> = targets
        .into_iter()
        .filter(|&j| b.actors()[j].flag(Flag::Levitate))
        .collect();
    for j in lifted {
        let target = b.actor_mut(j);
        let lifting: Vec<_> = target
            .buffs()
            .iter()
            .filter(|buff| buff.flags["levitate"] == true)
            .map(|buff| buff.seq)
            .collect();
        for seq in lifting {
            target.remove_by_seq(seq);
        }
        if target.alive {
            skill_hit(b, i, j, amount, false, DamagePath::Melee);
            mark(b, i, j, duration);
        }
    }
    settle(b, i);
}

// S2 chooses its targets at the start of the cast.
fn whisk_targets(b: &mut Battle, i: usize) {
    let a = &b.actors()[i];
    let Some(c) = a.unit_config::<Chongyue>() else {
        return;
    };
    let limit = c.s2_targets;
    let mut targets = b.enemies_on_tiles(
        EnemyTiles::Relative {
            origin: a.tile(),
            facing: a.direction(),
            grid: &c.s2_grid,
        },
        TileCoverage::Collider,
        true,
    );
    b.sort_enemy_targets(i, &mut targets, None);
    // those with the mark first, and among equals the blocked ones
    targets.sort_by_key(|&j| (!has_mark(b, j), b.actors()[j].blocker().is_none()));
    targets.truncate(limit);
    b.set_spell_targets(i, targets);
}

// Lands on the spell, on the targets still alive. The second attack follows.
fn whisk(b: &mut Battle, i: usize) {
    let a = &b.actors()[i];
    let Some(c) = a.unit_config::<Chongyue>() else {
        return;
    };
    let amount = a.attack() * c.scale;
    for j in b.spell_targets(i) {
        if b.actors()[j].alive {
            let lift = has_mark(b, j);
            skill_hit(b, i, j, amount, false, DamagePath::Melee);
            if lift && b.actors()[j].alive {
                b.apply_status(Some(i), j, StatusEvent::new(Status::Levitate, LEVITATE));
            }
        }
    }
    let deployment = b.actors()[i].deployment();
    b.after_effect(SECOND_DELAY, false, move |b| {
        second_segment(b, i, deployment)
    });
}

fn toggle_aspd(b: &mut Battle, i: usize) {
    let a = &b.actors()[i];
    let Some(c) = a.unit_config::<Chongyue>().filter(|c| c.aspd != 0.) else {
        return;
    };
    let want = a.alive && !a.hidden && a.hp_ratio() + 1e-9 >= c.aspd_hp;
    let has = a.buffs().iter().any(|buff| buff.key == ASPD);
    if want && !has {
        let aspd = c.aspd;
        b.actor_mut(i).put(Buff::new(ASPD, json!({"aspd": aspd})));
    } else if !want && has {
        b.actor_mut(i).remove(ASPD);
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.on_deploy.on(0, false, |b, i, _| {
        if b.actors()[i].unit_config::<Chongyue>().is_some() {
            *state(b, i) = State::default();
            b.set_base_attack_range(i, None);
            toggle_aspd(b, i);
        }
    });
    h.on_battle_start.on(0, false, |b| {
        for i in b.initial_roster() {
            toggle_aspd(b, i);
        }
    });
    // The check of the mode, then the skill's own cast, in that order.
    h.install_unit.on(0, false, |b, i| {
        if b.actors()[i].unit_config::<Chongyue>().is_none() {
            return;
        }
        b.hooks_mut().on_tick.on_owned(i, 0, false, |b, _| {
            let Some(i) = b.hook_owner() else { return };
            toggle_aspd(b, i);
            let a = &b.actors()[i];
            if charged(b, i)
                && a.can_act()
                && !a.active
                && !a.flag(Flag::Silence)
                && b.skill_ready(i)
                && !b.attack_range_candidates(i).is_empty()
            {
                b.activate_ready_skill(i, SkillActivation::StoredCharge);
            }
        });
    });
    h.on_damage_hit.from_kit::<Chongyue>(0, false, |b, j, d| {
        if let Some(i) = d.source {
            let a = &b.actors()[i];
            if let Some(c) = a.unit_config::<Chongyue>() {
                if c.mark_scale != 1. && b.actors()[j].is_enemy() && marked(b, i, j) {
                    d.multiplier *= c.mark_scale;
                }
            }
        }
    });
    h.on_damage_taken.from_kit::<Chongyue>(0, false, |b, j, d, _| {
        let Some(i) = d.source else { return };
        let a = &b.actors()[i];
        let Some(c) = a.unit_config::<Chongyue>() else {
            return;
        };
        let target = &b.actors()[j];
        if !target.is_enemy() {
            return;
        }
        if !target.alive || target.hp() <= 0. {
            if d.is_skill {
                state(b, i).refund = Some(true);
            }
        } else if d.is_attack()
            && !d.is_skill
            && !d.tags.contains(&"hpLoss")
            && d.kind != DamageType::Element
        {
            let (chance, duration) = (c.mark_chance, c.mark_duration);
            // A random number is drawn even when the probability is 1.
            if chance > 0. && b.rng_draw() < chance {
                mark(b, i, j, duration);
            }
        }
    });
    h.on_skill_open.on(0, false, |b, i, skill| {
        if b.actors()[i].unit_config::<Chongyue>().is_none() {
            return;
        }
        state(b, i).refund = Some(false);
        match &*skill.id {
            S1 => {
                let full = b.actors()[i].charged_cast();
                state(b, i).full_cast = full;
            }
            S2 => whisk_targets(b, i),
            _ => {}
        }
    });
    h.on_skill_spell.on(0, false, |b, i, skill| {
        if b.actors()[i].unit_config::<Chongyue>().is_none() {
            return;
        }
        match &*skill.id {
            S2 => whisk(b, i),
            // As the cast takes effect, the skill counts it; the charge switches the mode and marks it as ready
            S3 => {
                let s = state(b, i);
                if !s.charging {
                    s.casts += 1;
                } else if !s.changed {
                    s.changed = true;
                    b.set_base_attack_range(i, Some(X6));
                }
            }
            _ => {}
        }
    });
    // Skill end: before the skill's mods are removed and the skill-end listeners (a bond's SP refund)
    // run.
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        let a = &b.actors()[i];
        let Some(c) = a.unit_config::<Chongyue>() else {
            return;
        };
        let threshold = c.casts_to_awaken;
        let third_skill = a.skill_definition().is_some_and(|s| s.id == S3);
        state(b, i).full_cast = false;
        settle(b, i);
        // The check after the skill
        if third_skill && b.actors()[i].alive && !b.actors()[i].hidden {
            let s = state(b, i);
            if s.changed {
                s.charged = true;
            } else if s.casts + 1 >= threshold {
                s.charging = true;
            }
        }
    });
    h.on_before_attack.on(0, false, |b, i, _, skill, profile| {
        let a = &b.actors()[i];
        if let Some(c) = a.unit_config::<Chongyue>() {
            if !skill && changed(b, i) {
                profile.hits = 2;
            } else if skill && a.content().get::<State>().is_some_and(|s| s.full_cast) {
                profile.hits = c.hits;
            }
        }
    });
    h.on_attack_hit.on(0, false, |b, i, j, impact| {
        if !impact.is_skill() || !charged(b, i) {
            return;
        }
        let Some(c) = b.actors()[i].unit_config::<Chongyue>() else {
            return;
        };
        let amount = b.actors()[i].attack() * c.scale;
        let center = b.actors()[j].position();
        if b.actors()[j].alive {
            skill_hit(b, i, j, amount, false, DamagePath::Ranged);
        }
        for target in b.foes_overlapping_circle(center, SPLASH) {
            let a = &b.actors()[target];
            if target != j && a.alive && !a.is_flying() && !a.flag(Flag::Untargetable) {
                skill_hit(b, i, target, amount, true, DamagePath::Ranged);
            }
        }
    });
    h.on_attack.on(0, false, |b, i, _, skill, _| {
        if !skill && changed(b, i) {
            b.gain_skill_points(i, 1., SpSource::Init, SpGainOptions::IGNORE_LOCK);
        }
    });
}
