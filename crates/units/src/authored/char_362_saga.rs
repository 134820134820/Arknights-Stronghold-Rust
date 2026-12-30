use simcore_engine::engine::{Beat, Cadence};
use super::*;
use serde_json::json;
use simcore_engine::engine::{Actor, Attr, Battle, Buff, DamageEvent, SpGainOptions, SpSource};

const S1: &str = "skcom_charge_cost[3]";
const S2: &str = "skchr_saga_2";
const S3: &str = "skchr_saga_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];
const CROSS: &[[i32; 2]] = &[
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

#[derive(Debug)]
struct Saga {
    life: f64,
    speed: f64,
    sp: f64,
    resist_at: f64,
    resist_time: f64,
    dodge: f64,
    regen: f64,
    bonus_below: f64,
    bonus_damage: f64,
    s2_grid: Option<Range>,
    scale: f64,
    dp_interval: f64,
    dp_pulse: f64,
    dp_total: f64,
    extra_at: f64,
}

#[derive(Debug, Default)]
struct Cast {
    recovered: bool,
    low_hp: Vec<usize>,
    elapsed: Beat,
    dp: f64,
    until: f64,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    let module = &d["moduleTalents"];
    let trait_bb = &d["traitBb"];
    unit.profile.skip_enemy_buff = Some(DYING);
    let (atk, def) = (n(trait_bb, "atk", 0.), n(trait_bb, "def", 0.));
    if atk != 0. || def != 0. {
        unit.talents.push(Talent::WhileBlocking {
            key: "trait:saga:block".into(),
            mods: vec![("atkPct".into(), atk), ("defPct".into(), def)],
        });
    }
    if skill.id == S3 {
        attack_bonus(skill, bb);
        push_mod(
            &mut skill.mods,
            "batPct",
            (n(bb, "base_attack_time", 0.) / unit.stats.bat).max(-0.9),
        );
        skill.range_extend = Some(n(bb, "ability_range_forward_extend", 0.) as i32);
        skill.attack.hit_all_blocked = Some(true);
    } else {
        skill.kind = instant_kind(skill.charges);
        if skill.id == S1 {
            skill.rule = SkillTrigger::SpFull;
            skill.start.push(SkillStart::Dp(n(bb, "cost", 0.)));
        }
    }
    unit.kit_config = Some(std::sync::Arc::new(Saga {
        life: n(t0, "interval", 10.),
        speed: (1. + n(t0, "move_speed", -0.8)).max(0.),
        sp: n(t0, "sp", 0.),
        resist_at: n(t1, "hp_ratio", 0.),
        resist_time: n(t1, "duration", 0.),
        dodge: n(t1, "prob", 0.),
        regen: n(t1, "hp_recovery_per_sec_by_max_hp_ratio", 0.),
        bonus_below: n(module, "hp_ratio", 0.),
        bonus_damage: n(module, "damage_scale", 1.),
        s2_grid: grid(&d["skill"]["rangeGrid"]),
        scale: n(bb, "atk_scale", 1.),
        dp_interval: n(bb, "interval", 1.),
        dp_pulse: n(bb, "cost", 0.),
        dp_total: n(bb, "value", 0.),
        extra_at: n(bb, "attack@hp_ratio", 0.),
    }));
    Ok(())
}

fn dying(actor: &Actor) -> bool {
    actor.buffs().iter().any(|b| b.key == DYING)
}

fn finish_s2(b: &mut Battle, target: usize, buff: &Buff) {
    if b.actors()[target].alive && dying(&b.actors()[target]) {
        b.kill_wave_actor(target, buff.source);
        if b.actors()[target].alive {
            b.actor_mut(target).remove(DYING);
        }
    }
}

// S2 gives DP and chooses its targets at the start of the cast, and strikes at the spell point.
fn cleanse(b: &mut Battle, i: usize, scale: f64) {
    let amount = b.actors()[i].attack() * scale;
    for j in b.spell_targets(i) {
        if !b.actors()[j].alive {
            continue;
        }
        let mut hit = DamageEvent::classified(
            Some(i), DamageType::Phys, amount,
            DamagePath::Melee,
            AttackType::Normal,
        );
        hit.is_skill = true;
        hit.tags.push("saga:s2");
        b.deal_damage(j, hit);
        if b.actors()[j].alive {
            let mut buff = Buff::new("saga:s2check", Value::Null);
            buff.source = Some(i);
            buff.left = 0.7; // seconds the S2 check lasts
            buff.independent_limit = Some(99);
            buff.on_expire = Some(finish_s2);
            b.actor_mut(j).put(buff);
        }
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.on_deploy.on(0, false, |b, i, _| {
        if b.actors()[i].unit_config::<Saga>().is_some() {
            b.actor_mut(i).content_mut().insert(Cast::default());
        }
    });
    h.on_fatal.on(fatal_order::DAMAGE, false, |b, target, hit, _, outcome| {
        if b.actors()[target].is_enemy()
            && hit
                .source
                .is_some_and(|i| b.actors()[i].unit_config::<Saga>().is_some())
        {
            *outcome = Fatal::Averted;
        }
    });
    h.on_damage_hit.from_kit::<Saga>(0, false, |b, target, hit| {
        if let Some(config) = hit.source.and_then(|i| b.actors()[i].unit_config::<Saga>())
            && b.actors()[target].is_enemy()
            && b.actors()[target].hp_ratio() <= config.bonus_below
        {
            hit.multiplier *= config.bonus_damage;
        }
    });
    h.on_damage_taken.from_kit::<Saga>(0, false, |b, j, hit, _| {
        let target = &b.actors()[j];
        if let Some((i, config)) = hit
            .source
            .and_then(|i| b.actors()[i].unit_config::<Saga>().map(|c| (i, c)))
            && hit.kind != DamageType::Element
            && target.is_enemy()
            && !target.is_boss()
            && target.alive
            && target.hp() <= 1.
            && !dying(target)
        {
            let (life, speed) = (config.life, config.speed);
            apply_dying(b, i, j, life, speed);
        }
    });
    h.install_unit.on(0, false, |b, j| {
        if b.actors()[j].unit_config::<Saga>().is_some() {
            b.hooks_mut().on_hp_tick(j, |b, j, ratio| {
                let target = &b.actors()[j];
                if let Some(c) = target.unit_config::<Saga>()
                    && ratio <= c.resist_at + 1e-9
                    && c.resist_time > 0.
                    && !target
                        .content()
                        .get::<Cast>()
                        .is_some_and(|state| state.recovered)
                {
                    let mut buff = Buff::new(
                        "talent:saga:qingming",
                        json!({"dodgePhys":c.dodge,"hpRegenRatio":c.regen}),
                    );
                    buff.left = c.resist_time;
                    let target = b.actor_mut(j);
                    target.content_mut().get_or_default::<Cast>().recovered = true;
                    target.put(buff);
                }
            });
        }
    });
    h.on_kill_victim.on(0, false, |b, killer, j| {
        let Some(killer) = killer.filter(|&i| !b.actors()[i].is_enemy()) else {
            return;
        };
        if let Some(sp) = b.actors()[j]
            .buffs()
            .iter()
            .find(|buff| buff.key == DYING)
            .and_then(|buff| buff.source)
            .and_then(|i| b.actors()[i].unit_config::<Saga>())
            .map(|c| c.sp)
        {
            b.gain_skill_points(killer, sp, SpSource::Talent, SpGainOptions::default());
        }
    });
    h.on_skill_open.on(0, false, |b, i, skill| {
        let Some(c) = b.actors()[i].unit_config::<Saga>() else {
            return;
        };
        if skill.id == S2 {
            let shape = c.s2_grid.clone();
            let dp = c.dp_pulse;
            b.add_dp(i, dp);
            // S2 strikes at most 6 enemies.
            let targets = b.grid_targets(i, shape.as_deref().unwrap_or(CROSS), true);
            b.set_spell_targets(i, targets.into_iter().take(6).collect());
        } else if skill.id == S3 {
            let until = b.time() + skill.duration;
            let state = b.actor_mut(i).content_mut().get_or_default::<Cast>();
            state.elapsed.reset();
            state.dp = 0.;
            state.until = until;
        }
    });
    h.on_skill_spell.on(0, false, |b, i, skill| {
        if skill.id == S2
            && let Some(scale) = b.actors()[i].unit_config::<Saga>().map(|c| c.scale)
        {
            cleanse(b, i, scale);
        }
    });
    h.on_skill_tick.on_kit::<Saga>(|b, i, skill| {
        let dt = b.dt();
        let Some(c) = b.actors()[i]
            .unit_config::<Saga>()
            .filter(|_| skill.id == S3)
        else {
            return;
        };
        let (interval, pulse, total) = (c.dp_interval, c.dp_pulse, c.dp_total);
        if interval <= 0. || pulse <= 0. {
            return;
        }
        let state = b.actor_mut(i).content_mut().get_or_default::<Cast>();
        let mut gained = 0.;
        for _ in 0..state.elapsed.advance_many(dt, Cadence::delayed(interval), 8) {
            if state.dp + pulse > total + 1e-9 {
                break;
            }
            state.dp += pulse;
            gained += pulse;
        }
        if gained > 0. {
            b.add_dp(i, gained);
        }
    });
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        let dt = b.dt();
        let a = &b.actors()[i];
        if let Some(c) = a.unit_config::<Saga>()
            && a.alive
            && a.skill_definition().is_some_and(|s| s.id == S3)
            && let Some(state) = a.content().get::<Cast>()
            && b.time() + dt + 1e-9 >= state.until
            && state.dp < c.dp_total - 1e-9
        {
            b.add_dp(i, c.dp_total - state.dp);
        }
    });
    h.on_before_attack.on(-100, false, |b, i, targets, _, _| {
        let a = &b.actors()[i];
        if let Some(c) = a.unit_config::<Saga>()
            && a.active
            && a.skill_definition().is_some_and(|s| s.id == S3)
        {
            let low = targets
                .iter()
                .copied()
                .filter(|&j| b.actors()[j].is_enemy() && b.actors()[j].hp_below(c.extra_at))
                .collect();
            b.actor_mut(i).content_mut().get_or_default::<Cast>().low_hp = low;
        }
    });
    h.on_attack.on(0, false, |b, i, _, _, _| {
        if b.actors()[i].unit_config::<Saga>().is_none() {
            return;
        }
        for j in std::mem::take(&mut b.actor_mut(i).content_mut().get_or_default::<Cast>().low_hp) {
            if !b.actors()[j].alive || dying(&b.actors()[j]) {
                continue;
            }
            let a = &b.actors()[i];
            let mut hit = b.unit_attack(i).damage(
                DamageType::Phys, a.attack() * a.mul(Attr::AtkScaleMul),
                DamagePath::NotApplicable,
                AttackType::Normal,
            );
            hit.tags = vec!["skill", "saga:s3"];
            b.deal_damage(j, hit);
        }
    });
}

