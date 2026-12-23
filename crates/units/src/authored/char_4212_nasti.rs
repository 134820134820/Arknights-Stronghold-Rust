use super::char_4072_ironmn::{device_aura, token_value};
use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, HealOptions, RedeployCost, SpGainOptions, SpSource};
use std::{collections::BTreeMap, rc::Rc};

pub(super) const SKILLS: &[&str] = &["skchr_nasti_1", "skchr_nasti_2", "skchr_nasti_3"];
const DEF: &str = "token_10059_nasti_nstdef";
const CHR: &str = "token_10060_nasti_nstchr";
const BLD: &str = "token_10061_nasti_nstbld";
const STOP: &str = "nasti:nstchr:stop";
const SELF_SHIELD: &str = "nasti:s2shield";
const T2_PERIOD: f64 = 0.25; // check interval of the second talent, s
const CHR_FIRST: f64 = 0.05; // first interval of the inspector device, s

#[derive(Clone, Copy, Debug)]
struct Nasti {
    mode: usize,
    stock: f64,
    first_cut: f64,
    combined: bool,
    protect: f64,
    ranged_protect: f64,
    sp_period: f64,
    shield_period: f64,
    shield_rate: f64,
    shield_cap: f64,
}

#[derive(Debug, Default)]
struct Workshop {
    first: bool,
    ranged: bool,
    sp_due: BTreeMap<usize, f64>,
    platform: Option<usize>,
    shield_ticks: usize,
    cast: u32,
}

#[derive(Clone, Copy, Debug)]
struct Device {
    kind: DeviceKind,
    respawn: f64,
}

#[derive(Clone, Copy, Debug)]
enum DeviceKind {
    Quality {
        defense: f64,
        active_defense: f64,
        block: f64,
        loss: f64,
    },
    Inspector {
        hp: f64,
        heal: f64,
        sp: f64,
        shield: f64,
        cap: f64,
        loss: f64,
        period: f64,
    },
    Builder {
        sp: [f64; 2],
        heal: [f64; 2],
        loss: [f64; 2],
    },
    Platform {
        upgrades: [[f64; 3]; 2],
    },
}

#[derive(Debug, Default)]
struct DeviceState {
    active: bool,
    next_loss: f64,
    level: usize,
}

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let mode =
        skill_index(SKILLS, &skill.id).ok_or_else(|| format!("unknown kit skill {}", skill.id))?;
    let talent = &d["namedTalents"][0]["bb"];
    let t2 = &d["namedTalents"][1]["bb"];
    let bb = &d["skill"]["bb"];
    if mode != 1 {
        attack_bonus(skill, bb);
    }
    let defense = n(bb, "def", 0.);
    if defense != 0. {
        skill.mods.push(("defPct".into(), defense));
    }
    skill.attack.hit_all_blocked = (mode == 0).then_some(true);
    skill.attack.no_attack = mode == 1;
    let protect = n(t2, "nasti_t2[res].damage_resistance", 0.);
    let first_cut = -n(talent, "value", 0.);
    u.kit_config = Some(Rc::new(Nasti {
        mode,
        stock: n(talent, "cnt", 3.) + n(&d["traitBb"], "cnt", 0.),
        first_cut: first_cut.max(0.),
        // Module CRA-X is at level 1 or 3 here, and only level 3 has the first-device discount.
        combined: first_cut > 0.,
        protect,
        ranged_protect: n(t2, "nasti_t2[res_plus].damage_resistance", protect),
        sp_period: n(t2, "nasti_t2[add_sp].interval", 0.),
        shield_period: n(bb, "attack@nasti_s2[update_shield].interval", 0.5),
        shield_rate: n(bb, "attack@nasti_s2[update_shield].shield_each_hp_rate", 0.),
        shield_cap: n(bb, "attack@nasti_s2[update_shield].shield_max_hp_rate", 0.),
    }));
    u.board_token = Some(device_kit);
    Ok(())
}

fn give_device(dev: &mut UnitContent, kind: DeviceKind) {
    dev.profile.no_attack = true;
    dev.kit_config = Some(Rc::new(Device {
        kind,
        respawn: dev.stats.respawn_time.max(0.),
    }));
}

