// 鸿雪 and her typewriters.
use super::*;
use simcore_engine::engine::{AttackType, Battle, DamageEvent, StatusEvent, hooks::Hooks};

const S1: &str = "skchr_bgsnow_1";
const S2: &str = "skchr_bgsnow_2";
const S3: &str = "skchr_bgsnow_3";
const TOKEN: &str = "token_10026_bgsnow_subbow";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

#[derive(Clone, Copy, Debug)]
struct Gun {
    skill: u8,
    scale: f64,
    prob: f64,
    front: f64,
    respawn_mul: f64,
}
#[derive(Clone, Copy, Debug)]
struct Typewriter {
    life: f64,
    delay: f64,
    cut: f64,
    near_cut: f64,
    ring8: bool,
    duration: f64,
}

fn configure_gun(
    unit: &mut UnitContent,
    d: &Value,
    sk: &mut SkillContent,
    token: bool,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let (skill, scale) = match sk.id.as_str() {
        S1 | "sktok_bgsnow_1" => {
            sk.kind = SkillKind::Toggle;
            attack_bonus(sk, bb);
            (1, n(bb, "atk_scale", 1.))
        }
        S2 | "sktok_bgsnow_2" => {
            if !token {
                sk.range = grid(&d["skill"]["rangeGrid"]);
            }
            sk.kind = instant_kind(if token { 1 } else { sk.charges });
            sk.attack.enabled = true;
            let scale = n(bb, "atk_scale", 1.);
            sk.attack.attack_scale = Some(scale);
            (2, scale)
        }
        S3 | "sktok_bgsnow_3" => {
            sk.kind = SkillKind::Duration;
            sk.range = grid(&d["skill"]["rangeGrid"])
                .or_else(|| token.then(|| (0..=4).map(|c| [0, c]).collect()));
            bat_layered(&d["skill"], &mut sk.mods, bat_mod(n(bb, "base_attack_time", 0.), unit.stats.bat, false));
            let scale = if token {
                n(bb, "attack@atk_scale", 1.)
            } else {
                n(bb, "atk_scale", 1.)
            };
            sk.attack.enabled = true;
            sk.attack.attack_scale = Some(scale);
            (3, scale)
        }
        _ => return Err(format!("unsupported typewriter skill {}", sk.id)),
    };
    unit.kit_config = Some(std::sync::Arc::new(Gun {
        skill,
        scale,
        prob: n(bb, "prob", 0.),
        front: n(bb, "bgsnow_s_3[atk_up].atk_scale", scale),
        respawn_mul: if skill == 2 {
            n(bb, "respawn_time", 1.)
        } else {
            1.
        },
    }));
    Ok(())
}
fn board_token(owner: &UnitContent, token: &mut UnitContent, d: &Value) -> Result<bool, String> {
    if token.id != TOKEN {
        return Ok(false);
    }
    let mut sk = skill_definition(&d["skill"])?;
    configure_gun(token, d, &mut sk, true)?;
    sk.rule = SkillTrigger::Never;
    token.skill = Some(sk);
    let gun = token
        .kit_config
        .as_ref()
        .unwrap()
        .downcast_ref::<Gun>()
        .unwrap();
    let owner_gun = owner
        .kit_config
        .as_ref()
        .unwrap()
        .downcast_ref::<Gun>()
        .unwrap();
    let talents = d["talents"]
        .as_array()
        .ok_or("typewriter missing talents")?;
    let weak = talents
        .iter()
        .find(|t| !t["bb"]["duration"].is_null())
        .unwrap_or(&Value::Null);
    let w = &weak["bb"];
    let cut = -n(w, "bgsnow_token[def_down]_1.def", 0.);
    let data = Typewriter {
        life: talents
            .iter()
            .find_map(|t| num(&t["bb"]["interval"]))
            .unwrap_or(25.),
        delay: token.stats.respawn_time * owner_gun.respawn_mul,
        cut,
        near_cut: -n(w, "bgsnow_token[def_down]_2.def", -cut),
        ring8: weak["description"].as_str().unwrap_or("").contains("八格"),
        duration: n(w, "duration", 4.),
    };
    token.kit_config = Some(std::sync::Arc::new((*gun, data)));
    Ok(true)
}
pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    sk: &mut SkillContent,
) -> Result<(), String> {
    if unit.profile.front_scale.is_some() {
        unit.profile.trait_behavior = Some(simcore_model::unit_content::TraitBehavior::Focus { own_mark: true });
    }
    unit.board_token = Some(board_token);
    unit.install_owned_hooks = Some(withdraw_tokens_on_exit);
    configure_gun(unit, d, sk, false)
}
fn gun(b: &Battle, i: usize) -> Option<Gun> {
    b.actors()[i].unit_config::<Gun>().copied().or_else(|| {
        b.actors()[i]
            .unit_config::<(Gun, Typewriter)>()
            .map(|x| x.0)
    })
}
fn typewriters(b: &Battle, owner: usize) -> Vec<usize> {
    b.ally_indices()
        .filter(|&t| {
            let a = &b.actors()[t];
            a.alive && a.summon_owner() == Some(owner) && a.unit_config::<(Gun, Typewriter)>().is_some()
        })
        .collect()
}

