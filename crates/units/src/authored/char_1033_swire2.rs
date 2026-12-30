// 琳琅诗怀雅 and her champagne trap.
use super::*;
use serde_json::json;
use simcore_engine::engine::{Actor, Battle, Buff, DamageEvent, Flag, HealFilter, HealOptions};
const BOMB: &str = "token_10031_swire2_gdtrap";
const GRID: [[i32; 2]; 9] = [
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
pub(super) const SKILLS: &[&str] = &["skchr_swire2_1", "skchr_swire2_2", "skchr_swire2_3"];
#[derive(Clone, Debug)]
struct Swire {
    mode: usize,
    cap: f64,
    spend: f64,
    start: f64,
    earn: f64,
    atk: f64,
    stacks: usize,
    module: f64,
    module_stacks: usize,
    revive: f64,
    factor: f64,
    adds: Option<f64>,
    hp: f64,
    scale: f64,
    sluggish: f64,
    heal: f64,
}
const HOLD: &str = "swire2:hold";
const HOLD_TIME: f64 = 0.01;
const REVIVE: HealOptions = HealOptions {
    ignore_heal_free: true,
    ..HealOptions::SELF
};

#[derive(Default, Debug)]
struct Wallet {
    coins: f64,
    saves: i32,
    bomb_hold: f64,
}
#[derive(Debug, Clone, Copy)]
struct Bomb {
    custom: bool,
    scale: f64,
    slow: f64,
    extra: f64,
}
pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    let m = &d["moduleTalents"];
    let mode = skill_index(SKILLS, &s.id).ok_or_else(|| format!("unknown kit skill {}", s.id))? + 1;
    if mode == 3 {
        s.kind = SkillKind::Toggle;
        s.attack.hits = Some(2);
    } else {
        s.kind = SkillKind::Passive;
    }
    if mode == 2 {
        u.attack_condition = Some(|b, i, check| {
            !matches!(check, AttackCheck::Ready)
                || b.actors()[i].unit_config::<Swire>().is_none_or(|c| {
                    !can_pay_for_bomb(b, i, c)
                        || b.free_ground_tiles_in_grid(i, &GRID, true).is_empty()
                })
        });
    }
    u.init_actor_state = Some(|state| state.insert(Wallet::default()));
    u.install_owned_hooks = Some(install_swire);
    u.kit_config = Some(std::sync::Arc::new(Swire {
        mode,
        cap: n(bb, "sp", 3.),
        spend: {
            let v = n(bb, "attack@sp", -1.).abs();
            if v == 0. { 1. } else { v }
        },
        start: n(t, "sp", 1.),
        earn: n(t, "trait_sp", 1.),
        atk: n(t, "atk", 0.),
        stacks: n(t, "max_stack_cnt", 8.).max(1.) as usize,
        module: n(m, "atk", 0.),
        module_stacks: n(m, "max_stack_cnt", 5.).max(1.) as usize,
        revive: n(t1, "cost", -5.).abs(),
        factor: n(t1, "cost_multi", 2.),
        adds: t1["cost_addition"].as_f64().map(f64::abs),
        hp: n(t1, "hp_ratio", 0.7),
        scale: n(bb, "atk_scale", 1.),
        sluggish: n(bb, "sluggish", 2.),
        heal: n(bb, "attack@heal_scale", n(bb, "heal_scale", 0.)),
    }));
    u.board_token = Some(|_, u, d| {
        if u.id != BOMB {
            return Ok(false);
        }
        let bb = &d["skill"]["bb"];
        setup_bomb(u, false);
        u.profile.no_attack = true;
        if !d["skill"].is_null() {
            let mut sk = skill_definition(&d["skill"])?;
            sk.kind = SkillKind::Passive;
            u.skill = Some(sk);
        }
        u.kit_config = Some(std::sync::Arc::new(Bomb {
            custom: false,
            scale: n(bb, "attack@atk_scale", n(bb, "atk_scale", 0.)),
            slow: n(bb, "attack@sluggish", n(bb, "sluggish", 0.)),
            extra: n(bb, "duration_switch", f64::INFINITY),
        }));
        Ok(true)
    });
    Ok(())
}
fn stack(a: &mut Actor, key: &str, atk: f64, cap: usize) {
    let count = a
        .buffs
        .iter()
        .find(|x| x.key == key)
        .map_or(1, |x| (x.stacks + 1).min(cap));
    let mut v = Buff::new(key, json!({"atkPct":atk}));
    v.stacks = count;
    a.put(v);
}
// S1 tries to heal an ally before it attacks. Both
// strike on frame six and share the same attack interval and interruption path.
fn choose_attack(b: &mut Battle, i: usize) -> bool {
    let a = &b.actors()[i];
    let c = a.unit_config::<Swire>().unwrap();
    let w = a.content.get::<Wallet>().unwrap();
    if w.coins < c.spend || c.heal <= 0. {
        return true;
    }
    let p = a.tile();
    // Below 70% HP, the lowest first.
    let best = b
        .actors()
        .iter()
        .enumerate()
        .filter(|(j, v)| {
            v.alive
                && !v.hidden
                && !v.device
                && !v.is_enemy()
                && v.hp_ratio() <= f64::from(0.7_f32)
                && if *j == i {
                    !v.flag(Flag::HealFree)
                } else {
                    !v.healing_blocked()
                }
                && v.body_tile_reach(p) <= 1
        })
        .map(|(j, _)| j)
        .min_by(|&j, &k| b.heal_order(HealFilter::HpRatio, j, k));
    if let Some(j) = best {
        b.begin_attack(i, &[j]);
        return false;
    }
    true
}
fn can_pay_for_bomb(b: &Battle, i: usize, c: &Swire) -> bool {
    b.actors()[i]
        .content
        .get::<Wallet>()
        .is_some_and(|w| w.coins >= c.spend && b.time() + 1e-9 >= w.bomb_hold)
}
fn place(b: &mut Battle, i: usize, c: &Swire) {
    if b.actors()[i].flag(Flag::Disarm)
        || b.actors()[i].attack_cooldown() > 1e-9
        || !can_pay_for_bomb(b, i, c)
    {
        return;
    }
    let tiles = b.free_ground_tiles_in_grid(i, &GRID, true);
    if tiles.is_empty() {
        return;
    }
    let p = b
        .ordered_ground_foes(i)
        .into_iter()
        .filter(|&j| b.actors()[j].body_tile_reach(b.actors()[i].tile()) <= 2)
        .map(|j| {
            let a = &b.actors()[j];
            ((a.y + 0.5).floor() as i32, (a.x + 0.5).floor() as i32)
        })
        .find(|v| tiles.contains(v))
        .unwrap_or_else(|| tiles[(b.rng_draw() * tiles.len() as f64) as usize]);
    if b.spawn_kit_token(i, BOMB, p, |u, d| {
        setup_bomb(u, true);
        u.profile.no_attack = true;
        u.kit_config = Some(std::sync::Arc::new(Bomb {
            custom: true,
            scale: c.scale,
            slow: c.sluggish,
            extra: n(&d["skill"]["bb"], "duration_switch", 3.),
        }));
    })
    .is_some()
    {
        b.actor_mut(i)
            .content_mut()
            .get_or_default::<Wallet>()
            .coins -= c.spend;
    } else {
        let hold = b.time() + b.actors()[i].attack_period();
        b.actor_mut(i)
            .content_mut()
            .get_or_default::<Wallet>()
            .bomb_hold = hold;
    }
}
#[derive(Debug)]
struct Armed(u32);

