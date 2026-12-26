use super::*;
use serde_json::json;
use simcore_engine::engine::{
    AttackType, Battle, Buff, BuffTicker, DamageEvent, Flag, HealOptions, SkippedDamageFilter,
    StaticEnemy,
};
use simcore_model::math::hypot;

const S1: &str = "skchr_etlchi_1";
const S2: &str = "skchr_etlchi_2";
const S3: &str = "skchr_etlchi_3";
const CANDLE_MIN_ATK: f64 = 0.35;
const SICKLE_RADIUS: f64 = 1.5;
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

#[derive(Clone, Debug)]
struct Entlechia {
    steal: f64,
    steal_cap: f64,
    dot: f64,
    dot_duration: f64,
    dot_interval: f64,
    reborn_threshold: f64,
    reborn_heal: f64,
    reborn_resistance: f64,
    sickle: Option<SickleSkill>,
    candles: Option<CandleSkill>,
}

#[derive(Clone, Copy, Debug)]
struct SickleSkill {
    interval: f64,
    scale: f64,
}

#[derive(Clone, Copy, Debug)]
struct Sickles {
    other: Option<usize>,
    elapsed: f64,
}

#[derive(Clone, Debug)]
struct CandleSkill {
    key: String,
    count: usize,
    hp_scale: f64,
    def_scale: f64,
    res_scale: f64,
}

#[derive(Clone, Copy, Debug)]
struct Candle {
    owner: usize,
    original: usize,
}

#[derive(Debug, Default)]
struct Cast {
    candles: Vec<usize>,
}

#[derive(Default, Debug)]
struct TalentState {
    stolen: f64,
    reborn: bool,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    data: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let first = &data["namedTalents"][0]["bb"];
    let second = &data["namedTalents"][1]["bb"];
    let bb = &data["skill"]["bb"];
    let candles = if skill.id == S1 {
        skill.kind = instant_kind(skill.charges);
        skill.attack.enabled = true;
        skill.attack.attack_scale = Some(n(bb, "atk_scale", 1.));
        skill.attack.hits = Some(2);
        None
    } else if skill.id == S2 {
        skill.kind = SkillKind::Duration;
        skill.attack.no_attack = true;
        None
    } else {
        skill.kind = SkillKind::Duration;
        skill.range = grid(&data["skill"]["rangeGrid"]);
        push_mod(&mut skill.mods, "atkPct", n(bb, "atk", 0.));
        push_mod(&mut skill.mods, "aspd", n(bb, "attack_speed", 0.));
        let key = data["namedTalents"][2]["bbStr"]["take_extra_enemy_key"]
            .as_str()
            .unwrap_or("enemy_5601_entlec")
            .to_owned();
        Some(CandleSkill {
            key,
            count: n(bb, "attack@max_target", 3.).max(1.) as usize,
            hp_scale: n(bb, "attack@max_hp_scale", 0.6),
            def_scale: n(bb, "attack@def_scale", 1.),
            res_scale: n(bb, "attack@magic_resistance_scale", 1.),
        })
    };
    if let Some(TraitBehavior::Reaper { heal, .. }) = unit.profile.trait_behavior {
        // Periodic damage does not trigger the trait's self-heal.
        unit.profile.trait_behavior = Some(TraitBehavior::Reaper {
            heal,
            ignore_buff_damage: true,
        });
    }
    unit.kit_config = Some(std::sync::Arc::new(Entlechia {
        steal: n(first, "attack@steal_hp", 0.),
        steal_cap: n(first, "attack@steal_hp_max", 0.),
        dot: n(first, "magic_value", 0.),
        dot_duration: n(first, "dot_duration", 5.), // 萃血
        dot_interval: n(first, "interval", 1.), // 萃血
        reborn_threshold: n(second, "hp_ratio", 0.),
        reborn_heal: n(second, "etlchi_t_2[heal].hp_ratio", 0.),
        reborn_resistance: n(second, "damage_resistance", 0.),
        // The interval is at least 0.1 s, which bounds the hits per tick.
        sickle: (skill.id == S2).then(|| SickleSkill {
            interval: n(bb, "interval", 0.5).max(0.1),
            scale: n(bb, "atk_scale", 0.),
        }),
        candles,
    }));
    unit.install_owned_hooks = Some(install_entlechia);
    Ok(())
}

// 萃血: each tick deals a fixed amount of arts damage that counts as periodic, not as an attack.
fn dot_tick(battle: &mut Battle, target: usize, buff: &Buff) {
    let Some(ticker) = buff.ticker else { return };
    let source = ticker.data as usize;
    let Some(config) = battle.actors()[source].unit_config::<Entlechia>() else {
        return;
    };
    let event = DamageEvent::from_tags(
        Some(source),
        DamageType::Arts,
        config.dot,
        vec!["talent", "dot"],
    );
    battle.deal_damage(target, event);
}

