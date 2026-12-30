use super::*;
use serde_json::json;
use simcore_engine::engine::{
    AttackType, Attr, Battle, Buff, DamageEvent, Flag,
};
use std::collections::BTreeMap;

const S1: &str = "skchr_qiubai_1";
const S2: &str = "skchr_qiubai_2";
const S3: &str = "skchr_qiubai_3";
const SNOW: &str = "qiubai:snow";
const FEATHER: &str = "qiubai_skill_1[aoe]";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

#[derive(Debug, Clone, Copy)]
struct Qiubai {
    skill: &'static str,
    gap_key: &'static str,
    gap: f64,
    both: f64,
    module_scale: f64,
    first_bind: f64,
    bind_chance: f64,
    bind_time: f64,
    crowd_count: usize,
    crowd_speed: f64,
    feather_time: f64,
    feather_scale: f64,
    sword_start: f64,
    sword_end: f64,
    wind: f64,
    wind_time: f64,
    stance_time: f64,
    snow_speed: f64,
    snow_cap: usize,
}

#[derive(Debug, Default)]
struct QiubaiState {
    seen: BTreeMap<usize, u32>,
    snow: usize,
    stance: bool,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let sd = &d["skill"];
    let bb = &sd["bb"];
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    let tb = &d["traitBb"];
    let v = |k, fallback| n(bb, k, fallback);
    match skill.id.as_str() {
        S1 => {
            skill.kind = SkillKind::Instant;
            skill.attack.enabled = true;
            skill.attack.ignore_ranged_scale = true;
            skill.attack.ranged_scale_at_launch = true;
        }
        S2 => {
            skill.range = grid(&sd["rangeGrid"]);
            skill.attack.enabled = skill.range.is_some();
            skill.channelled = true;
        }
        S3 => {
            skill.range = grid(&sd["rangeGrid"]);
            // S3 attacks two additional targets.
            skill.max_targets = Some(3);
            attack_bonus(skill, bb);
            skill.attack.enabled = true;
            skill.attack.damage = Some(DamageType::Arts);
            skill.attack.ignore_ranged_scale = true;
            skill.attack.ranged_scale_at_launch = true;
        }
        _ => unreachable!(),
    }
    let upgraded = num(&t0["atk_scale_t"]);
    unit.kit_config = Some(std::sync::Arc::new(Qiubai {
        skill: SKILLS.iter().find(|&&id| id == skill.id).unwrap(),
        gap_key: if upgraded.is_some() {
            "qiubai_e_002_t[damage]"
        } else {
            "qiubai_talent_1[damage]"
        },
        gap: upgraded.unwrap_or_else(|| n(t0, "atk_scale", 0.)),
        both: if upgraded.is_some() {
            n(t0, "value", 1.)
        } else {
            1.
        },
        module_scale: n(tb, "atk_scale_m", 0.),
        first_bind: n(t1, "duration_advanced", 0.),
        bind_chance: n(t1, "prob", 0.),
        bind_time: n(t1, "duration", 0.),
        crowd_count: n(t0, "cnt", 0.) as usize,
        crowd_speed: n(t0, "attack_speed", 0.),
        feather_time: v("duration", 2.),
        feather_scale: v("aoe_scale", 1.),
        sword_start: v("sword_begin_atk_scale", 1.),
        sword_end: v("sword_end_atk_scale", 1.),
        wind: v("atk", 0.),
        wind_time: v("sword_end_duration", 0.),
        stance_time: skill.duration,
        snow_speed: v("attack_speed", 0.),
        snow_cap: v("max_stack_cnt", 0.) as usize,
    }));
    unit.install_owned_hooks = Some(install_qiubai);
    Ok(())
}

fn damage(
    b: &mut Battle,
    i: usize,
    j: usize,
    kind: DamageType,
    scale: f64,
    tags: Vec<&'static str>,
    attack_type: AttackType,
    path: DamagePath,
) {
    let power = b.actors()[i].s.atk * scale;
    let mut d = if attack_type == AttackType::Addition {
        DamageEvent::from_value(i, kind, power, path, attack_type)
    } else {
        DamageEvent::classified(Some(i), kind, power, path, attack_type)
    };
    d.is_skill = attack_type != AttackType::Addition;
    d.tags = tags;
    b.deal_damage(j, d);
}

fn schedule_gap(b: &mut Battle, i: usize, j: usize, c: Qiubai) {
    let mut pending = Buff::new(c.gap_key, Value::Null);
    pending.source = Some(i);
    let seq = b.actors()[j].assign_buff_seq(&mut pending);
    b.actor_mut(j).put(pending);
    b.after_effect(0.1, false, move |b| {
        let t = &b.actors()[j];
        if !t
            .buffs()
            .iter()
            .any(|buf| buf.key == c.gap_key && buf.seq == seq)
        {
            return;
        }
        b.actor_mut(j).remove(c.gap_key);
        let t = &b.actors()[j];
        let sluggish = t
            .buffs()
            .iter()
            .any(|buff| buff.key == "sluggish");
        let bound = t.flag(Flag::Bind) || t.buffs().iter().any(|buff| buff.key == "bind");
        if t.alive && t.hp() > 0. && (sluggish || bound) {
            damage(
                b,
                i,
                j,
                DamageType::Arts,
                c.gap * if sluggish && bound { c.both } else { 1. },
                vec!["talent", "qiubai:gap"],
                AttackType::Addition,
                DamagePath::NotApplicable,
            );
        }
    });
}

