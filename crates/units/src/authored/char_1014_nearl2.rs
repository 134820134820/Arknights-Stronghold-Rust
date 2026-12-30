// 耀骑士临光 and her summoned sword.
use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DamageEvent, hooks::Hooks};
use std::collections::BTreeMap;
const SUN: &str = "token_10019_nearl2_sword";
const PLUS: [[i32; 2]; 5] = [[0, 0], [1, 0], [-1, 0], [0, 1], [0, -1]];
pub(super) const SKILLS: &[&str] = &["skchr_nearl2_1", "skchr_nearl2_2", "skchr_nearl2_3"];
#[derive(Debug, Clone)]
struct Nearl {
    mode: u8,
    default: bool,
    area: Range,
    dawn: f64,
    stun: f64,
    shield: i32,
    delay: [f64; 2],
    stand: f64,
    aspd: f64,
    hp: f64,
}
#[derive(Debug, Clone)]
struct Sun {
    area: Range,
    scale: f64,
    stun: f64,
}
#[derive(Debug, Default)]
struct Last {
    track_nearl: bool,
    swords: BTreeMap<Option<usize>, usize>,
    nearl: BTreeMap<Option<usize>, usize>,
}
#[derive(Debug, Default)]
struct Dawn {
    stood: bool,
    combo: bool,
    times: usize,
    sun: Option<usize>,
}
fn sword(u: &mut UnitContent, d: &Value) {
    u.install_owned_hooks = Some(install_sword);
    u.profile.blocked_scale = n(&d["traitBb"], "atk_scale", 1.);
    u.kit_config = Some(std::sync::Arc::new(Sun {
        area: grid(&d["skill"]["rangeGrid"]).unwrap_or_else(|| PLUS.to_vec()),
        scale: n(&d["skill"]["bb"], "atk_scale", 0.),
        stun: n(&d["skill"]["bb"], "stun", 0.),
    }));
}
pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let t = &d["namedTalents"];
    let tb = &d["traitBb"];
    let bb = &d["skill"]["bb"];
    let mode =
        skill_index(SKILLS, &s.id).ok_or_else(|| format!("unknown kit skill {}", s.id))? as u8 + 1;
    let pierce = n(&t[1]["bb"], "def_penetrate", 0.);
    if pierce != 0. {
        u.talents.push(Talent::Permanent {
            key: "nearl2:dawn".into(),
            mods: vec![("defIgnorePct".into(), pierce)],
        });
    }
    s.mods.push(("atkPct".into(), n(bb, "atk", 0.)));
    if mode == 2 {
        s.timed_at_deployment(n(&d["skill"], "duration", 22.));
    } else {
        s.range = grid(&d["skill"]["rangeGrid"]);
        if mode == 1 {
            s.kind = SkillKind::Toggle;
            s.mods.push(("aspd".into(), n(bb, "attack_speed", 0.)));
        } else {
            s.kind = SkillKind::Duration;
            s.mods.push(("defPct".into(), n(bb, "def", 0.)));
        }
    }
    u.kit_config = Some(std::sync::Arc::new(Nearl {
        mode,
        default: d["loadout"]["skillIsDefault"] != false,
        area: grid(&t[0]["rangeGrid"]).unwrap_or_else(|| PLUS.to_vec()),
        dawn: n(&t[0]["bb"], "atk_scale", 0.),
        stun: n(&t[0]["bb"], "stun", 0.),
        shield: n(bb, "times", 0.) as i32,
        delay: [
            n(bb, "respawn_time", 1.),
            n(bb, "nearl2_s_2[withdraw][combo].respawn_time", 1.),
        ],
        stand: n(tb, "value", 0.),
        aspd: n(tb, "attack_speed", 0.),
        hp: n(tb, "hp_ratio", 1.),
    }));
    u.board_token = Some(|_, u, d| {
        if u.id != SUN {
            return Ok(false);
        }
        sword(u, d);
        Ok(true)
    });
    u.install_owned_hooks = Some(install_nearl);
    Ok(())
}
fn kaz(b: &Battle, unit: usize, exclude_self: bool) -> bool {
    b.content()
        .get::<Last>()
        .and_then(|s| {
            let last = if exclude_self { &s.nearl } else { &s.swords };
            last.get(&b.actors()[unit].field_seat())
        })
        .is_some_and(|&i| {
            (!exclude_self || i != unit)
                && super::group_tag::has_group_tag(&b.actors()[i], "kazimierz")
        })
}
fn burst(
    b: &mut Battle,
    i: usize,
    area: &Range,
    count: usize,
    scale: f64,
    stun: f64,
    token: bool,
    skill: bool,
) {
    let owner = if token {
        b.actors()[i].summon_owner().unwrap_or(i)
    } else {
        i
    };
    let amt = b.actors()[owner].s.atk * scale;
    let mut targets = b.side_units_in_grid(i, Some(area), Some(true), 0, false);
    targets.retain(|&j| !b.actors()[j].is_flying() && b.can_target_with_profile(i, j));
    for j in targets {
        for _ in 0..count {
            if !b.actors()[j].alive {
                break;
            }
            if token && amt <= 0. {
                continue;
            }
            let mut d = DamageEvent::classified(
                Some(i), DamageType::True, amt,
                DamagePath::Melee,
                AttackType::Normal,
            );
            d.is_skill = skill;
            d.can_dodge = !token;
            d.tags = if token {
                ["summon", "burst"].into()
            } else if skill {
                ["skill"].into()
            } else {
                ["talent"].into()
            };
            b.deal_damage(j, d);
        }
        if stun > 0. && b.actors()[j].alive {
            b.status(i, j, Status::Stun, stun);
        }
    }
}
pub(super) fn install(h: &mut Hooks) {
    h.on_deploy.on(-100, false, |b, i, _| {
        let a = &b.actors()[i];
        if !a.device && !a.is_summon() && !a.is_enemy() {
            let seat = a.field_seat();
            // The sword tracker is global; the operator kit starts tracking only once installed.
            let last = b.content_mut().get_or_default::<Last>();
            last.swords.insert(seat, i);
            if last.track_nearl {
                last.nearl.insert(seat, i);
            }
        }
    });
}