fn steal_key(source: usize) -> String {
    format!("etlchi:steal:{}", source + 1)
}

// 萃血: a new hit extends the periodic damage without resetting its clock, and steals max HP. What one enemy
// loses is capped, and so is her own gain, however many enemies it comes from.
fn steal(battle: &mut Battle, source: usize, target: usize, config: Entlechia) {
    let target_actor = &battle.actors()[target];
    if config.dot > 0. {
        let key = format!("etlchi:dot:{}", source + 1);
        let mut dot = target_actor
            .buffs()
            .iter()
            .find(|buff| buff.key == key)
            .cloned()
            .unwrap_or_else(|| {
                let mut new = Buff::new(&key, Value::Null);
                new.left = config.dot_duration;
                new.ticker = Some(BuffTicker {
                    interval: config.dot_interval,
                    acc: 0.,
                    data: source as f64,
                    tick: dot_tick,
                });
                new
            });
        dot.left = dot.left.max(config.dot_duration);
        battle.actor_mut(target).put(dot);
    }
    let target_actor = &battle.actors()[target];
    let stolen = battle.actors()[source]
        .content()
        .get::<TalentState>()
        .map_or(0., |state| state.stolen);
    let key = steal_key(source);
    let prior = target_actor
        .buffs()
        .iter()
        .find(|buff| buff.key == key)
        .map_or(0., |buff| -n(buff.mods(), "hpFinal", 0.));
    let amount = config.steal.min(config.steal_cap - prior);
    if amount <= 0. {
        return;
    }
    battle.actor_mut(target).put(Buff::new(&key, json!({"hpFinal": -(prior + amount)})));
    let actor = battle.actor_mut(source);
    actor.content_mut().get_or_default::<TalentState>().stolen = stolen + amount;
    actor.put(Buff::new("etlchi:gain", json!({"hpFinal": (stolen + amount).min(config.steal_cap)})));
}

// 重盈: one heal per deployment, on falling to the HP threshold.
fn reborn(battle: &mut Battle, unit: usize) {
    let actor = &battle.actors()[unit];
    let Some(config) = actor.unit_config::<Entlechia>().cloned() else {
        return;
    };
    if !actor.alive
        || actor.hidden
        || actor.hp() <= 0.
        || actor.hp_ratio() > config.reborn_threshold + 1e-9
        || actor
            .content()
            .get::<TalentState>()
            .is_some_and(|state| state.reborn)
    {
        return;
    }
    let heal = actor.max_hp() * config.reborn_heal;
    battle
        .actor_mut(unit)
        .content_mut()
        .get_or_default::<TalentState>()
        .reborn = true;
    // This percentage-of-max-HP heal bypasses ordinary healing restrictions.
    battle.heal_with_options(
        unit,
        unit,
        heal,
        HealOptions {
            ignore_heal_free: true,
            ..HealOptions::SELF
        },
    );
    if config.reborn_resistance > 0. {
        battle.actor_mut(unit).put(Buff::new(
            "etlchi:reborn",
            json!({"physTakenMul":1. - config.reborn_resistance}),
        ));
    }
}

fn candle(b: &Battle, target: usize) -> Option<Candle> {
    b.actors()[target].content().get::<Candle>().copied()
}

/// Also used by 缇缇 S3, which skips the 心烛 when it chains sleep.
pub(super) fn is_candle(b: &Battle, target: usize) -> bool {
    candle(b, target).is_some()
}

fn start_sickles(b: &mut Battle, owner: usize) {
    let (x, y) = b.actors()[owner].position();
    let other = b
        .actors()
        .iter()
        .enumerate()
        .filter(|&(i, a)| {
            i != owner
                && !a.is_enemy()
                && !a.device
                && a.alive
                && !a.hidden
                && a.hp() > 0.
                && !a.flag(Flag::Isolated)
                && b.low_ground(i)
        })
        .map(|(i, a)| {
            (
                i,
                b.foes_in_radius(a.position(), SICKLE_RADIUS).len(),
                hypot(a.x - x, a.y - y),
            )
        })
        .min_by(|a, b| b.1.cmp(&a.1).then(a.2.total_cmp(&b.2)).then(a.0.cmp(&b.0)))
        .map(|(i, _, _)| i);
    b.actor_mut(owner)
        .content_mut()
        .insert(Some(Sickles { other, elapsed: 0. }));
}