fn detonate(b: &mut Battle, i: usize, c: Bomb) {
    let a = &b.actors()[i];
    let seq = a.deployment();
    if a.content().get::<Armed>().is_some_and(|armed| armed.0 == seq) {
        return;
    }
    let owner = a.summon_owner().unwrap_or(i);
    let (r, col) = a.tile();
    let target = b.actors().iter().position(|e| {
        e.is_area_target()
            && !e.stealthed()
            && !e.flag(Flag::Sleep)
            && !e.is_flying()
            && (if c.custom || e.enemy_shape().is_some() {
                e.body_tile_reach((r, col)) == 0
            } else {
                (e.x - col as f64).abs() <= 0.5 && (e.y - r as f64).abs() <= 0.5
            })
    });
    let Some(j) = target else { return };
    let source = if c.custom { owner } else { i };
    let double = b.time() - a.deployed_at() >= c.extra - 1e-9;
    let target = b.actors()[j].deployment();
    b.actor_mut(i).content_mut().insert(Armed(seq));
    for k in 0..=usize::from(double) {
        b.after_effect(0.2 + k as f64 * 0.1, false, move |b| {
            if !b.actors()[i].alive || b.actors()[i].deployment() != seq {
                return;
            }
            if b.actors()[j].alive && b.actors()[j].deployment() == target {
                if k == 0 && c.slow > 0. {
                    b.status(source, j, Status::Sluggish, c.slow);
                }
                let mut e = DamageEvent::classified(
                    Some(source),
                    DamageType::Phys,
                    b.actors()[owner].s.atk * c.scale,
                    DamagePath::Melee,
                    AttackType::Normal,
                );
                e.is_skill = true;
                e.tags = vec![if c.custom { "skill" } else { "summon" }, "trap"];
                b.deal_damage(j, e);
            }
            if !double || k == 1 {
                b.withdraw_token(i);
            }
        });
    }
}
// A trap created in battle gets this hold before its own flags; one deployed from the hand runs its
// kit after setup.
fn setup_bomb(unit: &mut UnitContent, dynamic: bool) {
    unit.install_owned_hooks = Some(install_bomb);
    unit.elemental_hit_immune = true;
    let hold = (
        "token:champagneHold",
        json!({"noHeal":true,"healFree":true,"isolated":true}),
    );
    if dynamic {
        unit.initial_token_flags.before.push(hold.clone());
    }
    unit.initial_token_flags
        .after
        .push(("trait:untargetable", json!({"untargetable":true})));
    unit.initial_token_flags.after.push(hold);
}
fn install_swire(b: &mut Battle, unit: usize) {
    let mode = b.actors()[unit].unit_config::<Swire>().unwrap().mode;
    if mode == 1 {
        b.set_attack_action(unit, choose_attack);
    }
    let h = b.hooks_mut();
    // A successful merchant payment earns coins.
    h.on_merchant_pay
        .on_owned(unit, 0, false, |b, i, cost, cancel| {
            if b.hook_owner() != Some(i) {
                return;
            }
            let Some(c) = b.actors()[i].unit_config::<Swire>().cloned() else {
                return;
            };
            if *cancel || !b.can_afford(i, *cost, 0.) {
                return;
            }
            if c.module > 0. {
                stack(
                    b.actor_mut(i),
                    "trait:swire2_module",
                    c.module,
                    c.module_stacks,
                );
            }
            if b.actors()[i].active {
                let w = b.actor_mut(i).content_mut().get_or_default::<Wallet>();
                w.coins = (w.coins + c.earn).min(c.cap);
                stack(b.actor_mut(i), "talent:swire2_buyer", c.atk, c.stacks);
            }
        });
    h.on_deploy.on_owned(unit, 0, false, |b, i, _| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let c = b.actors()[i].unit_config::<Swire>().unwrap();
        let start = if c.mode != 3 { c.start.min(c.cap) } else { 0. };
        b.actor_mut(i)
            .content_mut()
            .get_or_default::<Wallet>()
            .coins = start;
    });
    h.on_skill_start.on_owned(unit, 0, false, |b, i, _| {
        if b.hook_owner() != Some(i) {
            return;
        }
        if let Some(c) = b.actors()[i].unit_config::<Swire>().filter(|c| c.mode == 3) {
            let (n, cap) = (c.start, c.cap);
            let w = b.actor_mut(i).content_mut().get_or_default::<Wallet>();
            w.coins = (w.coins + n).min(cap);
        }
    });
    h.on_deploy.on_owned(unit, 0, false, |b, i, _| {
        if b.hook_owner() == Some(i) {
            b.actor_mut(i)
                .content_mut()
                .get_or_default::<Wallet>()
                .saves = 0;
        }
    });
    h.on_fatal
        .on_owned(unit, fatal_order::TALENT, false, |b, i, _, _, outcome| {
            if b.hook_owner() != Some(i) {
                return;
            }
            let Some(c) = b.actors()[i].unit_config::<Swire>() else {
                return;
            };
            let spared = match c.adds {
                Some(_) => b.actors()[i].buffs().iter().any(|buff| buff.key == HOLD),
                None => !outcome.is_lethal(),
            };
            if spared {
                return;
            }
            let n = b.actors()[i].content.get::<Wallet>().unwrap().saves;
            let hp = b.actors()[i].max_hp() * c.hp;
            let adds = c.adds;
            let cost = match adds {
                Some(more) => c.revive + more * f64::from(n),
                None => c.revive * simcore_engine::math::powi(c.factor, n),
            };
            if b.spend_dp(i, cost, 1e-9) {
                b.actor_mut(i)
                    .content_mut()
                    .get_or_default::<Wallet>()
                    .saves += 1;
                outcome.hold();
                b.actor_mut(i).set_current_hp(1.);
                if adds.is_some() {
                    let mut hold = Buff::new(HOLD, serde_json::Value::Null);
                    hold.flags = json!({"undeadable": true});
                    hold.left = HOLD_TIME;
                    b.actor_mut(i).put(hold);
                    let deployment = b.actors()[i].deployment();
                    b.after_effect(HOLD_TIME, false, move |b| {
                        if b.actors()[i].deployment() == deployment {
                            b.heal_with_options(i, i, hp, REVIVE);
                        }
                    });
                } else {
                    b.heal_with_options(i, i, hp, REVIVE);
                }
            }
        });
    if mode == 3 {
        h.on_kill_victim.on_owned(unit, 0, false, |b, source, j| {
            let i = b.hook_owner().unwrap();
            if source == Some(i) && b.actors()[j].is_enemy() && b.actors()[i].active {
                let cap = b.actors()[i].unit_config::<Swire>().unwrap().cap;
                let w = b.actor_mut(i).content_mut().get_or_default::<Wallet>();
                w.coins = (w.coins + 1.).min(cap);
            }
        });
        return;
    }
    if mode == 1 {
        h.on_before_attack
            .on_owned(unit, 0, false, |b, i, targets, _, profile| {
                if b.hook_owner() == Some(i)
                    && targets.first().is_some_and(|&j| !b.actors()[j].is_enemy())
                {
                    profile.damage = DamageType::Heal;
                    profile.heal_scale = b.actors()[i].unit_config::<Swire>().unwrap().heal;
                }
            });
        h.on_attack_heal
            .on_owned(unit, 0, false, |b, i, _, _, _, _| {
                if b.hook_owner() == Some(i) {
                    let spend = b.actors()[i].unit_config::<Swire>().unwrap().spend;
                    b.actor_mut(i)
                        .content_mut()
                        .get_or_default::<Wallet>()
                        .coins -= spend;
                }
            });
        return;
    }
    h.on_tick.on_owned(unit, 0, false, |b, _| {
        let i = b.hook_owner().unwrap();
        let a = &b.actors()[i];
        if !a.can_act() {
            return;
        }
        let c = a.unit_config::<Swire>().unwrap().clone();
        place(b, i, &c);
    });
}

