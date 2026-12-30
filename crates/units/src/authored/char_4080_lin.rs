use super::*;
use simcore_engine::engine::{Beat, Cadence};
use serde_json::json;
use simcore_engine::engine::{EnemyTiles, TileCoverage};
use simcore_engine::engine::{SpGainOptions, SpSource, Battle, Buff, DamageEvent, Flag};

const S1: &str = "skchr_lin_1";
const S2: &str = "skchr_lin_2";
const S3: &str = "skchr_lin_3";
const GLASS: &str = "lin:glass";
const KEEP: &str = "lin:plxKeep";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

#[derive(Clone, Copy, Debug)]
struct Lin {
    shield: f64,
    burst: f64,
    stun: f64,
    regrow: f64,
    buffed_shield: f64,
    sluggish: f64,
    sp: f64,
    sp_chance: f64,
    keep_def: f64,
    keep_res: f64,
    damage_per_enemy: f64,
    enemy_cap: usize,
}

#[derive(Debug, Default)]
struct Shelter {
    allies: Vec<usize>,
    refresh: Beat,
}

#[derive(Debug, Default)]
struct Regrowth(Option<u64>);

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let talents = &d["namedTalents"];
    let glass = &talents[0]["bb"];
    let sp = &talents[1]["bb"];
    let traits = &d["traitBb"];
    let module = &d["moduleTalents"];
    match skill.id.as_str() {
        S1 => {
            skill.kind = SkillKind::Toggle;
            skill.attack.enabled = true;
            push_mod(&mut skill.mods, "atkPct", n(bb, "atk", 0.));
            push_mod(
                &mut skill.mods,
                "batPct",
                bat_mod(n(bb, "base_attack_time", 0.), unit.stats.bat, false),
            );
        }
        S2 => {
            skill.kind = SkillKind::Duration;
            push_mod(&mut skill.mods, "aspd", n(bb, "attack_speed", 0.));
            push_mod(&mut skill.mods, "taunt", n(bb, "taunt_level", 0.));
        }
        _ => {
            skill.kind = SkillKind::Duration;
            push_mod(&mut skill.mods, "atkPct", n(bb, "atk", 0.));
            skill.range = grid(&d["skill"]["rangeGrid"]);
        }
    }
    let shield = n(glass, "value", 200.);
    unit.kit_config = Some(std::sync::Arc::new(Lin {
        shield,
        burst: n(glass, "atk_scale", 1.),
        stun: n(glass, "stun", 1.),
        regrow: n(glass, "interval", 8.),
        buffed_shield: if skill.id == S3 {
            shield * n(bb, "talent_scale", 1.)
        } else {
            shield
        },
        sluggish: n(bb, "attack@sluggish", 0.),
        sp: n(sp, "sp", 0.),
        sp_chance: n(sp, "prob", 0.),
        keep_def: n(traits, "lin_e_002[buff].def", 0.),
        keep_res: n(traits, "lin_e_002[buff].magic_resistance", 0.),
        damage_per_enemy: n(module, "damage_scale", 0.),
        enemy_cap: n(module, "max_valid_stack_cnt", 5.).max(0.) as usize,
    }));
    Ok(())
}

fn threshold(battle: &Battle, source: usize, holder: usize, config: Lin) -> f64 {
    if source == holder && battle.actors()[source].active {
        config.buffed_shield
    } else {
        config.shield
    }
}

fn raise(battle: &mut Battle, source: usize, holder: usize, config: Lin) {
    let amount = threshold(battle, source, holder, config);
    let actor = battle.actor_mut(holder);
    actor.content_mut().get_or_default::<Regrowth>().0 = None;
    let mut buff = Buff::new(GLASS, json!({}));
    buff.source = Some(source);
    buff.set_absorption(amount);
    actor.put(buff);
}

fn refill(battle: &mut Battle, source: usize, holder: usize, config: Lin, mut buff: Buff) {
    buff.set_absorption(threshold(battle, source, holder, config));
    battle.actor_mut(holder).put(buff);
}

fn glass(battle: &Battle, holder: usize) -> Option<&Buff> {
    battle.actors()[holder]
        .buffs()
        .iter()
        .find(|buff| buff.key == GLASS)
}

