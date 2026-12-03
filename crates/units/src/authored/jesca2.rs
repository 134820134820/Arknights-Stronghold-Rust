// server/sim/content/kits/ops/op-jesca2.js
use super::*;
use serde_json::json;
use simcore_engine::engine::{SpGainOptions, SpSource};
use simcore_engine::{
    engine::{Actor, Battle, Buff, DT, DamageEvent, Flag},
    math::hypot,
};
use std::{collections::BTreeSet, rc::Rc};
pub(super) const SKILLS: &[&str] = &["skchr_jesca2_1", "skchr_jesca2_2", "skchr_jesca2_3"];
const SHIELD: &str = "token_10032_jesca2_jckshd";
const DEF: &str = "talent:jesca2:def";
const GUARD: &str = "skill:jesca2:shield";
#[derive(Debug, Clone, Copy)]
struct Guard {
    mode: usize,
    def: f64,
    skill_def: f64,
    extra_life: f64,
    sp: f64,
    prob: f64,
    cut: f64,
    cap: f64,
    scale: f64,
    radius: f64,
    stun: f64,
    reveal: bool,
}
#[derive(Debug, Clone, Copy)]
struct Shield {
    life: f64,
    respawn: f64,
    taunt: f64,
}
#[derive(Debug, Default)]
struct ShieldTime {
    end: f64,
    extended: bool,
    cut: f64,
}
#[derive(Debug)]
struct Shell {
    x: f64,
    y: f64,
    tx: f64,
    ty: f64,
    atk: f64,
}
#[derive(Debug, Default)]
struct Field {
    dir: Option<String>,
    bomb: bool,
    shells: Vec<Shell>,
    dodged: BTreeSet<usize>,
}
fn field(b: &mut Battle, o: usize) -> &mut Field {
    b.actor_mut(o).content_mut().get_or_default::<Field>()
}

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    k: &mut SkillContent,
) -> Result<(), String> {
    let mode = skill_index(SKILLS, &k.id).ok_or_else(|| format!("unknown kit skill {}", k.id))? + 1;
    let bb = &d["skill"]["bb"];
    let t = &d["namedTalents"];
    let sp = &t[1]["bb"];
    let c = Guard {
        mode,
        def: n(&t[0]["bb"], "def", 0.),
        skill_def: if mode == 1 {
            n(bb, "def", 0.)
        } else if mode == 3 {
            n(bb, "jesca2_s_3_token[def].def", 0.)
        } else {
            0.
        },
        extra_life: if mode == 1 { n(bb, "duration", 0.) } else { 0. },
        sp: n(sp, "sp", 0.),
        prob: n(sp, "prob", 0.),
        cut: n(sp, "respawn_time", 0.),
        cap: n(sp, "respawn_time_max", 0.),
        scale: n(bb, "attack@extrabomb.atk_scale", 2.5),
        radius: n(bb, "attack@extrabomb.projectile_range", 1.7),
        stun: n(bb, "attack@extrabomb.stun", 5.),
        reveal: d["moduleActive"] == true && d["loadout"]["moduleId"] == "uniequip_002_jesca2",
    };
    attack_bonus(k, bb);
    match mode {
        1 => {
            k.kind = SkillKind::Toggle;
            k.rule = SkillTrigger::SpFull;
            push_mod(&mut k.mods, "defPct", n(bb, "def", 0.));
        }
        2 => {
            k.kind = SkillKind::Duration;
            k.range = grid(&d["skill"]["rangeGrid"]);
            k.no_range_extend = true;
            let p = n(bb, "prob", 0.);
            push_mod(&mut k.mods, "dodgePhys", p);
            push_mod(&mut k.mods, "dodgeArts", p);
        }
        _ => {
            k.kind = SkillKind::Ammo;
            k.ammo = n(bb, "attack@trigger_time", 20.) as usize;
            k.range_extend = Some(n(bb, "ability_range_forward_extend", 1.) as i32);
            push_mod(&mut k.mods, "defPct", n(bb, "jesca2_s_3[def].def", 0.));
        }
    }
    if mode != 1 {
        bat_layered(
            &d["skill"],
            &mut k.mods,
            bat_mod(n(bb, "base_attack_time", 0.), u.stats.bat, false),
        );
    }
    let ext = n(&d["traitBb"], "ability_range_forward_extend", 0.);
    if ext > 0. {
        u.talents.push(Talent::Permanent {
            key: "module:jesca2:range".into(),
            mods: vec![("rangeExtend".into(), ext)],
        });
    }
    u.kit_config = Some(Rc::new(c));
    u.board_token = Some(shield_kit);
    Ok(())
}
// op-jesca2.js shieldKit
fn shield_kit(_: &UnitContent, u: &mut UnitContent, raw: &Value) -> Result<bool, String> {
    if u.id != SHIELD {
        return Ok(false);
    }
    let t = raw["talents"]
        .as_array()
        .and_then(|v| v.iter().find(|x| x["bb"]["duration"].is_number()))
        .map(|v| &v["bb"])
        .unwrap_or(&Value::Null);
    u.profile.no_attack = true;
    u.skill = None;
    u.kit_config = Some(Rc::new(Shield {
        life: n(t, "duration", 50.),
        taunt: n(t, "taunt_level", 1.),
        respawn: u.stats.respawn_time,
    }));
    Ok(true)
}
fn shields(b: &Battle, o: usize) -> Vec<usize> {
    (0..b.operator_count())
        .filter(|&j| {
            let a = &b.actors()[j];
            a.summon_owner() == Some(o) && a.unit_config::<Shield>().is_some()
        })
        .collect()
}
fn beside(a: &Actor, s: &Actor) -> bool {
    let (r, c) = a.tile();
    let (y, x) = s.tile();
    (r - y).abs() + (c - x).abs() == 1
}
fn mark(b: &Battle, o: usize) -> bool {
    shields(b, o)
        .into_iter()
        .any(|j| b.actors()[j].alive && beside(&b.actors()[o], &b.actors()[j]))
}
fn direction(d: &str) -> (i32, i32) {
    match d {
        "LEFT" => (0, -1),
        "UP" => (1, 0),
        "DOWN" => (-1, 0),
        _ => (0, 1),
    }
}
// op-jesca2.js talent aura
fn aura(b: &mut Battle, o: usize, c: Guard) {
    let a = &b.actors()[o];
    if c.def <= 0. || !a.alive || !mark(b, o) {
        return;
    }
    let (r, col) = a.tile();
    let (y, x) = direction(&a.dir);
    let back = (r - y, col - x);
    let j = b
        .ally_occupying_tile(back)
        .filter(|&j| !b.actors()[j].is_device());
    for j in std::iter::once(o).chain(j) {
        if b.actors()[j].buffs().iter().any(|v| {
            v.key == DEF
                && v.source != Some(o)
                && n(v.mods(), "defPct", 0.) > c.def
                && v.left > 0.05
        }) {
            continue;
        }
        let mut v = Buff::new(DEF, json!({"defPct":c.def}));
        v.left = 0.25;
        v.source = Some(o);
        b.actor_mut(j).put(v);
    }
}
// op-jesca2.js fireBomb / farthestAhead
fn fire_bomb(b: &mut Battle, o: usize) {
    let a = &b.actors()[o];
    let (r, c) = a.tile();
    let (dr, dc) = direction(&a.dir);
    let k = b
        .unit_range(o)
        .iter()
        .filter(|p| p[0] == 0)
        .map(|p| p[1])
        .max()
        .unwrap_or(0)
        .max(0);
    let s = Shell {
        x: a.x,
        y: a.y,
        tx: (c + dc * k) as f64,
        ty: (r + dr * k) as f64,
        atk: a.attack(),
    };
    field(b, o).shells.push(s);
    b.actor_mut(o).start_attack_interval();
}
// op-jesca2.js explode
fn explode(b: &mut Battle, o: usize, s: &Shell, c: Guard) {
    field(b, o).dodged.clear();
    for j in b.foes_in_radius((s.x, s.y), c.radius) {
        if !b.actors()[j].alive {
            continue;
        }
        let mut hit = DamageEvent::new(Some(o), DamageType::Phys, s.atk * c.scale);
        hit.is_skill = true;
        hit.tags = vec!["skill", "jesca2:bomb"];
        b.deal_damage(j, hit);
        if b.actors()[j].alive && !field(b, o).dodged.contains(&j) {
            b.status(o, j, Status::Stun, c.stun);
        }
    }
    field(b, o).dodged.clear();
}
// op-jesca2.js flyShells
fn fly_shells(b: &mut Battle, o: usize, c: Guard) {
    let mut shells = std::mem::take(&mut field(b, o).shells);
    shells.retain_mut(|s| {
        let (dx, dy) = (s.tx - s.x, s.ty - s.y);
        let d = hypot(dx, dy);
        let step = 5. * DT;
        let mut hit = !b.foes_in_radius((s.x, s.y), 0.5).is_empty();
        if !hit {
            if d <= step {
                s.x = s.tx;
                s.y = s.ty;
                hit = true;
            } else {
                s.x += dx / d * step;
                s.y += dy / d * step;
                hit = !b.foes_in_radius((s.x, s.y), 0.5).is_empty();
            }
        }
        if hit {
            explode(b, o, s, c);
        }
        !hit
    });
    field(b, o).shells = shells;
}
fn tick_guard(b: &mut Battle, i: usize, c: Guard) {
    for j in shields(b, i) {
        let a = &b.actors()[j];
        if !a.alive {
            continue;
        }
        let want = if b.actors()[i].alive && b.actors()[i].active && beside(&b.actors()[i], a) {
            c.skill_def
        } else {
            0.
        };
        let held = a.buffs().iter().find(|v| v.key == GUARD);
        if want > 0. {
            if !held.is_some_and(|v| n(v.mods(), "defPct", 0.) == want) {
                let mut v = Buff::new(GUARD, json!({"defPct":want}));
                v.source = Some(i);
                b.actor_mut(j).put(v);
            }
        } else if held.is_some() {
            b.actor_mut(j).remove(GUARD);
        }
    }
    if c.mode == 3 {
        let a = &b.actors()[i];
        if a.content.get::<Field>().is_some_and(|f| f.bomb)
            && a.active
            && a.can_act()
            && !a.flag(Flag::Disarm)
        {
            field(b, i).bomb = false;
            fire_bomb(b, i);
        }
        fly_shells(b, i, c);
    }
}