fn device_kit(_: &UnitContent, dev: &mut UnitContent, raw: &Value) -> Result<bool, String> {
    let skill = &raw["skill"];
    let bb = &skill["bb"];
    let kind = match dev.id.as_str() {
        DEF => {
            let defense = token_value(raw, "def").unwrap_or(0.);
            DeviceKind::Quality {
                defense,
                active_defense: n(bb, "talent@def", defense),
                block: n(bb, "talent@block_cnt", 0.),
                loss: n(bb, "talent@hp_ratio", 0.),
            }
        }
        CHR => DeviceKind::Inspector {
            hp: token_value(raw, "init_hp").unwrap_or(3.),
            heal: n(bb, "value", 1.),
            sp: n(bb, "talent@sp", 1.),
            shield: n(bb, "talent@shield_each_hp_rate", 0.),
            cap: n(bb, "talent@shield_max_hp_rate", 0.),
            loss: n(bb, "talent@hp", 1.),
            period: n(bb, "talent@interval", 0.5),
        },
        BLD => {
            let sp = token_value(raw, "m1_sp").unwrap_or(1.);
            let heal = token_value(raw, "nasti_nstbld_m1[heal_m456].hp_ratio").unwrap_or(0.);
            let boosted =
                token_value(raw, "nasti_nstbld_m2[heal_m456].hp_ratio").unwrap_or(2. * heal);
            DeviceKind::Builder {
                sp: [sp, token_value(raw, "m2_sp").unwrap_or(2. * sp)],
                heal: [heal, boosted],
                loss: [
                    heal * token_value(raw, "nasti_nstbld_m1[heal_m456].cnt").unwrap_or(1.),
                    boosted * token_value(raw, "nasti_nstbld_m2[heal_m456].cnt").unwrap_or(1.),
                ],
            }
        }
        _ => return Ok(false),
    };
    dev.skill = if matches!(kind, DeviceKind::Inspector { .. }) {
        Some(instant_device(skill)?)
    } else {
        None
    };
    let mut flags = json!({"untargetable":true,"invulnerable":true,"noHeal":true});
    if matches!(kind, DeviceKind::Builder { .. }) {
        flags["noSp"] = json!(true);
    }
    dev.initial_token_flags.after.push(("nasti:device", flags));
    give_device(dev, kind);
    Ok(true)
}

fn instant_device(data: &Value) -> Result<SkillContent, String> {
    let mut k = skill_definition(data)?;
    k.kind = SkillKind::Instant;
    k.rule = SkillTrigger::SpFull;
    Ok(k)
}

fn platform_kit(unit: &mut UnitContent, raw: &Value) {
    let bb = &raw["skill"]["bb"];
    let upgrades = ["m5", "m6"].map(|level| {
        ["max_hp", "def", "magic_resistance"].map(|attr| {
            n(
                bb,
                &format!("attack@nasti_nstbld_{level}[attribute_up].{attr}"),
                0.,
            )
        })
    });
    unit.skill = instant_device(&raw["skill"]).ok();
    // Apply healing prohibition and the platform's inactive state
    // before deployment terrain effects. Both persist on the platform.
    unit.initial_token_flags
        .after
        .push(("nasti:platform", json!({"noHeal":true})));
    unit.initial_token_flags.after.push((
        "nasti:platform:inert",
        json!({"untargetable":true,"invulnerable":true}),
    ));
    give_device(unit, DeviceKind::Platform { upgrades });
}

fn workshop(b: &mut Battle, o: usize) -> &mut Workshop {
    b.actor_mut(o).content_mut().get_or_default::<Workshop>()
}

fn device_state(b: &mut Battle, i: usize) -> &mut DeviceState {
    b.actor_mut(i).content_mut().get_or_default::<DeviceState>()
}

// Grant SP if the next charge is incomplete.
// A skill with stored charges can still
// receive SP toward another charge.
fn sp_below_cost(b: &Battle, i: usize) -> bool {
    let a = &b.actors()[i];
    a.current_sp_cost()
        .is_some_and(|cost| a.skill_points() < cost)
}

fn up(b: &Battle, i: usize) -> bool {
    let a = &b.actors()[i];
    a.alive && !a.hidden
}

fn on(b: &Battle, i: usize, c: Nasti, skill: usize) -> bool {
    up(b, i) && b.actors()[i].active && c.mode == skill
}

