use simcore_engine::engine::Beat;
use simcore_engine::engine::Cadence;
use super::*;
use simcore_engine::engine::DamageEvent;
use simcore_engine::{
    engine::{Battle, Buff, Flag, Pull},
    math::hypot,
};
use simcore_model::unit_content::{CastHit, CastHold};

pub(super) const SKILLS: &[&str] = &["skchr_glady_1", "skchr_glady_2", "skchr_glady_3"];

#[derive(Clone, Copy, Debug)]
struct Gladiia {
    regen: f64,
    protection: f64,
    mass: f64,
    light_scale: f64,
    force: f64,
    drag: f64,
    drag_base: f64,
    far: f64,
    bonus_force: f64,
    interval: f64,
    pulls: usize,
    tornado_scale: f64,
    slow: f64,
    tornado: bool,
    /// Seconds the skill lasts at least: two base attack intervals and its duration.
    lasts: f64,
}

#[derive(Clone, Copy, Debug)]
struct Tornado {
    position: (f64, f64),
    elapsed: Beat,
    pulls: usize,
}

/// Length of the opening clip.
const CHANT: f64 = 0.5;
/// The net's clips: its throw, the length of the closing clip, and that of both together.
const NET_THROW: f64 = 11. / 30.;
const NET_END: f64 = 35. / 30.;
const NET_CLIPS: f64 = 1.8;
/// Seconds after the throw at which the net closes and is gone.
const NET_CLOSES: f64 = 0.3;
const NET_LIVES: f64 = 1.3;

#[derive(Debug, Default)]
struct Cast(Option<Tornado>);

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let raw = &d["skill"];
    let bb = &raw["bb"];
    let tb = &d["traitBb"];
    let mb = &d["moduleTalents"];
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    let tornado = skill.id == SKILLS[2];
    match skill.id.as_str() {
        "skchr_glady_1" => {
            skill.kind = instant_kind(skill.charges);
            skill.attack.enabled = true;
            skill.attack.attack_scale = Some(n(bb, "atk_scale", 1.5));
        }
        "skchr_glady_2" => {
            skill.range = grid(&raw["rangeGrid"]);
            skill.target_priority = Some(TargetPriority::Blocked);
            let bat = if unit.stats.bat == 0.0 {
                1.0
            } else {
                unit.stats.bat
            };
            bat_layered(
                &d["skill"],
                &mut skill.mods,
                (n(bb, "base_attack_time", 0.0) / bat).max(-0.9),
            );
            skill.max_targets = Some(n(bb, "attack@max_target", 2.0).floor().max(1.0) as usize);
            skill.attack.enabled = true;
            skill.attack.attack_scale = Some(n(bb, "attack@atk_scale", 1.35));
        }
        _ => {}
    }
    let interval = n(bb, "interval", 1.5).max(0.1);
    unit.kit_config = Some(std::sync::Arc::new(Gladiia {
        regen: n(t0, "hp_recovery_per_sec_by_max_hp_ratio", 0.025),
        protection: 1.0 - n(t0, "damage_resistance", 0.25),
        mass: n(t1, "value", 3.0),
        light_scale: n(t1, "atk_scale", 1.3),
        force: n(
            bb,
            "force",
            n(bb, "attack@force", if tornado { 0.0 } else { 1.0 }),
        ),
        drag: n(tb, "value", 0.0),
        drag_base: n(tb, "dist", 1.0).max(1e-6),
        far: n(mb, "skill@range_radius", n(mb, "attack@range_radius", 0.0)),
        bonus_force: n(mb, "skill@delta_force", n(mb, "attack@delta_force", 0.0)),
        interval,
        pulls: (n(bb, "hit_duration", 9.0) / interval + 1e-9)
            .floor()
            .max(0.0) as usize
            + 1,
        tornado_scale: n(bb, "atk_scale", 0.85),
        slow: (1.0 + n(bb, "move_speed", -0.5)).max(0.0),
        tornado,
        lasts: 2.0 * unit.stats.bat + skill.duration,
    }));
    unit.install_owned_hooks = Some(install_gladiia);
    Ok(())
}

