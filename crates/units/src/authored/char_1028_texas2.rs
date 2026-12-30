use simcore_engine::engine::Cadence;
use super::*;
use serde_json::json;
use simcore_engine::engine::{
    AttackType, Attr, Battle, Buff, DamageEvent, Flag, HealOptions, SkillActivation,
    First,
};

const S1: &str = "skchr_texas2_1";
const S2: &str = "skchr_texas2_2";
const S3: &str = "skchr_texas2_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];
const SWORDPLAY: &str = "texas2:swordplay";
const MODULE: &str = "texas2:module";

#[derive(Clone, Debug)]
enum Cast {
    Drizzle {
        silence: f64,
        duration: f64,
        interval: f64,
        damage: f64,
    },
    Storm {
        scale: f64,
        res: f64,
        duration: f64,
    },
    Rain {
        burst: f64,
        stun: f64,
        interval: f64,
        targets: usize,
        scale: f64,
        brief_stun: f64,
    },
}

#[derive(Clone, Debug)]
struct Texas {
    cast: Cast,
    area: Range,
    heal: f64,
    aspd: f64,
    resistance: f64,
    module_atk: f64,
}

#[derive(Debug, Default)]
struct Deployment {
    killed: bool,
    pending: bool,
    opening: bool,
    rain: u64,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let raw = &d["skill"];
    let bb = &raw["bb"];
    let first = &d["namedTalents"][0]["bb"];
    let second = &d["namedTalents"][1]["bb"];
    let (duration, cast) = match skill.id.as_str() {
        S1 => {
            let silence = n(bb, "attack@silence", 5.);
            (
                11.,
                Cast::Drizzle {
                    silence,
                    duration: n(bb, "attack@texas2_s_1[dot].duration", silence),
                    interval: n(bb, "attack@texas2_s_1[dot].interval", 1.).max(0.1),
                    damage: n(bb, "attack@texas2_s_1[dot].dot_damage", 260.),
                },
            )
        }
        S2 => {
            skill.attack.hits = Some(2);
            (
                8.,
                Cast::Storm {
                    scale: n(bb, "atk_scale", 1.5),
                    res: n(bb, "magic_resistance", 0.),
                    duration: n(bb, "debuff_duration", 8.),
                },
            )
        }
        _ => (
            6.,
            Cast::Rain {
                burst: n(bb, "appear.atk_scale", 1.15),
                stun: n(bb, "appear.stun", 1.5),
                interval: n(bb, "texas2_s_3[sword].interval", 1.).max(0.1),
                targets: n(bb, "max_target", 2.).floor().max(1.) as usize,
                scale: n(bb, "atk_scale", 0.85),
                brief_stun: n(bb, "stun", 0.2),
            },
        ),
    };
    skill.activate_on_deploy = true;
    skill.duration = n(raw, "duration", duration);
    skill.sp_type = SpType::None;
    skill.cost = 0.;
    skill.rule = SkillTrigger::Never;
    let attack = if skill.id == S3 { 0. } else { n(bb, "atk", 0.) };
    push_mod(&mut skill.mods, "atkPct", n(first, "atk", 0.2) + attack);
    unit.kit_config = Some(std::sync::Arc::new(Texas {
        cast,
        area: grid(&raw["rangeGrid"])
            .filter(|g| !g.is_empty())
            .unwrap_or_else(|| {
                (-1..=1)
                    .flat_map(|r| (-1..=1).map(move |c| [r, c]))
                    .collect()
            }),
        heal: n(first, "hp_ratio", 1.),
        aspd: n(second, "attack_speed", 8.),
        resistance: n(second, "damage_resistance", 0.25),
        module_atk: n(&d["traitBb"], "atk", 0.),
    }));
    unit.install_owned_hooks = Some(install_texas);
    Ok(())
}

fn state(b: &mut Battle, i: usize) -> &mut Deployment {
    b.actor_mut(i).content_mut().get_or_default::<Deployment>()
}

fn attack(b: &Battle, i: usize) -> f64 {
    let a = &b.actors()[i];
    a.attack()
}

fn deal(
    b: &mut Battle,
    i: usize,
    j: usize,
    amount: f64,
    attack_type: AttackType,
    tag: &'static str,
    path: DamagePath,
) {
    let mut event = DamageEvent::classified(
        Some(i), DamageType::Arts, amount,
        path,
        attack_type,
    );
    event.tags = vec!["skill", tag];
    event.is_skill = true;
    b.deal_damage(j, event);
}