fn devices(b: &Battle, o: usize) -> impl Iterator<Item = usize> + '_ {
    (0..b.operator_count()).filter(move |&i| {
        up(b, i)
            && b.actors()[i].summon_owner() == Some(o)
            && b.actors()[i].unit_config::<Device>().is_some()
    })
}

fn reach(b: &Battle, i: usize, o: usize, c: Nasti) -> Vec<u16> {
    let a = &b.actors()[i];
    let mut keys = a.range_keys().to_vec();
    if c.combined {
        for j in devices(b, o) {
            let other = &b.actors()[j];
            let (r, col) = other.tile();
            if j != i && a.key() == other.key() && a.range_keys().contains(&((r * 21 + col) as u16))
            {
                keys.extend_from_slice(other.range_keys());
            }
        }
    }
    keys
}

fn ops_on_tiles(b: &Battle, keys: &[u16]) -> Vec<usize> {
    (0..b.actors().len())
        .filter(|&i| {
            let a = &b.actors()[i];
            let (r, c) = a.tile();
            a.is_operator()
                && a.alive
                && !a.hidden
                && keys.contains(&((r * 21 + c) as u16))
                && !a.is_isolated()
        })
        .collect()
}

// The opening allies, then those added later (a 规程 bench switch), in that order.
fn allies(b: &Battle) -> Vec<usize> {
    (0..b.actors().len())
        .filter(|&i| !b.actors()[i].is_enemy())
        .collect()
}

fn hold_protect(b: &mut Battle, i: usize, o: usize, value: f64) {
    if value > 0. {
        b.apply_strongest(
            i,
            "protect",
            T2_PERIOD + 0.05,
            value,
            json!({"physTakenMul":1.-value,"artsTakenMul":1.-value}),
            Some(o),
        );
    }
}

fn safety(b: &mut Battle, o: usize, c: Nasti) {
    if !up(b, o) {
        let w = workshop(b, o);
        w.ranged = false;
        w.sp_due.clear();
        return;
    }
    let ranged = b.actors().iter().enumerate().any(|(i, a)| {
        up(b, i)
            && a.enemy_definition()
                .is_some_and(|enemy| enemy.ranged_apply_way)
    });
    let w = workshop(b, o);
    w.ranged |= ranged;
    if !w.ranged {
        hold_protect(b, o, o, c.protect);
        return;
    }
    let mut who = vec![o];
    // 注意安全 also covers operators deployed during the battle.
    who.extend(allies(b).into_iter().filter(|&i| {
        let a = &b.actors()[i];
        i != o
            && up(b, i)
            && a.is_operator()
            && a.unit_content().is_some_and(|u| {
                matches!(
                    u.deployment_position,
                    Some(DeploymentPosition::Ranged | DeploymentPosition::Either)
                )
            })
    }));
    workshop(b, o).sp_due.retain(|i, _| who.contains(i));
    let now = b.time();
    for i in who {
        hold_protect(b, i, o, c.ranged_protect);
        if c.sp_period > 0. {
            let next = workshop(b, o).sp_due.entry(i).or_insert(now + c.sp_period);
            if now + 1e-9 >= *next {
                *next += c.sp_period;
                if sp_below_cost(b, i) {
                    b.gain_skill_points(i, 1., SpSource::Talent, SpGainOptions::default());
                }
            }
        }
    }
}

fn shield(b: &mut Battle, i: usize, key: &str, gain: f64, cap: f64, source: Option<usize>) {
    let a = b.actor_mut(i);
    let held = a.buffs().iter().find(|buff| buff.key == key);
    let hp = held.map_or(0., Buff::absorption);
    let value = (hp + gain).min(cap);
    if value > hp + 1e-9 {
        let mut f = held.cloned().unwrap_or_else(|| Buff::new(key, Value::Null));
        f.source = source;
        f.set_absorption(value);
        a.put(f);
    }
}

fn self_shield(b: &mut Battle, o: usize, c: Nasti) {
    workshop(b, o).shield_ticks += 1;
    if up(b, o) {
        let hp = b.actors()[o].max_hp();
        shield(
            b,
            o,
            SELF_SHIELD,
            hp * c.shield_rate,
            hp * c.shield_cap,
            None,
        );
    }
}