fn tick_sickles(b: &mut Battle, owner: usize, _: &SkillContent) {
    let dt = b.dt();
    let Some(config) = b.actors()[owner]
        .unit_config::<Entlechia>()
        .and_then(|c| c.sickle)
    else {
        return;
    };
    let Some(Some(state)) = b
        .actor_mut(owner)
        .content_mut()
        .get_mut::<Option<Sickles>>()
    else {
        return;
    };
    state.elapsed += dt;
    if state.elapsed < config.interval - 1e-9 {
        return;
    }
    // The minimum interval exceeds a frame, so a tick can emit only one pulse per carrier.
    state.elapsed -= config.interval;
    for carrier in [Some(owner), state.other].into_iter().flatten() {
        let a = &b.actors()[carrier];
        if !a.alive || a.hidden {
            continue;
        }
        let air = a.flag(Flag::Liftoff);
        for target in b.foes_in_radius(a.position(), SICKLE_RADIUS) {
            if air || !b.actors()[target].is_flying() {
                let amount = b.actors()[owner].attack() * config.scale;
                let mut hit = DamageEvent::new(Some(owner), DamageType::Phys, amount);
                hit.is_skill = true;
                hit.tags = vec!["skill", "bloodSickle"];
                b.deal_damage(target, hit);
            }
        }
    }
}

fn start(b: &mut Battle, owner: usize, skill: &SkillContent) {
    if b.actors()[owner].unit_config::<Entlechia>().is_none() {
        return;
    }
    if skill.id == S2 {
        start_sickles(b, owner);
        return;
    }
    if skill.id != S3 {
        return;
    }
    let Some(config) = b.actors()[owner]
        .unit_config::<Entlechia>()
        .and_then(|config| config.candles.clone())
    else {
        return;
    };
    let mut targets = b.range_targets_in_index_order(owner, true);
    targets.retain(|&i| candle(b, i).is_none());
    targets.sort_by(|&i, &j| {
        b.actors()[j]
            .hp()
            .total_cmp(&b.actors()[i].hp())
            .then(i.cmp(&j))
    });
    for original in targets.into_iter().take(config.count) {
        let target = b.actor_mut(original);
        let (def, res) = target.defenses();
        let request = StaticEnemy {
            key: &config.key,
            max_hp: (target.hp() * config.hp_scale).max(1.),
            defense: def * config.def_scale,
            resistance: res * config.res_scale,
        };
        let Some(i) = b.spawn_static_enemy(original, request) else {
            continue;
        };
        let actor = b.actor_mut(i);
        actor.content_mut().insert(Candle { owner, original });
        // The candle also filters skipped damage.
        actor.content_mut().insert(SkippedDamageFilter(|b, target, event| {
            candle(b, target).is_some_and(|c| Some(c.owner) == event.source)
        }));
        let mut buff = Buff::new("etlchi:candle", Value::Null);
        buff.flags = json!({"unblockable": true, "noMove": true});
        actor.put(buff);
        b.actor_mut(owner)
            .content_mut()
            .get_or_default::<Cast>()
            .candles
            .push(i);
    }
}

fn end(b: &mut Battle, owner: usize, _: bool) {
    if let Some(state) = b
        .actor_mut(owner)
        .content_mut()
        .get_mut::<Option<Sickles>>()
    {
        *state = None;
    }
    let Some(runtime) = b.actor_mut(owner).content_mut().get_mut::<Cast>() else {
        return;
    };
    for i in std::mem::take(&mut runtime.candles) {
        b.knock_out(i);
    }
}

// Other allies cannot keep a candle as target: it is replaced.
fn redirect(b: &mut Battle, source: usize, targets: &mut Vec<usize>) {
    let owner = b.hook_owner().unwrap();
    if source == owner
        || b.actors()[source].is_enemy()
        || !targets
            .iter()
            .any(|&i| candle(b, i).is_some_and(|c| c.owner == owner))
    {
        return;
    }
    let old = std::mem::take(targets);
    for &target in &old {
        let original = candle(b, target)
            .filter(|c| c.owner == owner)
            .map(|c| c.original);
        if let Some(i) = original {
            if b.actors()[i].is_alive() && !targets.contains(&i) && !old.contains(&i) {
                targets.push(i);
            }
        } else if !targets.contains(&target) {
            targets.push(target);
        }
    }
}

