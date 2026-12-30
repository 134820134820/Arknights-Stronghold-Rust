use simcore_engine::engine::Beat;
use simcore_engine::engine::Cadence;
use super::*;
use serde_json::json;
use simcore_engine::engine::{
    AttackType, Battle, Buff, DamageEvent, Flag, HealOptions, SkippedDamageFilter,
    StaticEnemy, TileCoverage,
};
use simcore_model::grid::Tile;

const S1: &str = "skchr_etlchi_1";
const S2: &str = "skchr_etlchi_2";
const S3: &str = "skchr_etlchi_3";
const CANDLE: &str = "etlchi:candle";
const CANDLE_MIN_ATK: f64 = 0.35;
const CANDLE_OFFSET: f64 = 0.35;
/// The 3 x 3 tiles (x-4) around a sickle bearer.
fn sickle_foes(b: &Battle, bearer: usize) -> Vec<usize> {
    let (r, c) = b.actors()[bearer].tile();
    let around: Vec<_> = (r - 1..=r + 1).flat_map(|y| (c - 1..=c + 1).map(move |x| (y, x))).collect();
    b.field_foes()
        .filter(|(_, a)| a.is_area_target() && a.overlaps_tiles(&around, TileCoverage::Occupied))
        .map(|(j, _)| j)
        .collect()
}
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
    elapsed: Beat,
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
        unit.profile.take_enemy_buff = Some(CANDLE);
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

// Each tick of 萃血 deals a fixed amount of arts damage.
fn dot_tick(battle: &mut Battle, target: usize, buff: &Buff) {
    let Some(ticker) = buff.ticker else { return };
    let source = ticker.data as usize;
    let Some(config) = battle.actors()[source].unit_config::<Entlechia>() else {
        return;
    };
    let mut event = DamageEvent::classified(
        Some(source), DamageType::Arts, config.dot,
        DamagePath::NotApplicable,
        AttackType::Buff,
    );
    event.tags = vec!["talent", "dot"];
    battle.deal_damage(target, event);
}

fn steal_key(source: usize) -> String {
    format!("etlchi:steal:{}", source + 1)
}

// 萃血: a new hit extends the periodic damage without resetting its clock, and steals max HP. What one enemy
// loses is capped, and so is her own gain, however many enemies it comes from.
fn steal(battle: &mut Battle, source: usize, target: usize, config: Entlechia) {
    let target_actor = &battle.actors()[target];
    let candle = candle(battle, target).is_some();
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
                new.ticker = Some(Cadence::delayed(config.dot_interval).ticker(source as f64, dot_tick));
                new
            });
        dot.left = dot.left.max(config.dot_duration);
        battle.actor_mut(target).put(dot);
    }
    if candle {
        return;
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
        .map(|(i, _)| i)
        .min_by(|&i, &j| b.newest_order(i, j));
    b.actor_mut(owner)
        .content_mut()
        .insert(Some(Sickles { other, elapsed: Beat::default() }));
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
    if !state.elapsed.advance(dt, Cadence::delayed(config.interval)) {
        return;
    }
    // The minimum interval exceeds a frame, so a tick can emit only one pulse per carrier.
    for carrier in [Some(owner), state.other].into_iter().flatten() {
        let a = &b.actors()[carrier];
        if !a.alive || a.hidden {
            continue;
        }
        let air = a.flag(Flag::Liftoff);
        for target in sickle_foes(b, carrier) {
            if air || !b.actors()[target].is_flying() {
                let amount = b.actors()[owner].attack() * config.scale;
                let mut hit = DamageEvent::classified(
                    Some(owner), DamageType::Phys, amount,
                    DamagePath::NotApplicable,
                    AttackType::Normal,
                );
                hit.is_skill = true;
                hit.tags = vec!["skill", "bloodSickle"];
                b.deal_damage(target, hit);
            }
        }
    }
}

/// Choose the tile nearest the enemy, then nearest the caster, then first in range order.
fn candle_tile(b: &Battle, owner: usize, enemy: usize, tiles: &[Tile]) -> Option<Tile> {
    let steps = |i: usize, (row, col): Tile| {
        let (r, c) = b.actors()[i].tile();
        (row - r).abs() + (col - c).abs()
    };
    tiles.iter().copied().min_by_key(|&tile| (steps(enemy, tile), steps(owner, tile)))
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
    let tiles: Vec<_> =
        b.range_tiles_of(owner).filter(|&tile| b.battlefield().inside(tile)).collect();
    for original in targets.into_iter().take(config.count) {
        let Some((row, col)) = candle_tile(b, owner, original, &tiles) else {
            return;
        };
        let mut aside = |at: i32| f64::from(at) + (b.rng_draw() * 2. - 1.) * CANDLE_OFFSET;
        let at = (aside(col), aside(row));
        let target = b.actor_mut(original);
        let (def, res) = target.defenses();
        let request = StaticEnemy {
            key: &config.key,
            at,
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
        let mut buff = Buff::new(CANDLE, Value::Null);
        buff.flags = json!({"untargetable": true, "unblockable": true, "noMove": true});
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

fn hit(b: &mut Battle, target: usize, damage: &mut DamageEvent) {
    let Some(c) = candle(b, target).filter(|c| Some(c.owner) == b.hook_owner()) else {
        return;
    };
    if Some(c.owner) != damage.source {
        damage.cancel = true;
        return;
    }
    if damage.attack_type != AttackType::Buff
        && matches!(damage.kind, DamageType::Phys | DamageType::Arts)
    {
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
        .from_unit(owner, 0, false, |b, source, target, hit, _| {
            // Skill and splash damage can steal from
            if hit.attack_type != AttackType::Buff
                && hit.kind != DamageType::Element
                && !hit.tags.contains(&"hpLoss")
                && b.actors()[target].is_field_enemy()
                && !b.actors()[target].is_device()
                && b.actors()[target].alive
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
    hooks.on_fatal.on_owned(owner, fatal_order::UNDEADABLE, false, |b, unit, _, _, outcome| {
        let a = &b.actors()[unit];
        if b.hook_owner() == Some(unit) && !a.content().get::<TalentState>().is_some_and(|state| state.reborn) {
            outcome.hold();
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
    let owns_candle = |b: &Battle, owner, target| candle(b, target).is_some_and(|c| c.owner == owner);
    hooks.on_damage_hit.to_owned_targets(owner, owns_candle, -20, false, hit);
    hooks
        .on_damage_taken
        .to_owned_targets(owner, owns_candle, 0, false, |b, target, hit, amount| {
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
}