const DYING: &str = "saga:dying";

#[derive(Debug)]
struct Dying {
    until: f64,
    hidden: bool,
}

fn apply_dying(
    battle: &mut Battle,
    source: usize,
    target: usize,
    life: f64,
    speed: f64,
) {
    if battle.actors()[target].buffs().iter().any(|b| b.key == "cripple1") {
        return;
    }
    let until = battle.time() + life;
    let actor = battle.actor_mut(target);
    let hidden = actor.is_hidden();
    actor.content_mut().insert(Dying { until, hidden });
    let mut buff = Buff::new(DYING, json!({"moveMul":speed,"hpRegen":-1.0e9}));
    buff.flags = json!({"unblockable":true,"healFree":true,"noHeal":true});
    buff.source = Some(source);
    buff.ticker = Some(Cadence::each_frame().ticker(0., tick_dying));
    actor.put(buff);
}

fn tick_dying(battle: &mut Battle, j: usize, _: &Buff) {
    let now = battle.time();
    let actor = battle.actor_mut(j);
    let hidden = actor.is_hidden();
    let Some(state) = actor.content_mut().get_mut::<Dying>() else {
        return;
    };
    if !hidden && (state.hidden || now + 1e-9 >= state.until) {
        battle.knock_out(j);
    } else {
        state.hidden = hidden;
    }
}