const RUPTURE: &str = "glady:rupture";
const RUPTURE_INTERVAL: f64 = 0.066;
const RUPTURE_MAX_STEP: f64 = 4.;

/// How far a dragged enemy has come since the drag last hurt it.
#[derive(Clone, Copy, Debug, Default)]
struct Drag {
    source: usize,
    per_tile: f64,
    at: (f64, f64),
    moved: f64,
    acc: Beat,
}

fn drag(battle: &mut Battle, unit: usize, target: usize, config: Gladiia, pull: Pull) {
    battle.pull_enemy(unit, target, pull);
    if config.drag <= 0. {
        return;
    }
    let dt = battle.dt();
    let e = battle.actor_mut(target);
    if e.buffs().iter().any(|buff| buff.key == RUPTURE) {
        return;
    }
    let at = e.position();
    e.content_mut().insert(Drag { source: unit, per_tile: config.drag / config.drag_base, at, ..Default::default() });
    let mut buff = Buff::new(RUPTURE, serde_json::Value::Null);
    buff.source = Some(unit);
    buff.ticker = Some(Cadence::delayed(dt).ticker(0., drag_tick));
    e.put(buff);
}

fn drag_tick(battle: &mut Battle, target: usize, _: &Buff) {
    let dt = battle.dt();
    let e = battle.actor_mut(target);
    let at = e.position();
    let (unbalanced, pulled) = (e.is_unbalanced(), e.is_pulled());
    let drag = e.content_mut().get_or_default::<Drag>();
    drag.moved += hypot(at.0 - drag.at.0, at.1 - drag.at.1);
    drag.at = at;
    let mut moved = 0.;
    if drag.acc.advance(dt, Cadence::delayed(RUPTURE_INTERVAL)) || !pulled {
        moved = std::mem::take(&mut drag.moved);
    }
    let Drag { source, per_tile, .. } = *drag;
    if !pulled {
        e.remove(RUPTURE);
    }
    if unbalanced && moved > 0. && moved <= RUPTURE_MAX_STEP {
        battle.deal_damage(target, rupture(source, per_tile * moved));
    }
}

fn pull_self(battle: &mut Battle, unit: usize, target: usize, config: Gladiia) {
    let a = &battle.actors()[unit];
    let t = &battle.actors()[target];
    let far = config.far > 0.0
        && config.bonus_force > 0.0
        && hypot(t.x - a.x, t.y - a.y) > config.far + 1e-9;
    let force = config.force + if far { config.bonus_force } else { 0.0 };
    let pull = Pull { lets_go: config.tornado, ..Pull::hook(force, battle.front(unit)) };
    drag(battle, unit, target, config, pull);
}

fn tornado_tick(battle: &mut Battle, unit: usize, config: Gladiia) {
    let dt = battle.dt();
    let Some(mut tornado) = battle.actors()[unit]
        .content
        .get::<Cast>()
        .and_then(|cast| cast.0)
    else {
        return;
    };
    let targets = battle.foes_overlapping_circle(tornado.position, 1.5);
    if tornado.elapsed.at_frame_start(dt, Cadence::immediate(config.interval)) {
        tornado.pulls += 1;
        for target in targets {
            let mut slow = Buff::new(&slow_key(unit), serde_json::json!({"moveMul": config.slow}));
            slow.source = Some(unit);
            slow.left = config.interval;
            battle.actor_mut(target).put(slow);
            if tornado.pulls < config.pulls && battle.actors()[target].alive {
                let amount = battle.actors()[unit].s.atk * config.tornado_scale;
                battle.deal_skill_damage(
                    unit, target, DamageType::Arts, amount,
                    DamagePath::Ranged,
                    AttackType::Normal,
                );
            }
            let pull = Pull { contact: false, ..Pull::draw(config.force, tornado.position, 0.5) };
            drag(battle, unit, target, config, pull);
        }
    }
    if tornado.pulls < config.pulls {
        battle.actor_mut(unit).content_mut().get_or_default::<Cast>().0 = Some(tornado);
    } else {
        drop_tornado(battle, unit);
    }
}

