// 维娜·维多利亚 and her summoned lion.
use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DamageEvent, Flag, StatusEvent, hooks::Hooks};
use std::{collections::BTreeSet, rc::Rc};
const LION: &str = "token_10040_siege2_vlion";
const NINE: [[i32; 2]; 9] = [
    [1, -1],
    [1, 0],
    [1, 1],
    [0, -1],
    [0, 0],
    [0, 1],
    [-1, -1],
    [-1, 0],
    [-1, 1],
];
const CROSS: [[i32; 2]; 5] = [[0, 0], [1, 0], [-1, 0], [0, 1], [0, -1]];
pub(super) const SKILLS: &[&str] = &["skchr_siege2_1", "skchr_siege2_2", "skchr_siege2_3"];
#[derive(Clone, Debug)]
struct Siege {
    mode: u8,
    default: bool,
    area: Range,
    hit_area: Range,
    scale: f64,
    sp: f64,
    need: usize,
    frag: f64,
    trem_mul: f64,
    trem: [f64; 2],
    dr: f64,
    atk: f64,
    aspd: f64,
}
#[derive(Debug, Default)]
struct Trembled(BTreeSet<usize>);
fn lion(u: &mut UnitContent, d: &Value) {
    u.install_owned_hooks = Some(|b, i| {
        b.hooks_mut().on_deploy.on_owned(i, 0, false, |b, i, _| {
            if b.hook_owner() == Some(i) {
                b.bind_to_owner_skill(i);
            }
        });
    });
    if d["trait"].as_str().is_some_and(|s| s.contains("真实伤害")) {
        u.profile.damage = DamageType::True;
    }
}
pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    let tb = &d["traitBb"];
    let area = grid(&d["namedTalents"][0]["rangeGrid"]).unwrap_or_else(|| NINE.to_vec());
    let sk_grid = grid(&d["skill"]["rangeGrid"]);
    let mode =
        skill_index(SKILLS, &s.id).ok_or_else(|| format!("unknown kit skill {}", s.id))? as u8 + 1;
    let normal = n(t1, "not_combat_normal", n(t1, "not_combat", 0.));
    u.kit_config = Some(Rc::new(Siege {
        mode,
        default: d["loadout"]["skillIsDefault"] != false,
        area,
        hit_area: sk_grid.clone().unwrap_or_else(|| CROSS.to_vec()),
        scale: n(bb, "atk_scale", 0.),
        sp: n(bb, "sp_recovery_per_sec", 0.),
        need: n(bb, "buff_stack_cnt", 2.).max(1.) as usize,
        frag: n(tb, "damage_scale", 1.) - 1.,
        trem_mul: n(&d["moduleTalents"], "damage_scale", 1.),
        trem: [normal, n(t1, "not_combat_elite", normal)],
        dr: n(t, "damage_resistance", 0.),
        atk: n(t, "atk", 0.),
        aspd: n(tb, "attack_speed", 0.),
    }));
    if mode == 1 {
        s.kind = SkillKind::Instant;
        s.attack.enabled = true;
    } else {
        s.mods.push(("atkPct".into(), n(bb, "atk", 0.)));
        s.max_targets =
            Some(n(bb, "attack@max_target", if mode == 2 { 2. } else { 1. }).max(1.) as usize);
        if mode == 2 {
            s.kind = SkillKind::Toggle;
            s.range = sk_grid;
        } else {
            s.kind = SkillKind::Duration;
            let bat = n(bb, "base_attack_time", 0.);
            bat_layered(
                &d["skill"],
                &mut s.mods,
                (if bat < 0. { bat / u.stats.bat } else { bat }).max(-0.9),
            );
            s.attack.damage = Some(DamageType::True);
            s.attack.enabled = true;
        }
    }
    u.install_owned_hooks = Some(install_owned);
    u.board_token = Some(|_, u, d| {
        if u.id != LION {
            return Ok(false);
        }
        lion(u, d);
        Ok(true)
    });
    Ok(())
}
fn buff(b: &mut Battle, i: usize, key: &str, mods: Value) {
    let mut v = Buff::new(key, mods);
    v.left = 0.4;
    b.actor_mut(i).put(v);
}
fn pulse(b: &mut Battle, i: usize, c: &Siege) {
    let mut allies = b.side_units_in_grid(i, Some(&c.area), Some(false), 0, false);
    allies.retain(|&j| !b.actors()[j].device && (j == i || !b.actors()[j].flag(Flag::Isolated)));
    if !allies.contains(&i) {
        allies.push(i);
    }
    let n = allies.len() - 1;
    if c.dr > 0. {
        for j in allies {
            buff(b, j, "siege2:sigh", json!({"physTakenMul":1.-c.dr}));
        }
    }
    if n > 0 && c.atk != 0. {
        buff(b, i, "siege2:kings", json!({"atkPct":c.atk*n as f64}));
    }
    if c.aspd != 0. && !b.actors()[i].is_blocking() {
        buff(b, i, "siege2:free", json!({"aspd":c.aspd}));
    }
    if c.mode == 2 && c.sp > 0. && n >= c.need {
        buff(b, i, "siege2:homeland", json!({"spRecoveryFlat":c.sp}));
    }
    if c.frag > 0. {
        for j in 0..b.actors().len() {
            let a = &b.actors()[j];
            if a.is_enemy()
                && a.alive
                && a.blocker
                    .is_some_and(|s| s == i || b.actors()[s].summon_owner() == Some(i))
            {
                let mut e = StatusEvent::new(Status::Fragile, 0.4);
                e.value = Some(c.frag);
                b.apply_status(Some(i), j, e);
            }
        }
    }
}
fn install_owned(b: &mut Battle, i: usize) {
    let c = b.actors()[i].unit_config::<Siege>().unwrap().clone();
    if c.default {
        b.hooks_mut().on_tick.on_owned(i, 0, false, |b, _| {
            let i = b.hook_owner().unwrap();
            let a = &b.actors()[i];
            if !a.alive || !a.active {
                return;
            }
            let c = a.unit_config::<Siege>().unwrap();
            let mut keys = Vec::new();
            for j in b.side_units_in_grid(i, Some(&c.area), Some(false), 0, false) {
                for &k in b.actors()[j].blocked_enemies() {
                    if b.actors()[k].alive {
                        let (r, c) = b.actors()[k].tile();
                        keys.push((r, c));
                    }
                }
            }
            b.set_extra_range(i, keys);
        });
    }
    b.hooks_mut()
        .on_damage_taken
        .on_owned(i, 0, false, |b, j, e, _| {
            let i = b.hook_owner().unwrap();
            if e.source != Some(i) || !b.actors()[j].is_field_enemy() {
                return;
            }
            let Some(c) = b.actors()[i].unit_config::<Siege>() else {
                return;
            };
            let dur = c.trem[usize::from(b.actors()[j].elite_or_boss())];
            if dur > 0.
                && b.actor_mut(i)
                    .content_mut()
                    .get_or_default::<Trembled>()
                    .0
                    .insert(j)
                && b.actors()[j].alive
            {
                b.status(i, j, Status::Tremble, dur);
            }
        });
    if c.trem_mul > 1. {
        b.hooks_mut()
            .on_damage_hit
            .on_owned(i, 0, false, |b, j, e| {
                let Some(i) = e.source else { return };
                let t = &b.actors()[j];
                if !t.is_field_enemy()
                    || !(t.flag(Flag::Tremble) || t.buffs.iter().any(|v| v.key == "tremble"))
                {
                    return;
                }
                let o = b.actors()[i].summon_owner().unwrap_or(i);
                if b.hook_owner() != Some(o) {
                    return;
                }
                if let Some(c) = b.actors()[o]
                    .unit_config::<Siege>()
                    .filter(|c| c.trem_mul > 1.)
                {
                    e.multiplier *= c.trem_mul;
                }
            });
    }
    if c.mode == 3 {
        b.hooks_mut()
            .on_skill_open
            .on_owned(i, 0, false, |b, i, _| {
                if b.hook_owner() != Some(i) {
                    return;
                }
                let Some(c) = b.actors()[i].unit_config::<Siege>().filter(|c| c.mode == 3) else {
                    return;
                };
                let life = b.actors()[i].time_left;
                for p in b.free_ground_tiles_in_grid(i, &c.area, false) {
                    if let Some(j) = b.spawn_kit_token(i, LION, p, lion) {
                        if life > 0. && life.is_finite() {
                            b.expire_token_after(j, life);
                        }
                    }
                }
            });
        b.hooks_mut()
            .on_before_skill_cleanup
            .on_owned(i, 0, false, |b, i| {
                if b.hook_owner() != Some(i) {
                    return;
                }
                if b.actors()[i]
                    .unit_config::<Siege>()
                    .is_some_and(|c| c.mode == 3)
                {
                    for j in b.bound_skill_tokens(i) {
                        b.withdraw_token(j);
                    }
                    b.set_extra_range(i, vec![]);
                }
            });
    }
    b.every_owned_effect(i, 0.25, false, move |b| {
        if b.actors()[i].alive {
            pulse(b, i, &c);
        }
        true
    });
}

pub(super) fn install(h: &mut Hooks) {
    h.on_attack_hit.on(0, false, |b, i, _, impact| {
        if !impact.is_skill() {
            return;
        }
        let Some(c) = b.actors()[i].unit_config::<Siege>().filter(|c| c.mode == 1) else {
            return;
        };
        let scale = c.scale;
        for j in b.side_units_in_grid(i, Some(&c.hit_area), Some(true), 0, false) {
            if b.actors()[j].alive && !b.actors()[j].is_flying() {
                let mut e =
                    DamageEvent::new(Some(i), DamageType::True, b.actors()[i].s.atk * scale);
                e.is_skill = true;
                e.tags = vec!["skill"];
                b.deal_damage(j, e);
            }
        }
    });
}