fn inspector_pulse(b: &mut Battle, i: usize, o: usize, c: Nasti) {
    let Some(Device {
        kind:
            DeviceKind::Inspector {
                sp,
                shield: gain,
                cap,
                loss,
                ..
            },
        ..
    }) = b.actors()[i].unit_config::<Device>().copied()
    else {
        return;
    };
    if !up(b, i) || !device_state(b, i).active {
        return;
    }
    let units = ops_on_tiles(b, &reach(b, i, o, c));
    let hp = if up(b, o) { b.actors()[o].max_hp() } else { 0. };
    let key = format!("nasti:shield:{}", o + 1);
    for j in units {
        b.gain_skill_points(j, sp, SpSource::Device, SpGainOptions::default());
        shield(b, j, &key, hp * gain, hp * cap, Some(o));
    }
    if loss > 0. {
        b.lose_hp(i, loss, Some(i), &["device"]);
    }
}

fn start_inspectors(b: &mut Battle, o: usize, c: Nasti) {
    let list: Vec<_> = devices(b, o)
        .filter(|&i| b.actors()[i].key() == CHR)
        .collect();
    let period = list
        .first()
        .and_then(|&j| b.actors()[j].unit_config::<Device>())
        .and_then(|d| match d.kind {
            DeviceKind::Inspector { period, .. } => Some(period),
            _ => None,
        })
        .unwrap_or(0.5);
    for &i in &list {
        device_state(b, i).active = true;
    }
    let w = workshop(b, o);
    w.shield_ticks = 0;
    w.cast += 1;
    let cast = w.cast;
    let still_on = move |b: &mut Battle| b.actors()[o].active && workshop(b, o).cast == cast;
    b.every_owned_effect(o, c.shield_period, false, move |b| {
        if !still_on(b) {
            return false;
        }
        self_shield(b, o, c);
        true
    });
    if list.is_empty() {
        return;
    }
    b.after_effect(CHR_FIRST, false, move |b| {
        if !still_on(b) {
            return;
        }
        for &i in &list {
            inspector_pulse(b, i, o, c);
        }
        b.every_owned_effect(o, period, false, move |b| {
            if !still_on(b) {
                return false;
            }
            for &i in &list {
                inspector_pulse(b, i, o, c);
            }
            true
        });
    });
}

fn platform_spawn(b: &mut Battle, i: usize, o: usize) {
    if !up(b, o) || workshop(b, o).platform.is_some() {
        return;
    }
    let tile = b.actors()[i].front_tile();
    let grid = b.battlefield();
    if !grid.can_stand(tile) || !grid.low(tile) || b.reserved(tile, None) {
        return;
    }
    let dir = b.actors()[i].dir.clone();
    if let Some(p) = b.spawn_kit_token(o, BLD, tile, platform_kit) {
        b.face_direction(p, &dir);
    }
}

fn build_tick(
    b: &mut Battle,
    i: usize,
    o: usize,
    c: Nasti,
    sp: [f64; 2],
    heal: [f64; 2],
    loss: [f64; 2],
) {
    let Some(p) = workshop(b, o).platform.filter(|&p| up(b, p)) else {
        return;
    };
    let (r, col) = b.actors()[p].tile();
    if !reach(b, i, o, c).contains(&((r * 21 + col) as u16)) {
        return;
    }
    let mode = usize::from(on(b, o, c, 2));
    let level = device_state(b, p).level;
    if level < 3 && sp_below_cost(b, p) {
        b.gain_skill_points(p, sp[mode], SpSource::Device, SpGainOptions::default());
    }
    // A device may always heal the operator standing on its platform.
    b.actor_mut(p).allow_heal_from(i);
    let options = HealOptions {
        ignore_heal_free: true,
        ..HealOptions::SELF
    };
    // Compare current HP to the current maximum, preserving the HP fraction after a maximum change.
    if level > 0
        && b.actors()[p].hp() < b.actors()[p].max_hp() - 1e-6
        && b.heal_with_options(
            i,
            p,
            b.actors()[p].max_hp() * heal[mode],
            HealOptions {
                self_heal: false,
                ..options
            },
        ) > 0.
    {
        b.lose_hp(i, b.actors()[i].max_hp() * loss[mode], Some(i), &["device"]);
    }
}