fn sword_rain(b: &mut Battle, i: usize, generation: u64) -> Option<()> {
    let actor = &b.actors()[i];
    if !actor.alive || !actor.active || state(b, i).rain != generation {
        return None;
    }
    let cfg = b.actors()[i].unit_config::<Texas>()?;
    let Cast::Rain {
        targets,
        scale,
        brief_stun,
        ..
    } = cfg.cast
    else {
        return None;
    };
    let mut list = targets_in_grid(b, i, &cfg.area);
    b.sort_enemy_targets(i, &mut list, None);
    for j in list.into_iter().take(targets) {
        let target = b.deployed_ref(j);
        let delay = 0.3 * b.rng_draw() + 0.1;
        let point = b.actors()[j].position();
        b.after_projectile("projectile_chr_texas2_s3_sword_rain", i, delay, point, false, move |b, shot| {
            if let Some(j) = target.live(b) {
                shot.status(b, j, Status::Stun, brief_stun);
                let mut hit = shot.damage(b, DamageType::Arts, scale, DamagePath::Ranged, AttackType::Normal);
                hit.tags = vec!["skill", "swordRain"];
                b.deal_damage(j, hit);
            }
        });
    }
    Some(())
}

fn targets_in_grid(b: &Battle, i: usize, area: &[[i32; 2]]) -> Vec<usize> {
    b.side_units_in_grid(i, Some(area), Some(true), 0, false)
        .into_iter()
        .filter(|&j| {
            let a = &b.actors()[j];
            !a.flag(Flag::Untargetable) && !a.flag(Flag::Sleep) && !a.stealthed()
        })
        .collect()
}

fn opening(b: &Battle, i: usize, generation: u64) -> bool {
    let a = &b.actors()[i];
    a.alive
        && a.active
        && a.content()
            .get::<Deployment>()
            .is_some_and(|s| s.rain == generation)
}

fn cast(b: &mut Battle, i: usize, generation: u64) {
    let Some(cfg) = b.actors()[i].unit_config::<Texas>() else {
        return;
    };
    match cfg.cast {
        Cast::Drizzle { .. } => {}
        Cast::Storm {
            scale,
            res,
            duration,
        } => {
            let mut targets = targets_in_grid(b, i, &cfg.area);
            targets.retain(|&j| !b.actors()[j].is_flying());
            let locked = b.snapshot_targets(i, &targets);
            b.after_effect(0.16667, false, move |b| {
                if !opening(b, i, generation) {
                    return;
                }
                for t in locked.targets {
                    let j = t.actor;
                    if !b.actors()[j].alive || b.actors()[j].deployment() != t.deployment {
                        continue;
                    }
                    if res != 0. {
                        let mods = if res.abs() < 1. {
                            json!({"resMul": (1. + res).max(0.)})
                        } else {
                            json!({"resFlat": res})
                        };
                        let key = format!("texas2:resDown:{}", i + 1);
                        b.apply_strongest(j, &key, duration, res, mods, Some(i));
                    }
                    deal(b, i, j, attack(b, i) * scale, AttackType::Normal, "burst", DamagePath::Melee);
                }
                finish_opening(b, i, generation);
            });
        }
        Cast::Rain {
            burst,
            stun,
            interval,
            ..
        } => {
            for (delay, last) in [(0.6, false), (0.8, true)] {
                b.after_effect(delay, false, move |b| {
                    if !opening(b, i, generation) {
                        return;
                    }
                    let Some(cfg) = b.actors()[i].unit_config::<Texas>() else {
                        return;
                    };
                    for j in targets_in_grid(b, i, &cfg.area) {
                        b.status(i, j, Status::Stun, stun);
                        deal(b, i, j, attack(b, i) * burst, AttackType::Normal, "burst", DamagePath::Melee);
                    }
                    if last && finish_opening(b, i, generation) {
                        b.schedule_periodic(
                        Cadence::new(interval, First::After(0.4)), None,
                        move |b| sword_rain(b, i, generation).is_some(),
                    );
                    }
                });
            }
        }
    }
}

fn finish_opening(b: &mut Battle, i: usize, generation: u64) -> bool {
    if !opening(b, i, generation) {
        return false;
    }
    state(b, i).opening = false;
    let duration = b.actors()[i].skill_definition().unwrap().duration;
    b.actor_mut(i).set_skill_time_left(Some(duration));
    true
}

fn recast(b: &mut Battle, i: usize) {
    b.end_skill(i);
    // This zero-cost skill consumes the temporary charge before dispatching its open event.
    b.add_skill_charge(i);
    b.activate_ready_skill(i, SkillActivation::StoredCharge);
}

fn drizzle(b: &mut Battle, target: usize, buff: &Buff) {
    if let (Some(source), Some(ticker)) = (buff.source, buff.ticker) {
        deal(b, source, target, ticker.data, AttackType::Buff, "dot", DamagePath::NotApplicable);
    }
}