fn calculate(b: &mut Battle, i: usize, j: usize, _: &mut DamageEvent) {
    let Some(c) = b.actors()[i].unit_config::<Qiubai>().copied() else {
        return;
    };
    let t = &b.actors()[j];
    if !t.is_enemy() || !t.alive || t.hp() <= 0. {
        return;
    }
    if c.gap > 0. {
        schedule_gap(b, i, j, c);
    }
    let first = if c.first_bind > 0. {
        let seq = b.actors()[i].deployment();
        b.actor_mut(i)
            .content_mut()
            .get_or_default::<QiubaiState>()
            .seen
            .insert(j, seq)
            != Some(seq)
    } else {
        false
    };
    if first {
        b.status(i, j, Status::Bind, c.first_bind);
    } else if c.bind_chance > 0. && b.rng_draw() < c.bind_chance {
        b.status(i, j, Status::Bind, c.bind_time);
    }
}

fn module_addition(b: &mut Battle, i: usize, j: usize, d: &mut DamageEvent) {
    if d.tags.contains(&"lord:rider") {
        return;
    }
    let Some(c) = b.actors()[i].unit_config::<Qiubai>() else {
        return;
    };
    let target = &b.actors()[j];
    if target.is_enemy() && target.alive && target.hp() > 0. {
        damage(
            b,
            i,
            j,
            DamageType::Arts,
            c.module_scale,
            vec!["module", "addition", "lord:rider"],
            AttackType::Addition,
            DamagePath::NotApplicable,
        );
    }
}

/// S1: the bind, and beside it a burst after the same `duration`: when its time is up, or at once if the bearer
/// dies, whether or not she still stands. A bearer that cannot be bound does not burst.
fn feather(b: &mut Battle, i: usize, j: usize, c: Qiubai) {
    if !b.status(i, j, Status::Bind, c.feather_time) {
        return;
    }
    let mut buff = Buff::new(FEATHER, Value::Null);
    buff.source = Some(i);
    buff.left = c.feather_time;
    buff.independent_limit = Some(usize::MAX);
    buff.on_expire = Some(burst);
    b.actor_mut(j).put(buff);
}

/// Radius, in tiles, of the burst around the enemy that bears the feather.
const FEATHER_RADIUS: f64 = 1.7;

fn burst(b: &mut Battle, j: usize, feather: &Buff) {
    let i = feather.source.unwrap();
    if !b.actors()[i].alive {
        return;
    }
    let scale = b.actors()[i].unit_config::<Qiubai>().unwrap().feather_scale;
    let (x, y) = b.actors()[j].position();
    for target in 0..b.actors().len() {
        let a = &b.actors()[target];
        let (dx, dy) = (a.x - x, a.y - y);
        if a.is_area_target() && !a.stealthed() && dx * dx + dy * dy <= FEATHER_RADIUS * FEATHER_RADIUS + 1e-9 {
            let kind = AttackType::Splash;
            damage(b, i, target, DamageType::Arts, scale, vec!["skill"], kind, DamagePath::NotApplicable);
        }
    }
}

const WIND: &str = "qiubai:wind";
const SPLIT_CLIP: f64 = 1.1666666;
const SPLIT_SLUGGISH: f64 = 1.2;

fn state(b: &mut Battle, i: usize) -> &mut QiubaiState {
    b.actor_mut(i).content_mut().get_or_default::<QiubaiState>()
}

/// The final cut lands before the ATK bonus expires.
fn open_stance(b: &mut Battle, i: usize) {
    let c = *b.actors()[i].unit_config::<Qiubai>().unwrap();
    state(b, i).stance = true;
    b.hold_active_skill_time(i, c.stance_time);
    b.actor_mut(i).put(Buff::new(WIND, json!({"atkPct": c.wind})));
    let deployment = b.actors()[i].deployment();
    b.after_effect(c.wind_time, false, move |b| {
        let a = &b.actors()[i];
        if !a.alive || a.deployment() != deployment {
            return;
        }
        for j in b.range_targets_in_index_order(i, true) {
            damage(b, i, j, DamageType::Phys, c.sword_end, vec!["skill"], AttackType::Normal, DamagePath::Ranged);
        }
        b.actor_mut(i).remove(WIND);
    });
}