fn tick_shield(b: &mut Battle, i: usize) {
    if !b.actors()[i].alive {
        return;
    }
    let Some((o, &c)) = summon_owner_config::<Guard>(b, i) else {
        return;
    };
    let ext = c.extra_life > 0.
        && b.actors()[o].alive
        && b.actors()[o].active
        && beside(&b.actors()[o], &b.actors()[i]);
    let now = b.time();
    let t = b.actor_mut(i).content_mut().get_or_default::<ShieldTime>();
    if ext && !t.extended {
        t.extended = true;
        t.end += c.extra_life;
    }
    if now + 1e-9 >= t.end {
        b.withdraw_token(i);
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, i| {
        if let Some(c) = b.actors()[i].unit_config::<Guard>().copied() {
            if c.def > 0. {
                b.every_owned_effect(i, 0.2, true, move |b| {
                    aura(b, i, c);
                    true
                });
            }
            if c.reveal {
                // jesca2_equip_1_x_p1 buff jesca2_e_002_t: AuraAbility, lifeTimeType 2 -> refreshed every tick.
                super::tier1::reveal_aura(b, i);
            }
            b.hooks_mut().on_tick.on_owned(i, 0, false, |b, _| {
                let i = b.hook_owner().unwrap();
                let c = *b.actors()[i].unit_config::<Guard>().unwrap();
                tick_guard(b, i, c);
            });
        } else if b.actors()[i].unit_config::<Shield>().is_some() {
            b.hooks_mut().on_tick.on_owned(i, 0, false, |b, _| {
                tick_shield(b, b.hook_owner().unwrap());
            });
        }
    });
    // shieldKit installs its permanent buff before the initial battle snapshot.
    h.on_roster_setup.on(0, false, |b| {
        for i in 0..b.operator_count() {
            if let Some(c) = b.actors()[i].unit_config::<Shield>() {
                let mut v = Buff::new("jesca2:shield:abnormal", json!({"taunt":c.taunt}));
                v.flags = json!({"noHeal":true});
                v.persist = true;
                b.actor_mut(i).put(v);
            }
        }
    });
    h.on_deploy.on(0, false, |b, i, _| {
        if b.actors()[i].unit_config::<Guard>().is_some() {
            for j in shields(b, i) {
                if !b.actors()[j].alive {
                    b.ready_hand_token(j);
                }
            }
            return;
        }
        if let Some(dev) = b.actors()[i].unit_config::<Shield>().copied() {
            let Some((o, &c)) = summon_owner_config::<Guard>(b, i) else {
                return;
            };
            let end = b.time() + dev.life;
            b.actor_mut(i).content_mut().insert(ShieldTime {
                end,
                ..Default::default()
            });
            if b.actors()[o].alive && beside(&b.actors()[o], &b.actors()[i]) {
                let (r, col) = b.actors()[o].tile();
                let (y, x) = b.actors()[i].tile();
                let dir = if x > col {
                    "RIGHT"
                } else if x < col {
                    "LEFT"
                } else if y > r {
                    "UP"
                } else {
                    "DOWN"
                };
                let was = b.actors()[o].dir.clone();
                field(b, o).dir.get_or_insert(was);
                b.actor_mut(i).set_facing(dir);
                b.face_direction(o, dir);
                if c.mode == 3 && b.actors()[o].active {
                    field(b, o).bomb = true;
                }
            }
            aura(b, o, c);
        }
    });
    h.on_death.on(0, false, |b, i| {
        if b.actors()[i].unit_config::<Guard>().is_some() {
            for j in shields(b, i) {
                b.knock_out(j);
            }
        }
    });
    h.on_death.on(-10, false, |b, j| {
        if let Some(c) = b.actors()[j].unit_config::<Shield>().copied() {
            let Some(o) = b.actors()[j].summon_owner() else {
                return;
            };
            if let Some(dir) = field(b, o).dir.take() {
                b.face_direction(o, &dir);
            }
            let t = b.actor_mut(j).content_mut().get_or_default::<ShieldTime>();
            let cut = std::mem::take(&mut t.cut);
            b.respawn_hand_token_after(j, (c.respawn - cut).max(0.), 0.1);
        }
    });
    h.on_skill_open.on(0, false, |b, o, _| {
        if b.actors()[o]
            .unit_config::<Guard>()
            .is_some_and(|c| c.mode == 3)
        {
            let ready = mark(b, o);
            field(b, o).bomb = ready;
        }
    });
    h.on_before_skill_cleanup.on(0, false, |b, o| {
        if b.actors()[o]
            .unit_config::<Guard>()
            .is_some_and(|c| c.mode == 3)
        {
            field(b, o).bomb = false;
        }
    });
    h.on_damage_taken.on(0, false, |b, j, d, _| {
        if d.tags.contains(&"hpLoss")
            || d.kind == DamageType::Element
            || b.actors()[j].unit_config::<Shield>().is_none()
        {
            return;
        }
        let Some((o, &c)) = summon_owner_config::<Guard>(b, j) else {
            return;
        };
        if c.prob <= 0.
            || !b.actors()[o].alive
            || !beside(&b.actors()[o], &b.actors()[j])
            || b.rng_draw() >= c.prob
        {
            return;
        }
        b.gain_skill_points(o, c.sp, SpSource::Talent, SpGainOptions::default());
        if c.cut > 0. && c.cap > 0. {
            let t = b.actor_mut(j).content_mut().get_or_default::<ShieldTime>();
            t.cut = c.cap.min(t.cut + c.cut.abs());
        }
    });
    h.on_dodge.on(0, false, |b, j, d, _| {
        if let Some(o) = d.source.filter(|_| d.tags.contains(&"jesca2:bomb")) {
            field(b, o).dodged.insert(j);
        }
    });
}