fn install_texas(b: &mut Battle, owner: usize) {
    let cfg = b.actors()[owner].unit_config::<Texas>().unwrap();
    let drizzle_selected = matches!(cfg.cast, Cast::Drizzle { .. });
    let storm_selected = matches!(cfg.cast, Cast::Storm { .. });
    let atk = cfg.module_atk;
    let h = b.hooks_mut();
    h.on_death.on_owned(owner, 0, false, |b, i| {
        if b.hook_owner() == Some(i) {
            let rain = state(b, i).rain + 1;
            *state(b, i) = Deployment {
                rain,
                ..Default::default()
            };
        }
    });
    h.on_kill_victim
        .on_owned(owner, 0, false, |b, killer, victim| {
            let Some(i) =
                killer.filter(|&i| b.hook_owner() == Some(i) && b.actors()[victim].is_enemy())
            else {
                return;
            };
            if !b.actors()[i].alive || state(b, i).killed {
                return;
            }
            let s = state(b, i);
            s.killed = true;
            s.pending = true;
            b.actor_mut(i).remove(SWORDPLAY);
        });
    h.on_tick.on_owned(owner, 0, false, |b, _| {
        let i = b.hook_owner().unwrap();
        let a = &b.actors()[i];
        if a.content().get::<Deployment>().is_some_and(|s| s.pending && !s.opening)
            && a.alive && !a.hidden && a.can_act() && !a.flag(Flag::Silence)
        {
            state(b, i).pending = false;
            recast(b, i);
        }
    });
    h.on_deploy.on_owned(owner, 0, false, |b, i, _| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let Some(c) = b.actors()[i].unit_config::<Texas>() else {
            return;
        };
        let mods = json!({"aspd": c.aspd, "dmgTakenMul": 1. - c.resistance});
        if !state(b, i).killed {
            b.actor_mut(i).put(Buff::new(SWORDPLAY, mods));
        }
    });
    if drizzle_selected {
        // The attack puts both effects on its target before it deals the damage.
        h.on_damage_output.from_unit(owner, 0, false, |b, i, j, hit, _| {
            if !hit.is_attack()
                || !b.actors()[j].alive
                || !b.actors()[j].is_enemy()
            {
                return;
            }
            let actor = &b.actors()[i];
            let Some(Texas {
                cast:
                    Cast::Drizzle {
                        silence,
                        duration,
                        interval,
                        damage,
                    },
                ..
            }) = actor.unit_config::<Texas>().filter(|_| actor.active)
            else {
                return;
            };
            let (silence, duration, interval, damage) = (*silence, *duration, *interval, *damage);
            b.status(i, j, Status::Silence, silence);
            let key = format!("texas2:drizzleDot:{}", i + 1);
            let a = b.actor_mut(j);
            let mut buff = a
                .buffs
                .iter()
                .find(|buff| buff.key == key)
                .cloned()
                .unwrap_or_else(|| {
                    let mut buff = Buff::new(&key, Value::Null);
                    buff.source = Some(i);
                    buff.ticker = Some(Cadence::delayed(interval).ticker(damage, drizzle));
                    buff.left = 0.;
                    buff
                });
            buff.left = buff.left.max(duration + 1e-6);
            a.put(buff);
        });
    }
    if storm_selected {
        h.on_damage_hit.from_unit(owner, 50, false, |b, i, _, event| {
            if event.is_attack()
                && event.kind == DamageType::Phys
                && b.actors()[i].active
            {
                event.kind = DamageType::Arts;
            }
        });
    }
    h.on_skill_open.on_owned(owner, 0, false, |b, i, _| {
        if b.hook_owner() != Some(i) {
            return;
        }
        if state(b, i).killed {
            let a = &b.actors()[i];
            let heal = a.max_hp() * a.unit_config::<Texas>().unwrap().heal;
            b.heal_with_options(i, i, heal, HealOptions::SELF);
        }
        if !matches!(b.actors()[i].unit_config::<Texas>().unwrap().cast, Cast::Drizzle { .. }) {
            let s = state(b, i);
            s.rain += 1;
            s.opening = true;
            let generation = s.rain;
            b.after_effect(b.dt(), false, move |b| {
                if opening(b, i, generation) {
                    cast(b, i, generation);
                }
            });
        }
    });
    h.on_before_skill_cleanup.on_owned(owner, 0, false, |b, i| {
        if b.hook_owner() == Some(i) {
            state(b, i).rain += 1;
            state(b, i).opening = false;
        }
    });
    if !drizzle_selected {
        b.set_attack_action(owner, |b, i| !state(b, i).opening);
    }
    if atk == 0. {
        return;
    }
    let i = owner;
    // She is alone when none of the four orthogonal neighbours holds an ally; devices do not count.
    b.hold_aura_on(owner, Watch::ANYONE, move |b| {
        let actor = &b.actors()[i];
        let (r, c) = actor.tile();
        let lonely = actor.alive
            && !actor.is_hidden()
            && !b.actors().iter().enumerate().any(|(j, a)| {
                let (ar, ac) = a.tile();
                j != i
                    && a.alive
                    && !a.is_hidden()
                    && !a.is_enemy()
                    && !a.is_device()
                    && (ar - r).abs() + (ac - c).abs() == 1
            });
        b.hold_stats(i, MODULE, lonely.then(|| [(Attr::AtkPct, atk)]));
    });
}