fn install_qiubai(b: &mut Battle, i: usize) {
    let c = *b.actors()[i].unit_config::<Qiubai>().unwrap();
    if c.crowd_count != 0 && c.crowd_speed != 0. {
        b.hold_aura_on(i, Watch::ANYONE, move |b| {
            let on = b.actors()[i].alive && b.range_has(i, false, c.crowd_count);
            b.hold_stats(i, "qiubai:crowd", on.then(|| [(Attr::Aspd, c.crowd_speed)]));
        });
    }
    let h = b.hooks_mut();
    h.on_damage_calculate.from_unit(i, 0, false, calculate);
    if c.module_scale > 0. {
        h.on_damage_calculate.from_unit(i, 0, false, module_addition);
    }
    h.on_attack_buffs.on_owned(i, 0, false, |b, i, j, impact| {
        if b.hook_owner() != Some(i) {
            return;
        }
        if !impact.is_skill() || !b.actors()[j].alive {
            return;
        }
        if let Some(c) = b.actors()[i]
            .unit_config::<Qiubai>()
            .copied()
            .filter(|c| c.skill == S1)
        {
            feather(b, i, j, c);
        }
    });
    if c.skill == S1 {
        h.on_death_context.on_owned(i, 0, false, |b, j, _, _, _| {
            let owner = b.hook_owner();
            let ours = |f: &Buff| f.key == FEATHER && f.source == owner;
            while let Some(feather) = b.actors()[j].buffs().iter().find(|f| ours(f)).cloned() {
                b.actor_mut(j).remove_by_seq(feather.seq);
                burst(b, j, &feather);
            }
        });
    }
    h.on_skill_open.on_owned(i, 0, false, |b, i, k| {
        if b.hook_owner() != Some(i) {
            return;
        }
        if k.id == S3 {
            b.actor_mut(i)
                .content_mut()
                .get_or_default::<QiubaiState>()
                .snow = 0;
        } else if k.id == S2 {
            // S2 chooses its targets at the start of the cast.
            let targets = b.range_targets_in_index_order(i, true);
            b.set_spell_targets(i, targets);
            state(b, i).stance = false;
            let (deployment, cast) = (b.actors()[i].deployment(), b.actors()[i].skill_casts());
            b.after_effect(SPLIT_CLIP, false, move |b| {
                let a = &b.actors()[i];
                if a.alive && a.active && a.deployment() == deployment && a.skill_casts() == cast {
                    open_stance(b, i);
                }
            });
        }
    });
    // The cut lands on the spell, on the targets still alive.
    h.on_skill_spell.on_owned(i, 0, false, |b, i, k| {
        if b.hook_owner() != Some(i) {
            return;
        }
        if k.id == S2 {
            let c = *b.actors()[i].unit_config::<Qiubai>().unwrap();
            for j in b.spell_targets(i) {
                if !b.actors()[j].alive {
                    continue;
                }
                b.status(i, j, Status::Sluggish, SPLIT_SLUGGISH);
                damage(
                    b,
                    i,
                    j,
                    DamageType::Arts,
                    c.sword_start,
                    vec!["skill"],
                    AttackType::Normal,
                    DamagePath::Melee,
                );
            }
        }
    });
    // S2: sluggish on ground enemies in range while the skill runs. It is held each frame and gone the frame an
    // enemy leaves or the skill ends.
    if c.skill == S2 {
        h.on_tick.watch(i, Watch::ANYONE, |b, _| {
            let i = b.hook_owner().unwrap();
            let a = &b.actors()[i];
            let stance = a.content().get::<QiubaiState>().is_some_and(|s| s.stance);
            let on = a.alive && !a.hidden && a.active && stance;
            let inside = b.aura_foes(i, "qiubai:s2", on, |e| !e.is_target_free() && !e.is_flying());
            let enemies: Vec<usize> = (0..b.actors().len()).filter(|&j| b.actors()[j].is_enemy()).collect();
            b.lease_timed_status(i, enemies, Status::Sluggish, |_, j| inside.contains(&j));
        });
    }
    h.on_before_skill_cleanup.on_owned(i, 0, false, |b, i| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let a = &b.actors()[i];
        let Some(c) = a.unit_config::<Qiubai>().copied() else {
            return;
        };
        if c.skill == S2 {
            state(b, i).stance = false;
        }
        if c.skill == S3 {
            b.actor_mut(i).remove(SNOW);
        }
    });
    // Apply the S3 attack-speed stack at attack end, after the strike.
    h.on_attack_end.on_owned(i, 0, false, |b, i| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let a = &b.actors()[i];
        let Some(c) = a
            .unit_config::<Qiubai>()
            .copied()
            .filter(|c| a.active && c.skill == S3)
        else {
            return;
        };
        let a = b.actor_mut(i);
        let st = a.content_mut().get_or_default::<QiubaiState>();
        if st.snow < c.snow_cap {
            st.snow += 1;
            let speed = st.snow as f64 * c.snow_speed;
            a.put(Buff::new(SNOW, json!({"aspd":speed})));
        }
    });
}