/// Throws the net at the tornado's place, if she can attack at this moment. No control interrupts the cast. A stun
/// before the throw stops the clip, which plays anew once the stun is over; after one attack interval the net leaves
/// in any case.
fn cast_net(battle: &mut Battle, unit: usize, position: (f64, f64), config: Gladiia) {
    if cannot_attack(battle, unit) {
        return;
    }
    let throw = CastHit::Channel {
        t: NET_THROW,
        ends: NET_CLIPS,
        timeout: CastHold::Time(None),
    };
    let dt = battle.dt();
    let frame = battle.frame();
    let interval = battle.actors()[unit].interval();
    let mut left = interval;
    let mut frames = throw.delay(frame, left);
    let deployment = battle.actors()[unit].deployment();
    battle.schedule_periodic(Cadence::delayed(dt), Some(unit), move |battle| {
        let actor = &battle.actors()[unit];
        if !actor.alive || actor.deployment() != deployment {
            return false;
        }
        left -= dt;
        if actor.flag(Flag::Stun) && left > 1e-9 {
            frames = throw.delay(frame, left);
            return true;
        }
        frames -= 1;
        if frames > 0 {
            return true;
        }
        // Once the net is gone the skill waits for the closing clip, at most for the rest of the interval or 1 s.
        let end = NET_END * (interval / NET_CLIPS).min(1.);
        let (mut rest, mut age) = (left, 0);
        let closes = battle.frame().wait(NET_CLOSES as f32);
        let lives = battle.frame().wait(NET_LIVES as f32);
        battle.schedule_periodic(Cadence::delayed(dt), Some(unit), move |battle| {
            let actor = &battle.actors()[unit];
            if !actor.alive || actor.deployment() != deployment {
                return false;
            }
            let stunned = actor.flag(Flag::Stun);
            rest -= dt;
            age += 1;
            if stunned || actor.flag(Flag::Silence) || age == lives {
                let most = rest.max(1.);
                battle.hold_active_skill_time(unit, if stunned { most } else { end.min(most) });
                return false;
            }
            battle.hold_active_skill_time(unit, 2. * dt);
            if age == closes {
                for target in battle.foes_overlapping_circle(position, 1.0) {
                    pull_self(battle, unit, target, config);
                }
            }
            true
        });
        false
    });
}

fn own_tornado_ends(battle: &mut Battle, i: usize) {
    if battle.hook_owner() == Some(i) {
        drop_tornado(battle, i);
    }
}

fn slow_key(unit: usize) -> String {
    format!("glady:slow:{}", unit + 1)
}

fn drop_tornado(battle: &mut Battle, unit: usize) {
    battle.actor_mut(unit).content_mut().get_or_default::<Cast>().0 = None;
    let key = slow_key(unit);
    for j in 0..battle.actors().len() {
        if battle.actors()[j].buffs().iter().any(|f| f.key == key) {
            battle.actor_mut(j).remove(&key);
        }
    }
}