fn install_sword(b: &mut Battle, owner: usize) {
    let h = b.hooks_mut();
    h.on_deploy.on_owned(owner, 0, false, |b, i, _| {
        if b.hook_owner() == Some(i) {
            b.bind_to_owner_skill(i);
        }
    });
    h.on_deploy.on_owned(owner, 0, false, |b, i, _| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let s = b.actors()[i].unit_config::<Sun>().cloned().unwrap();
        burst(
            b,
            i,
            &s.area,
            1 + usize::from(kaz(b, i, false)),
            s.scale,
            s.stun,
            true,
            true,
        );
    });
}

fn install_nearl(b: &mut Battle, owner: usize) {
    let cfg = b.actors()[owner].unit_config::<Nearl>().unwrap();
    let default_skill = cfg.default;
    let has_stand = cfg.stand > 0.;
    b.content_mut().get_or_default::<Last>().track_nearl = true;
    let h = b.hooks_mut();
    if default_skill {
        h.on_damage_hit.from_unit(owner, 0, false, |b, i, j, e| {
            if !e.is_attack() {
                return;
            }
            let a = &b.actors()[i];
            if a.active
                && b.actors()[j].blocker.is_some_and(|k| {
                    i == k || a.content.get::<Dawn>().and_then(|v| v.sun) == Some(k)
                })
            {
                e.kind = DamageType::True;
            }
        });
    }
    h.on_deploy.on_owned(owner, 0, false, |b, i, _| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let c = b.actors()[i].unit_config::<Nearl>().cloned().unwrap();
        if c.dawn > 0. {
            let times = 1 + usize::from(kaz(b, i, true));
            b.actor_mut(i).content_mut().get_or_default::<Dawn>().times = times;
            burst(b, i, &c.area, times, c.dawn, c.stun, false, false);
        }
    });
    if has_stand {
        h.on_deploy.on_owned(owner, 0, false, |b, i, _| {
            if b.hook_owner() == Some(i) {
                b.actor_mut(i).content_mut().get_or_default::<Dawn>().stood = false;
            }
        });
        h.on_fatal
            .on_owned(owner, fatal_order::TALENT, false, |b, i, _, _, outcome| {
                if b.hook_owner() != Some(i) {
                    return;
                }
                let c = b.actors()[i].unit_config::<Nearl>().cloned().unwrap();
                if !outcome.is_lethal() || b.actors()[i].content.get::<Dawn>().is_some_and(|d| d.stood) {
                    return;
                }
                outcome.hold();
                let d = b.actor_mut(i).content_mut().get_or_default::<Dawn>();
                d.stood = true;
                let times = d.times.max(1);
                b.actor_mut(i).put(Buff::new(
                    "nearl2:stand",
                    json!({"hpMul":(1.-c.stand).max(0.05),"aspd":c.aspd}),
                ));
                let hp = (b.actors()[i].max_hp() * c.hp).max(1.);
                b.actor_mut(i).set_current_hp(hp);
                if c.dawn > 0. {
                    burst(b, i, &c.area, times, c.dawn, c.stun, false, false);
                }
            });
    }
    h.on_skill_open.on_owned(owner, 0, false, |b, i, s| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let Some(c) = b.actors()[i].unit_config::<Nearl>().cloned() else {
            return;
        };
        if c.mode == 2 && s.duration > 0. {
            let combo = kaz(b, i, true);
            b.actor_mut(i).content_mut().get_or_default::<Dawn>().combo = combo;
            if c.shield > 0 {
                let mut v = Buff::new("nearl2:shield", Value::Null);
                v.left = s.duration;
                v.shield = c.shield;
                b.actor_mut(i).put(v);
            }
        }
        if c.mode != 3 {
            return;
        }
        let tiles = b.free_ground_tiles_in_grid(i, &PLUS, true);
        // Sword searches occupied enemy tiles by hatred. Empty tiles use facing order.
        let mut foes: Vec<_> = b.actors().iter().enumerate()
            .filter(|(_, a)| a.is_selectable_foe() && tiles.contains(&a.tile()))
            .map(|(j, _)| j)
            .collect();
        b.sort_enemy_targets(i, &mut foes, None);
        let best = foes.first().map(|&j| b.actors()[j].tile()).or_else(|| {
            let a = &b.actors()[i];
            let (r, col) = a.tile();
            let (fr, fc) = a.front_tile();
            let (dr, dc) = (fr - r, fc - col);
            [(dr, dc), (-dr, -dc), (dc, -dr), (-dc, dr)]
                .into_iter()
                .map(|(y, x)| (r + y, col + x))
                .find(|p| tiles.contains(p))
        });
        let sun = best.and_then(|p| b.spawn_kit_token(i, SUN, p, sword));
        b.actor_mut(i).content_mut().get_or_default::<Dawn>().sun = sun;
        if let Some(j) = sun {
            let life = b.actors()[i].time_left();
            if life > 0. && life.is_finite() {
                b.expire_token_after(j, life);
            }
        }
    });
    h.on_before_skill_cleanup.on_owned(owner, 0, false, |b, i| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let Some(c) = b.actors()[i].unit_config::<Nearl>().cloned() else {
            return;
        };
        if c.mode == 2 {
            b.actor_mut(i).remove("nearl2:shield");
            if b.actors()[i].alive {
                let combo = b.actors()[i].content.get::<Dawn>().is_some_and(|d| d.combo);
                b.retreat(
                    i,
                    simcore_engine::engine::DeathReason::Retreat,
                    false,
                    false,
                );
                let now = b.time();
                b.actor_mut(i)
                    .scale_redeployment_delay(now, c.delay[usize::from(combo)]);
            }
        } else if c.mode == 3 {
            let sun = b
                .actor_mut(i)
                .content_mut()
                .get_or_default::<Dawn>()
                .sun
                .take();
            if let Some(j) = sun {
                b.withdraw_token(j);
            }
            for j in b.bound_skill_tokens(i) {
                b.withdraw_token(j);
            }
        }
    });
}