// Only the owner can damage a candle. Hits by anyone else are cancelled before mitigation.
fn hit(b: &mut Battle, target: usize, damage: &mut DamageEvent) {
    let Some(c) = candle(b, target).filter(|c| Some(c.owner) == b.hook_owner()) else {
        return;
    };
    if Some(c.owner) != damage.source {
        damage.cancel = true;
        return;
    }
    if matches!(damage.kind, DamageType::Phys | DamageType::Arts) {
        let floor = b.actors()[c.owner].attack() * CANDLE_MIN_ATK;
        if b.mitigated_hit_amount(target, damage) < floor {
            damage.kind = DamageType::True;
            damage.amount = floor;
            damage.can_dodge = false;
        }
    }
}

pub(super) fn install(hooks: &mut Hooks) {
    hooks.on_skill_open.on(0, false, start);
    hooks.on_skill_end.on(0, false, end);
    hooks.on_skill_tick.on_kit::<Entlechia>(tick_sickles);
}

fn install_entlechia(b: &mut Battle, owner: usize) {
    let hooks = b.hooks_mut();
    // As she leaves her gain goes, and with it the losses derived from it: every enemy has its own again.
    hooks.on_death.on_owned(owner, 0, false, |b, unit| {
        if b.hook_owner() == Some(unit) {
            let key = steal_key(unit);
            for j in 0..b.actors().len() {
                if b.actors()[j].buffs().iter().any(|buff| buff.key == key) {
                    b.actor_mut(j).remove(&key);
                }
            }
        }
    });
    hooks.on_deploy.on_owned(owner, 0, false, |b, unit, _| {
        if b.hook_owner() == Some(unit) {
            b.actor_mut(unit)
                .content_mut()
                .get_or_default::<TalentState>()
                .stolen = 0.;
        }
    });
    hooks
        .on_damage_taken
        .on_owned(owner, 0, false, |b, target, hit, _| {
            let source = b.hook_owner().unwrap();
            // Skill and splash damage can steal from
            // a living enemy. Damage over time and
            // direct HP loss cannot. Exclude traps,
            // prop-like enemies and marked candles. In
            // particular the salt cannon cannot be stolen
            // from, and a candle passing HP loss to
            // its body does not trigger a second steal.
            if hit.source == Some(source)
                && hit.attack_type != AttackType::Buff
                && hit.kind != DamageType::Element
                && !hit.tags.contains(&"hpLoss")
                && b.actors()[target].is_field_enemy()
                && !b.actors()[target].is_device()
                && b.actors()[target].alive
                && candle(b, target).is_none()
            {
                let actor = &b.actors()[source];
                if !actor.hidden && actor.alive {
                    let config = actor.unit_config::<Entlechia>().unwrap().clone();
                    steal(b, source, target, config);
                }
            }
        });
    hooks.on_deploy.on_owned(owner, 0, false, |b, unit, _| {
        if b.hook_owner() == Some(unit) {
            b.actor_mut(unit)
                .content_mut()
                .get_or_default::<TalentState>()
                .reborn = false;
        }
    });
    hooks.on_hp_tick(owner, |b, i, _| reborn(b, i));
    hooks
        .on_element_hit
        .on_owned(owner, 0, false, |b, target, damage| {
            if candle(b, target)
                .is_some_and(|c| Some(c.owner) == b.hook_owner() && Some(c.owner) != damage.source)
            {
                damage.cancel = true;
            }
        });
    hooks
        .on_before_status
        .on_owned(owner, 0, false, |b, source, target, status| {
            if candle(b, target)
                .is_some_and(|c| Some(c.owner) == b.hook_owner() && Some(c.owner) != source)
            {
                status.cancel = true;
            }
        });
    hooks.on_damage_hit.on_owned(owner, -20, false, hit);
    hooks
        .on_damage_taken
        .on_owned(owner, 0, false, |b, target, hit, amount| {
            if amount > 0.
                && hit.kind != DamageType::Element
                && let Some(candle) = candle(b, target)
                && Some(candle.owner) == b.hook_owner()
                && b.actors()[candle.original].is_alive()
            {
                b.lose_hp(candle.original, amount, Some(candle.owner), &[]);
            }
        });
    // The kit registers its candle cleanup before the bond death listeners.
    hooks
        .on_death_context
        .on_owned(owner, 1, false, |b, original, _, _, _| {
            if !b.actors()[original].is_enemy() || candle(b, original).is_some() {
                return;
            }
            let owner = b.hook_owner().unwrap();
            let Some(cast) = b.actors()[owner].content().get::<Cast>() else {
                return;
            };
            for i in cast.candles.clone() {
                if b.actors()[i].is_alive() && candle(b, i).is_some_and(|c| c.original == original)
                {
                    b.knock_out(i);
                }
            }
        });
    hooks
        // Default attacks and S3 choose fresh targets for each strike.
        .on_select_attack_targets
        .on_owned(owner, 0, false, |b, source, targets| {
            redirect(b, source, targets);
        });
}