fn install_gladiia(battle: &mut Battle, unit: usize) {
    let config = *battle.actors()[unit].unit_config::<Gladiia>().unwrap();
    if config.tornado {
        let hooks = battle.hooks_mut();
        hooks.on_before_skill_cleanup.on_owned(unit, 0, false, own_tornado_ends);
        hooks.on_death.on_owned(unit, 0, false, own_tornado_ends);
    }
    battle.hold_aura_on(unit, Watch::ANYONE, move |battle| {
        let mut hunters = Vec::new();
        if battle.actors()[unit].alive {
            let seat = battle.actors()[unit].field_seat();
            hunters = battle
                .active_pieces()
                .filter(|(_, a)| {
                    a.field_seat() == seat
                        && matches!(
                            a.character_id(),
                            Some(
                                "char_263_skadi"
                                    | "char_143_ghost"
                                    | "char_218_cuttle"
                                    | "char_474_glady"
                                    | "char_1023_ghost2"
                                    | "char_4145_ulpia"
                            )
                        )
                })
                .map(|(i, _)| i)
                .collect();
        }
        battle.lease_on(&hunters, "glady:tide", unit, config.regen, || {
            serde_json::json!({"hpRegenRatio":config.regen})
        });
    });
    let hooks = battle.hooks_mut();
    hooks
        .on_damage_hit
        .on_owned(unit, 0, false, |battle, target, damage| {
            let Some(source) = damage.source else { return };
            let from = &battle.actors()[source];
            let to = &battle.actors()[target];
            if from
                .enemy_definition()
                .is_some_and(|e| e.tags.iter().any(|tag| tag == "seamonster"))
                && matches!(damage.kind, DamageType::Phys | DamageType::Arts)
                && to.buffs.iter().any(|b| b.key == "glady:tide")
            {
                let unit = battle.hook_owner().unwrap();
                if let Some(config) = battle.actors()[unit].unit_config::<Gladiia>() {
                    damage.multiplier *= config.protection;
                }
            }
        });
    hooks
        .on_damage_hit
        .from_unit(unit, 0, false, |battle, unit, target, damage| {
            let to = &battle.actors()[target];
            // Against enemies at or below the weight limit,
            // scale incoming attack strength before defence or
            // resistance. The tornado also receives the bonus.
            if let Some(config) = battle.actors()[unit].unit_config::<Gladiia>() {
                if to.is_enemy() && to.mass() <= config.mass {
                    damage.amount *= config.light_scale;
                }
            }
        });
    hooks
        .on_attack_hit
        .on_owned(unit, 0, false, |battle, unit, target, impact| {
            if battle.hook_owner() != Some(unit) {
                return;
            }
            if let Some(config) = battle.actors()[unit].unit_config::<Gladiia>().copied() {
                if !config.tornado && impact.is_skill() && battle.actors()[target].alive {
                    pull_self(battle, unit, target, config);
                }
            }
        });
    // The tornado comes as the skill starts.
    hooks
        .on_skill_spell
        .on_owned(unit, 0, false, |battle, unit, skill| {
            let dt = battle.dt();
            if battle.hook_owner() != Some(unit) {
                return;
            }
            let Some(config) = battle.actors()[unit]
                .unit_config::<Gladiia>()
                .filter(|c| c.tornado)
                .copied()
            else {
                return;
            };
            let farthest = Some(TargetPriority::Farthest);
            let furthest = battle.current_range_targets(unit, true, false, farthest, 1).first().copied();
            let tornado = furthest.map(|target| Tornado {
                position: battle.actors()[target].position(),
                elapsed: Beat::default(),
                pulls: 0,
            });
            battle
                .actor_mut(unit)
                .content_mut()
                .get_or_default::<Cast>()
                .0 = tornado;
            if let Some(target) = furthest {
                battle.status(unit, target, Status::Bind, skill.duration);
            }
            battle.hold_active_skill_time(unit, config.lasts);
            if let Some(Tornado { position, .. }) = tornado {
                let deployment = battle.actors()[unit].deployment();
                battle.after_effect(CHANT + dt + skill.duration, false, move |battle| {
                    let actor = &battle.actors()[unit];
                    if actor.alive && actor.deployment() == deployment {
                        cast_net(battle, unit, position, config);
                    }
                });
            }
        });
    hooks
        .on_skill_tick
        .for_unit(unit, |battle, unit, _| {
            if let Some(config) = battle.actors()[unit]
                .unit_config::<Gladiia>()
                .filter(|c| c.tornado)
                .copied()
            {
                tornado_tick(battle, unit, config);
            }
        });
}

fn rupture(source: usize, amount: f64) -> DamageEvent {
    let mut hit = DamageEvent::classified(
        Some(source),
        DamageType::Arts,
        amount,
        DamagePath::NotApplicable,
        AttackType::Buff,
    );
    hit.is_skill = true;
    hit
}

#[test]
fn rupture_classification() {
    let hit = rupture(1, 10.);
    assert_eq!(
        (hit.path, hit.attack_type),
        (DamagePath::NotApplicable, AttackType::Buff),
    );
}
