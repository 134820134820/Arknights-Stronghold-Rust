// 鸿雪 and her typewriters.
use super::*;
use simcore_engine::engine::{Battle, DamageEvent, StatusEvent, hooks::Hooks};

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
    arc: f64,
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
        arc: if token {
            1.
        } else {
            n(&d["traitBb"], "atk_scale", 1.)
        },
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
    if sk.id == "sktok_bgsnow_2" {
        // The typewriter waits for its owner's second skill. The simulation
        // keeps the ordinary trigger for its other skill variants.
        sk.rule = SkillTrigger::Never;
    }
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
pub(super) fn install(h: &mut Hooks) {
    h.on_deploy.on(0, false, |b, i, _| {
        if let Some((_, t)) = b.actors()[i].unit_config::<(Gun, Typewriter)>() {
            b.start_token_countdown(i,t.life);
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
            // Activating the owner's second skill asks each
            // available typewriter to cast. The simulation
            // applies the owner's opening actions first.
            for t in b.ally_indices().collect::<Vec<_>>() {
                if b.actors()[t].alive
                    && b.actors()[t].summon_owner() == Some(i)
                    && b.actors()[t].unit_config::<(Gun, Typewriter)>().is_some()
                {
                    b.activate_ready_skill(t, simcore_engine::engine::SkillActivation::Remote);
                }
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
                let mut d = DamageEvent::from_tags(
                    Some(i),
                    DamageType::Phys,
                    b.actors()[i].s.atk * g.scale,
                    vec!["skill", "dot", "bgsnow:precis"],
                );

                d.is_skill = true;
                d.can_dodge = false;
                b.deal_damage(j, d);
            }
        }
    });
    h.on_damage_hit.on(0, false, |b, j, d| {
        let Some(i) = d.source else { return };
        let Some(g) = gun(b, i) else { return };
        if !b.actors()[j].is_enemy() {
            return;
        }
        if g.skill == 1
            && b.actors()[i].active
            && d.is_attack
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
            && d.is_attack
            && b.inside_range(i, j, &[[0, 0], [0, 1], [0, 2], [0, 3]])
        {
            d.amount *= g.front / g.scale;
        }
        if g.arc > 0.
            && g.arc != 1.
            && (d.is_attack || d.tags.contains(&"bgsnow:precis"))
            && b.inside_range(
                i,
                j,
                &std::array::from_fn::<_, 21, _>(|col| [0, col as i32]),
            )
        {
            d.amount *= g.arc;
            d.can_dodge = false;
        }
    });
    h.on_damaged.on(0, false, |b, source, j, kind, _, _, _| {
        let Some(i) = source else { return };
        let a = &b.actors()[i];
        let Some((_, t)) = a.unit_config::<(Gun, Typewriter)>() else {
            return;
        };
        if t.cut <= 0.
            || t.duration <= 0.
            || kind == DamageType::Element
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