fn install_bomb(b: &mut Battle, unit: usize) {
    let bomb = &b.actors()[unit];
    let custom = bomb.unit_config::<Bomb>().unwrap().custom;
    let summoner = bomb.summon_owner();
    let summoner_gone = summoner.is_some_and(|i| !b.actors()[i].alive);
    let h = b.hooks_mut();
    h.on_damage_hit.to_unit(unit, 1000, false, |b, i, hit| {
        if b.hook_owner() == Some(i) {
            hit.cancel = true;
        }
    });
    h.on_damage_taken.to_unit(unit, 1000, false, |b, i, _, _| {
        if b.hook_owner() == Some(i) && b.actors()[i].alive {
            b.actor_mut(i).set_full();
        }
    });
    if summoner.is_some() {
        h.on_death.on_owned(unit, 0, false, |b, i| {
            let bomb = b.hook_owner().unwrap();
            if b.actors()[bomb].alive && b.actors()[bomb].summon_owner() == Some(i) {
                b.withdraw_token(bomb);
            }
        });
    }
    if summoner_gone {
        h.on_deploy.on_owned(unit, 0, false, |b, i, _| {
            if b.hook_owner() == Some(i) && b.actors()[i].alive {
                b.withdraw_token(i);
            }
        });
    }
    if custom {
        h.on_tick.watch(unit, Watch::ANYONE | Watch::PLACES, |b, _| {
            let i = b.hook_owner().unwrap();
            if b.actors()[i].alive {
                let c = *b.actors()[i].unit_config::<Bomb>().unwrap();
                detonate(b, i, c);
            }
        });
    } else {
        h.on_skill_tick.for_unit(unit, |b, i, _| {
            let c = *b.actors()[i].unit_config::<Bomb>().unwrap();
            detonate(b, i, c);
        });
    }
}