fn upgrade(b: &mut Battle, p: usize, upgrades: [[f64; 3]; 2]) {
    let state = device_state(b, p);
    state.level = (state.level + 1).min(3);
    let level = state.level;
    let a = b.actor_mut(p);
    if level == 1 {
        a.remove("nasti:platform:inert");
        let mut f = Buff::new("nasti:platform:block", json!({"blockCnt":1}));
        f.persist = true;
        a.put(f);
    } else {
        let [hp, def, res] = upgrades[level - 2];
        let mut f = Buff::new(
            "nasti:platform:attr",
            json!({"hpFlat":hp,"defFlat":def,"resFlat":res}),
        );
        f.persist = true;
        a.put(f);
        if level == 3 {
            let mut f = Buff::new("nasti:platform:top", Value::Null);
            f.persist = true;
            f.flags = json!({"noSp":true});
            a.put(f);
        }
    }
}

fn first_discount(b: &Battle, i: usize) -> f64 {
    summon_owner_config::<Nasti>(b, i).map_or(0., |(o, c)| {
        if b.actors()[o]
            .content()
            .get::<Workshop>()
            .is_some_and(|w| w.first)
        {
            c.first_cut
        } else {
            0.
        }
    })
}

pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, i| {
        if let Some(&c) = b.actors()[i].unit_config::<Nasti>() {
            b.set_device_stock(i, c.stock, 0.);
            b.every_owned_effect(i, T2_PERIOD, true, move |b| {
                safety(b, i, c);
                true
            });
        } else if let Some(Device {
            kind: DeviceKind::Builder { sp, heal, loss },
            ..
        }) = b.actors()[i].unit_config::<Device>().copied()
            && let Some((o, &c)) = summon_owner_config::<Nasti>(b, i)
        {
            b.every_owned_effect(i, 1., false, move |b| {
                if up(b, i) {
                    build_tick(b, i, o, c, sp, heal, loss);
                }
                true
            });
        }
    });
    h.on_deploy.on(0, false, |b, i, _| {
        if let Some(&c) = b.actors()[i].unit_config::<Nasti>() {
            b.recharge_devices(i, c.stock);
            let w = workshop(b, i);
            w.first = c.first_cut > 0.;
            w.ranged = false;
            w.sp_due.clear();
            return;
        }
        let Some(d) = b.actors()[i].unit_config::<Device>().copied() else {
            return;
        };
        let Some(o) = b.actors()[i].summon_owner() else {
            return;
        };
        match d.kind {
            DeviceKind::Platform { .. } => {
                workshop(b, o).platform = Some(i);
                // The 小工程师's "不会受到攻击" (the token text) is not the 高台's; its own flags came with the spawn.
                b.actor_mut(i).remove("trait:untargetable");
            }
            DeviceKind::Inspector { hp, .. } => {
                workshop(b, o).first = false;
                let a = b.actor_mut(i);
                a.set_current_hp(hp.min(a.max_hp()).max(1.));
                device_state(b, i).active = false;
            }
            DeviceKind::Builder { .. } => {
                workshop(b, o).first = false;
                platform_spawn(b, i, o);
            }
            DeviceKind::Quality { .. } => {
                workshop(b, o).first = false;
            }
        }
    });
    // When the device dies its aura drops at once, not at the next tick.
    h.on_death.on(10, false, |b, i| {
        if let Some(Device {
            kind: DeviceKind::Quality { .. },
            ..
        }) = b.actors()[i].unit_config::<Device>().copied()
        {
            device_aura(b, i, &format!("nasti:nstdef:{}", i + 1), &[], Value::Null);
        }
    });
    h.on_death.on(-10, false, |b, i| {
        let Some(d) = b.actors()[i].unit_config::<Device>().copied() else {
            return;
        };
        let Some(o) = b.actors()[i].summon_owner() else {
            return;
        };
        if matches!(d.kind, DeviceKind::Platform { .. }) {
            workshop(b, o).platform = None;
        } else {
            b.return_stocked_device(
                i,
                d.respawn,
                RedeployCost::DiscountedBase(first_discount),
            );
        }
    });
    h.on_death.on(0, false, |b, o| {
        if b.actors()[o].unit_config::<Nasti>().is_none() {
            return;
        }
        let list: Vec<_> = devices(b, o).collect();
        for i in list {
            b.withdraw_token(i);
        }
        let key = format!("nasti:shield:{}", o + 1);
        for i in allies(b) {
            b.actor_mut(i).remove(&key);
        }
        b.actor_mut(o).remove(SELF_SHIELD);
        if let Some(p) = workshop(b, o).platform
            && device_state(b, p).level < 3
        {
            b.knock_out(p);
        }
    });
    h.on_skill_open.on(0, false, |b, i, _| {
        if let Some(&c) = b.actors()[i].unit_config::<Nasti>() {
            if c.mode == 1 {
                start_inspectors(b, i, c);
            } else {
                b.recharge_devices(i, 1.);
            }
        } else if let Some(&d) = b.actors()[i].unit_config::<Device>() {
            match d.kind {
                DeviceKind::Inspector { heal, .. } => {
                    b.heal_with_options(
                        i,
                        i,
                        heal,
                        HealOptions {
                            ignore_heal_free: true,
                            ..HealOptions::SELF
                        },
                    );
                }
                DeviceKind::Platform { upgrades } => upgrade(b, i, upgrades),
                _ => {}
            }
        }
    });
    h.on_before_skill_cleanup.on(0, false, |b, o| {
        let Some(&c) = b.actors()[o].unit_config::<Nasti>().filter(|c| c.mode == 1) else {
            return;
        };
        if up(b, o) && c.shield_period > 0. {
            let duration = b.actors()[o].skill_definition().map_or(0., |s| s.duration);
            let bursts = (duration / c.shield_period + 1e-9).floor() as usize;
            for _ in workshop(b, o).shield_ticks..bursts.min(8) {
                self_shield(b, o, c);
            }
        }
        workshop(b, o).cast += 1;
        let list: Vec<_> = devices(b, o)
            .filter(|&i| b.actors()[i].key() == CHR)
            .collect();
        for i in list {
            if device_state(b, i).active {
                b.knock_out(i);
            }
        }
        b.recharge_devices(o, 1.);
    });
    // Only the inspector device matters here: nothing to do before one has entered the battle.
    on_matching_tick(h, 5, |a| a.key() == CHR, |b, _, slots| {
        for &i in slots {
            if b.actors()[i].key() != CHR || !up(b, i) {
                continue;
            }
            let Some(o) = b.actors()[i].summon_owner() else {
                continue;
            };
            let a = &b.actors()[i];
            let want = a.hp() >= a.max_hp() - 1e-9 || up(b, o) && b.actors()[o].active;
            let has = a.buffs().iter().any(|f| f.key == STOP);
            if want && !has {
                let mut f = Buff::new(STOP, Value::Null);
                f.flags = json!({"noSp":true});
                b.actor_mut(i).put(f);
            } else if !want && has {
                b.actor_mut(i).remove(STOP);
            }
        }
    });
    on_kit_tick::<Device>(h, |b, _, slots| {
        for &i in slots {
            let Some(Device {
                kind:
                    DeviceKind::Quality {
                        defense,
                        active_defense,
                        block,
                        loss,
                    },
                ..
            }) = b.actors()[i].unit_config::<Device>().copied()
            else {
                continue;
            };
            if !up(b, i) {
                // The aura drops at the first tick the device is off the field, and S1's HP loss starts its
                // 1 s wait anew when the device is back.
                let key = format!("nasti:nstdef:{}", i + 1);
                if b.actors()
                    .iter()
                    .any(|a| a.buffs().iter().any(|f| f.key == key))
                {
                    device_aura(b, i, &key, &[], Value::Null);
                }
                if let Some(d) = b.actor_mut(i).content_mut().get_mut::<DeviceState>() {
                    d.active = false;
                }
                continue;
            }
            let Some((o, &c)) = summon_owner_config::<Nasti>(b, i) else {
                continue;
            };
            let active = on(b, o, c, 0);
            let who = ops_on_tiles(b, &reach(b, i, o, c));
            let m = if active && block != 0. {
                json!({"defPct":active_defense,"blockCnt":block})
            } else {
                json!({"defPct":if active { active_defense } else { defense }})
            };
            device_aura(b, i, &format!("nasti:nstdef:{}", i + 1), &who, m);
            let now = b.time();
            let d = device_state(b, i);
            if !active {
                d.active = false;
                continue;
            }
            if !d.active {
                d.active = true;
                d.next_loss = now + 1.;
            }
            if now + 1e-9 >= d.next_loss {
                d.next_loss += 1.;
                if loss > 0. {
                    b.lose_hp(i, b.actors()[i].max_hp() * loss, Some(i), &["device"]);
                }
            }
        }
    });
}