fn burst(battle: &mut Battle, source: usize, holder: usize, config: Lin) {
    let victims = battle.enemies_on_tiles(
        EnemyTiles::Relative {
            origin: battle.actors()[holder].tile(),
            facing: battle.actors()[source].direction(),
            grid: &battle.unit_range(source),
        },
        TileCoverage::Collider,
        true,
    );
    for &enemy in &victims {
        if config.stun > 0. {
            battle.status(source, enemy, Status::Stun, config.stun);
        }
    }
    for enemy in victims {
        if battle.actors()[enemy].is_alive() && config.burst > 0. {
            let mut hit = DamageEvent::classified(
                Some(source),
                DamageType::Arts,
                battle.actors()[source].attack() * config.burst,
                DamagePath::NotApplicable,
                AttackType::Normal,
            );
            hit.tags.extend(["talent", GLASS]);
            battle.deal_damage(enemy, hit);
        }
    }
}

fn shatter(
    battle: &mut Battle,
    source: usize,
    holder: usize,
    config: Lin,
    buff: Buff,
    immediate: bool,
) {
    battle.actor_mut(holder).remove_by_seq(buff.seq);
    burst(battle, source, holder, config);
    if immediate {
        if battle.actors()[holder].is_alive() {
            raise(battle, source, holder, config);
        }
        return;
    }
    let deployment = battle.actors()[holder].deployment();
    battle
        .actor_mut(holder)
        .content_mut()
        .get_or_default::<Regrowth>()
        .0 = Some(buff.seq);
    battle.after_effect(config.regrow, false, move |battle| {
        let actor = &battle.actors()[holder];
        if actor.is_alive()
            && actor.deployment() == deployment
            && actor
                .content()
                .get::<Regrowth>()
                .and_then(|regrowth| regrowth.0)
                == Some(buff.seq)
            && glass(battle, holder).is_none()
        {
            raise(battle, source, holder, config);
        }
    });
}

fn drop_copy(battle: &mut Battle, holder: usize) {
    let actor = battle.actor_mut(holder);
    actor.remove(GLASS);
    actor.content_mut().get_or_default::<Regrowth>().0 = None;
}

/// Ground allies keep the effect after leaving range until the skill ends.
fn shelter_tick(battle: &mut Battle, source: usize, config: Lin) {
    let allies: Vec<_> = battle
        .actors()
        .iter()
        .enumerate()
        .filter_map(|(i, ally)| {
            (i != source
                && ally.is_alive()
                && !ally.is_enemy()
                && !ally.is_device()
                && !ally.is_hidden()
                && !ally.is_flying()
                && !ally.flag(Flag::Isolated)
                && battle.in_current_range(source, i))
            .then_some(i)
        })
        .collect();
    let mut held = std::mem::take(&mut battle.actor_mut(source).content_mut().get_or_default::<Shelter>().allies);
    held.retain(|&ally| battle.actors()[ally].is_alive());
    for ally in allies {
        if !held.contains(&ally) {
            held.push(ally);
            raise(battle, source, ally, config);
        }
    }
    battle.actor_mut(source).content_mut().get_or_default::<Shelter>().allies = held;
}

fn damaged(b: &mut Battle, holder: usize, event: &DamageEvent, amount: f64) {
    if event.kind == DamageType::Element || event.tags.contains(&"hpLoss") {
        return;
    }
    let Some(buff) = glass(b, holder).cloned() else {
        return;
    };
    let Some(source) = buff.source else { return };
    let Some(config) = b.actors()[source].unit_config::<Lin>().copied() else {
        return;
    };
    if buff.absorption() > 1e-9 || amount <= 0. {
        refill(b, source, holder, config, buff);
    } else if holder == source || b.actors()[source].is_alive() {
        shatter(b, source, holder, config, buff, false);
    }
}