/// Her skill asks each available typewriter to cast.
fn call_typewriters(b: &mut Battle, owner: usize) {
    for t in typewriters(b, owner) {
        b.activate_ready_skill(t, simcore_engine::engine::SkillActivation::Remote);
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.on_deploy.on(0, false, |b, i, _| {
        let Some((_, t)) = b.actors()[i].unit_config::<(Gun, Typewriter)>() else { return };
        b.start_token_countdown(i, t.life);
        let Some(owner) = b.actors()[i].summon_owner() else { return };
        if b.actors()[owner].active && gun(b, owner).is_some_and(|g| g.skill != 2) {
            b.after_effect(0., false, move |b| {
                if b.actors()[owner].active {
                    call_typewriters(b, owner);
                }
            });
        }
    });
    h.on_death.on(-10, false, |b, i| {
        if let Some((_, t)) = b.actors()[i].unit_config::<(Gun, Typewriter)>() {
            b.respawn_hand_token_after(i, t.delay);
        }
    });
    h.on_skill_open.on(0, false, |b, i, k| {
        if k.id == S2 {
            b.actor_mut(i).reset_attack_cooldown();
        }
        if [S1, S2, S3].contains(&k.id.as_str()) {
            call_typewriters(b, i);
        }
    });
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        if b.actors()[i].unit_config::<Gun>().is_some_and(|g| g.skill == 3) {
            for t in typewriters(b, i) {
                b.end_skill(t);
            }
        }
    });
    h.on_attack_hit.on(0, false, |b, i, j, impact| {
        let Some(g) = gun(b, i) else { return };
        if g.skill == 2 && impact.is_skill() {
            for _ in 0..2 {
                if !b.actors()[j].alive {
                    break;
                }
                let mut d =
                    DamageEvent::classified(
                        Some(i), DamageType::Phys, b.actors()[i].s.atk * g.scale,
                        DamagePath::Ranged,
                        AttackType::Buff,
                    );
                d.tags = vec!["skill", "dot", "bgsnow:precis"];
                d.is_skill = true;
                b.deal_damage(j, d);
            }
        }
    });
    h.on_damage_hit.from_actor(|b, i| gun(b, i).is_some(), 0, false, |b, j, d| {
        let Some(i) = d.source else { return };
        let Some(g) = gun(b, i) else { return };
        if !b.actors()[j].is_enemy() {
            return;
        }
        if g.skill == 1
            && b.actors()[i].active
            && d.is_attack()
            && g.scale > 0.
            && g.scale != 1.
            && g.prob > 0.
            && b.rng_draw() < g.prob
        {
            d.amount *= g.scale;
        }
        if g.skill == 3
            && b.actors()[i].active
            && g.front != g.scale
            && g.scale > 0.
            && d.is_attack()
            && b.inside_range(i, j, &[[0, 0], [0, 1], [0, 2], [0, 3]])
        {
            d.amount *= g.front / g.scale;
        }
    });
    h.on_damage_hit.from_kit::<(Gun, Typewriter)>(0, false, |b, j, d| {
        let Some(i) = d.source else { return };
        let a = &b.actors()[i];
        let Some((_, t)) = a.unit_config::<(Gun, Typewriter)>() else {
            return;
        };
        if t.cut <= 0.
            || t.duration <= 0.
            || d.kind == DamageType::Element
            || !b.actors()[j].is_enemy()
            || b.actors()[j].hp() <= 0.
        {
            return;
        }
        let Some(o) = a.summon_owner() else { return };
        let owner = &b.actors()[o];
        let (r, c) = a.tile();
        let (or, oc) = owner.tile();
        let (dr, dc) = ((r - or).abs(), (c - oc).abs());
        let near = owner.alive && (if t.ring8 { dr.max(dc) } else { dr + dc }) == 1;
        let mut e = StatusEvent::new(Status::DefDown, t.duration);
        e.group = Some("bgsnow:defDown"); // the talent's DEF cut
        e.value = Some(if near { t.near_cut } else { t.cut });
        b.apply_status(Some(i), j, e);
    });
}
