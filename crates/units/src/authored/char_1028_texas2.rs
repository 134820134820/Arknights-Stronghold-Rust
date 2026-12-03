// server/sim/content/kits/ops/chess_char_4_16-texas2.js — chess_char_4_16_a.
use super::*;
use serde_json::json;
use simcore_engine::engine::{
    Battle, Buff, BuffTicker, DT, DamageEvent, Flag, HealOptions, SkillActivation, WaveTimer,
};
use std::rc::Rc;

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
    casting: bool,
    recast_pending: bool,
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
    unit.kit_config = Some(Rc::new(Texas {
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

fn deal(b: &mut Battle, i: usize, j: usize, amount: f64, tag: &'static str) {
    let mut event = DamageEvent::legacy(Some(i), DamageType::Arts, amount, vec!["skill", tag]);
    event.is_skill = true;
    b.deal_damage(j, event);
}

#[derive(Debug)]
struct SwordRain {
    owner: usize,
    generation: u64,
    interval: f64,
}

impl WaveTimer for SwordRain {
    fn fire(&mut self, b: &mut Battle) -> Option<f64> {
        let i = self.owner;
        let actor = &b.actors()[i];
        if !actor.alive || !actor.active || state(b, i).rain != self.generation {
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
            deal(b, i, j, attack(b, i) * scale, "swordRain");
            if b.actors()[j].alive {
                b.status(i, j, Status::Stun, brief_stun);
            }
        }
        Some(self.interval)
    }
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

fn cast(b: &mut Battle, i: usize) {
    let Some(cfg) = b.actors()[i].unit_config::<Texas>() else {
        return;
    };
    if matches!(cfg.cast, Cast::Drizzle { .. }) {
        return;
    }
    let targets = targets_in_grid(b, i, &cfg.area);
    match cfg.cast {
        Cast::Drizzle { .. } => {}
        Cast::Storm {
            scale,
            res,
            duration,
        } => {
            for j in targets {
                deal(b, i, j, attack(b, i) * scale, "burst");
                if b.actors()[j].alive && res != 0. {
                    let mods = if res.abs() < 1. {
                        json!({"resMul": (1. + res).max(0.)})
                    } else {
                        json!({"resFlat": res})
                    };
                    b.apply_strongest(j, "texas2:resDown", duration, res, mods, Some(i));
                }
            }
        }
        Cast::Rain {
            burst,
            stun,
            interval,
            ..
        } => {
            for j in targets {
                for _ in 0..2 {
                    if !b.actors()[j].alive {
                        break;
                    }
                    deal(b, i, j, attack(b, i) * burst, "burst");
                }
                if b.actors()[j].alive {
                    b.status(i, j, Status::Stun, stun);
                }
            }
            // JS advances the timer one frame so the final wave precedes skill expiry.
            let deployment = state(b, i);
            deployment.rain += 1;
            let generation = deployment.rain;
            b.schedule_wave(
                interval - DT,
                SwordRain {
                    owner: i,
                    generation,
                    interval,
                },
                false,
            );
        }
    }
}

fn recast(b: &mut Battle, i: usize) {
    b.end_skill(i);
    // This zero-cost skill consumes the temporary charge before dispatching its open event.
    b.add_skill_charge(i);
    b.activate_ready_skill(i, SkillActivation::StoredCharge);
}

fn drizzle(b: &mut Battle, target: usize, buff: &Buff) {
    if let (Some(source), Some(ticker)) = (buff.source, buff.ticker) {
        deal(b, source, target, ticker.data, "dot");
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
            let actor = &b.actors()[i];
            let Some(ratio) = actor
                .unit_config::<Texas>()
                .map(|c| c.heal)
                .filter(|_| actor.alive)
            else {
                return;
            };
            if state(b, i).killed {
                return;
            }
            state(b, i).killed = true;
            let a = b.actor_mut(i);
            a.remove(SWORDPLAY);
            let heal = a.max_hp() * ratio;
            b.heal_with_options(i, i, heal, HealOptions::SELF);
            if state(b, i).casting {
                // A deploy burst recasts synchronously, then completes the lifecycle after the outer start.
                state(b, i).recast_pending = true;
                cast(b, i);
            } else {
                recast(b, i);
            }
        });
    h.on_skill_start.on_owned(owner, -2000, false, |b, i, _| {
        if b.hook_owner() == Some(i) && state(b, i).recast_pending {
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
        h.on_damage_taken.on_owned(owner, 0, false, |b, j, hit, _| {
            let i = b.hook_owner().unwrap();
            if hit.source != Some(i)
                || !hit.is_attack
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
                    buff.ticker = Some(BuffTicker {
                        interval,
                        acc: 0.,
                        data: damage,
                        tick: drizzle,
                    });
                    buff.left = 0.;
                    buff
                });
            buff.left = buff.left.max(duration + 1e-6);
            a.put(buff);
        });
    }
    if storm_selected {
        h.on_damage_hit.on_owned(owner, 50, false, |b, _, event| {
            let i = b.hook_owner().unwrap();
            if event.source == Some(i)
                && event.is_attack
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
        if state(b, i).recast_pending {
            state(b, i).recast_pending = false;
            return;
        }
        state(b, i).casting = true;
        cast(b, i);
        state(b, i).casting = false;
    });
    h.on_before_skill_cleanup.on_owned(owner, 0, false, |b, i| {
        if b.hook_owner() == Some(i) && !state(b, i).recast_pending {
            state(b, i).rain += 1;
        }
    });
    if atk == 0. {
        return;
    }
    let i = owner;
    // tier4.js AURA and lonely: only the four orthogonal neighbours, with devices excluded.
    b.every_owned_effect(owner, 0.2, false, move |b| {
        let actor = &b.actors()[i];
        if actor.alive && !actor.is_hidden() {
            let (r, c) = actor.tile();
            let lonely = !b.actors().iter().enumerate().any(|(j, a)| {
                let (ar, ac) = a.tile();
                j != i
                    && a.alive
                    && !a.is_hidden()
                    && !a.is_enemy()
                    && !a.is_device()
                    && (ar - r).abs() + (ac - c).abs() == 1
            });
            let present = actor.buffs.iter().any(|buff| buff.key == MODULE);
            if lonely && !present {
                b.actor_mut(i)
                    .put(Buff::new(MODULE, json!({"atkPct": atk})));
            } else if !lonely && present {
                b.actor_mut(i).remove(MODULE);
            }
        }
        true
    });
}