pub(super) fn install(hooks: &mut Hooks) {
    // Apply the phalanx profession trait
    // before Lin's barrier when she deploys.
    hooks.install_unit.on(0, false, |b, i| {
        if b.actors()[i].unit_config::<Lin>().is_some() {
            b.hooks_mut().on_deploy.on_owned(i, 0, false, |b, i, _| {
                if b.hook_owner() == Some(i)
                    && let Some(config) = b.actors()[i].unit_config::<Lin>().copied()
                {
                    raise(b, i, i, config);
                }
            });
        }
    });
    hooks.on_damage_taken.on(50, false, damaged);
    // Every damage instance meets a full barrier, even when
    // the first hit causes another damage event before its
    // own settlement finishes. Refill after each instance
    // so the nested hit cannot inherit a depleted shield.
    hooks.on_damage_hit.on(0, false, |b, target, hit| {
        if hit.tags.contains(&"hpLoss") {
            return;
        }
        let Some(buff) = glass(b, target).cloned() else {
            return;
        };
        let Some(source) = buff.source else { return };
        let Some(config) = b.actors()[source].unit_config::<Lin>().copied() else {
            return;
        };
        // Refill only a barrier with strength left after fully absorbing the previous hit.
        // A barrier drained to zero breaks before the next damage instance can reach it.
        let absorption = buff.absorption();
        if absorption > 1e-9 && absorption + 1e-9 < threshold(b, source, target, config) {
            refill(b, source, target, config, buff);
        }
    });
    hooks.on_damage_landing.to_kit::<Lin>(0, false, |b, i, hit, _| {
        let a = &b.actors()[i];
        let Some(c) = a.unit_config::<Lin>().copied() else {
            return;
        };
        if a.is_alive()
            && !a.is_hidden()
            && c.sp > 0.
            && c.sp_chance > 0.
            && !hit.no_sp
            && b.rng_draw() < c.sp_chance
        {
            b.gain_skill_points(i, c.sp, SpSource::Talent, SpGainOptions::default());
        }
    });
    hooks.on_skill_open.on(0, false, |b, i, skill| {
        let Some(c) = b.actors()[i].unit_config::<Lin>().copied() else {
            return;
        };
        if skill.id == S3
            && let Some(buff) = glass(b, i).cloned()
        {
            refill(b, i, i, c, buff);
        }
        if skill.id == S2 {
            shelter_tick(b, i, c);
        }
    });
    hooks.on_skill_start.on(0, false, |b, i, _| {
        let Some(c) = b.actors()[i].unit_config::<Lin>().copied() else {
            return;
        };
        if c.keep_def != 0. || c.keep_res != 0. {
            b.actor_mut(i).put(Buff::new(
                KEEP,
                json!({"defPct":c.keep_def,"resFlat":c.keep_res}),
            ));
        }
    });
    hooks.on_skill_tick.on_kit::<Lin>(|b, i, skill| {
        let dt = b.dt();
        if skill.id == S2
            && let Some(c) = b.actors()[i].unit_config::<Lin>().copied()
        {
            let state = b.actor_mut(i).content_mut().get_or_default::<Shelter>();
            if state.refresh.advance(dt, Cadence::delayed(0.1)) {
                shelter_tick(b, i, c);
            }
        }
    });
    hooks.on_skill_end.on(0, false, |b, i, _| {
        let Some(c) = b.actors()[i].unit_config::<Lin>().copied() else {
            return;
        };
        if c.buffed_shield != c.shield
            && let Some(buff) = glass(b, i).cloned()
        {
            refill(b, i, i, c, buff);
        }
        let state = std::mem::take(b.actor_mut(i).content_mut().get_or_default::<Shelter>());
        for ally in state.allies {
            drop_copy(b, ally);
        }
        b.actor_mut(i).remove(KEEP);
    });
    hooks.on_attack_buffs.on(0, false, |b, i, target, impact| {
        if impact.is_skill()
            && b.actors()[target].is_alive()
            && let Some(c) = b.actors()[i]
                .unit_config::<Lin>()
                .filter(|c| c.sluggish > 0.)
        {
            b.status(i, target, Status::Sluggish, c.sluggish);
        }
    });
    hooks
        .on_skill_attack_performed
        .on(0, false, |b, i, targets| {
            let Some(c) = b.actors()[i]
                .unit_config::<Lin>()
                .copied()
                .filter(|c| c.buffed_shield != c.shield)
            else {
                return;
            };
            if targets
                .iter()
                .any(|&j| b.actors()[j].is_enemy() && !b.actors()[j].is_alive())
            {
                if let Some(buff) = glass(b, i).cloned() {
                    shatter(b, i, i, c, buff, true);
                } else {
                    raise(b, i, i, c);
                }
            }
        });
    hooks.on_damage_hit.from_kit::<Lin>(0, false, |b, target, hit| {
        let Some(i) = hit.source else { return };
        let Some(c) = b.actors()[i]
            .unit_config::<Lin>()
            .filter(|c| c.damage_per_enemy > 0.)
        else {
            return;
        };
        if !b.actors()[target].is_enemy() || hit.kind == DamageType::Element {
            return;
        }
        let count = b
            .actors()
            .iter()
            .enumerate()
            .filter(|(j, e)| {
                e.is_enemy() && e.is_alive() && !e.is_hidden() && b.body_in_current_range(i, *j)
            })
            .take(c.enemy_cap)
            .count();
        hit.multiplier *= 1. + c.damage_per_enemy * count as f64;
    });
}
