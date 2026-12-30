use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DamageEvent};

const S1: &str = "skchr_cerber_1";
const S2: &str = "skchr_cerber_2";
const S3: &str = "skchr_cerber_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];
const LONE: &str = "talent:cerber:lone";
// A tile with its four neighbours, and three rows of four tiles starting at her own column.
const X5: &[[i32; 2]] = &[[0, 0], [1, 0], [-1, 0], [0, 1], [0, -1]];
const R33: &[[i32; 2]] = &[
    [1, 0],
    [1, 1],
    [1, 2],
    [1, 3],
    [0, 0],
    [0, 1],
    [0, 2],
    [0, 3],
    [-1, 0],
    [-1, 1],
    [-1, 2],
    [-1, 3],
];

#[derive(Debug)]
struct Cerber {
    s1: bool,
    shell_base: f64,
    shell_delta: f64,
    shell_max: f64,
    lone_atk: f64,
    lone_aspd: f64,
    lone_on_deploy: bool,
    elite_sp: f64,
}

#[derive(Debug, Default)]
struct State {
    last_shell: Option<(usize, f64)>,
    lone: bool,
    locks: Vec<usize>,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let raw = &d["skill"];
    let bb = &raw["bb"];
    let shell = &d["namedTalents"][0]["bb"];
    let lone = &d["namedTalents"][1]["bb"];
    let trait_bb = &d["traitBb"];
    let shell_base = n(shell, "basic_atk_scale", n(shell, "atk_scale", 0.));
    let lone_on_deploy = d["talents"].as_array().is_some_and(|talents| {
        talents.iter().any(|talent| {
            talent["name"] == "独行长路" && string(talent, "description", "").contains("部署时")
        })
    });
    let s1 = skill.id == S1;
    if s1 {
        skill.attack.enabled = true;
        skill.kind = instant_kind(skill.charges);
        skill.attack.attack_scale = Some(n(bb, "atk_scale", 1.));
        skill.attack.hit_status = Some(status(Status::Bind, n(bb, "duration", 0.)));
    } else if skill.id == S2 {
        // S2 prioritizes the highest-defense enemy and multiplies
        // the base attack interval by base_attack_time.
        bat_layered(
            &d["skill"],
            &mut skill.mods,
            bat_mod(
                n(bb, "base_attack_time", 0.),
                unit.stats.bat,
                yes(&d["skillText"], "intervalShorter"),
            ),
        );
        skill.target_priority = Some(TargetPriority::HighDef);
    } else {
        skill.attack.enabled = true;
        push_mod(&mut skill.mods, "atkPct", n(bb, "atk", 0.));
        skill.range = Some(grid(&raw["rangeGrid"]).unwrap_or_else(|| R33.to_vec()));
        skill.target_priority = Some(TargetPriority::LowDef);
        skill.attack.damage = Some(DamageType::Phys);
        skill.attack.hit_status = Some(status(Status::Silence, n(bb, "attack@silence", 0.)));
    }

    let pen = n(trait_bb, "magic_resist_penetrate_fixed", 0.);
    if pen > 0. {
        unit.talents.push(Talent::Permanent {
            key: "trait:cerber:resIgnore".into(),
            mods: vec![("resIgnoreFlat".into(), pen)],
        });
    }
    unit.kit_config = Some(std::sync::Arc::new(Cerber {
        s1,
        shell_base,
        shell_delta: n(shell, "delta_atk_scale", 0.),
        shell_max: n(shell, "max_atk_scale", shell_base),
        lone_atk: n(lone, "atk", 0.),
        lone_aspd: n(lone, "attack_speed", 0.),
        lone_on_deploy,
        elite_sp: n(trait_bb, "sp", 0.),
    }));
    Ok(())
}

fn others_around(b: &Battle, i: usize) -> Vec<usize> {
    b.tiles_in_grid(i, X5)
        .filter_map(|tile| {
            b.actors().iter().enumerate().find_map(|(j, ally)| {
                (j != i
                    && ally.alive
                    && !ally.is_enemy()
                    && !ally.mobile_summon()
                    && ally.rest_tile() == tile)
                    .then_some(j)
            })
        })
        .collect()
}

fn update_lone(b: &mut Battle, i: usize) {
    if !b.actors()[i].alive {
        let state = b.actor_mut(i).content_mut().get_or_default::<State>();
        state.lone = false;
        state.locks.clear();
        return;
    }
    let near = others_around(b, i);
    let enemy_like = |j: usize| b.actors()[j].key().starts_with("enemy_");
    let mut ordinary = false;
    let mut locks = near
        .iter()
        .copied()
        .filter(|&j| enemy_like(j))
        .collect::<Vec<_>>();
    ordinary |= locks.len() != near.len();
    if let Some(state) = b.actors()[i].content().get::<State>() {
        for &j in &state.locks {
            if b.actors()[j].alive && !locks.contains(&j) {
                locks.push(j);
            }
        }
    }
    let state = b.actor_mut(i).content_mut().get_or_default::<State>();
    if ordinary {
        state.lone = false;
    }
    if !state.lone {
        state.locks = locks;
        state.lone = near.is_empty() && state.locks.is_empty();
    }
}

fn sync_lone(b: &mut Battle, redeploy_check: bool) {
    let Some(i) = b.hook_owner() else { return };
    let actor = &b.actors()[i];
    let Some(c) = actor.unit_config::<Cerber>() else {
        return;
    };
    let has = actor.buffs.iter().any(|buff| buff.key == LONE);
    let want = actor.alive
        && if c.lone_on_deploy {
            if !redeploy_check {
                return;
            }
            others_around(b, i).is_empty()
        } else {
            actor
                .content()
                .get::<State>()
                .is_some_and(|state| state.lone)
        };
    if want && (!has || c.lone_on_deploy) {
        let buff = Buff::new(LONE, json!({"atkPct": c.lone_atk, "aspd": c.lone_aspd}));
        b.actor_mut(i).put(buff);
    } else if has && !want {
        b.actor_mut(i).remove(LONE);
    }
}

fn shell(b: &mut Battle, i: usize, j: usize, base: f64, delta: f64, max: f64) {
    if base <= 0. {
        return;
    }
    let mut scale = base;
    if delta > 0. {
        let state = b.actor_mut(i).content_mut().get_or_default::<State>();
        if let Some((target, previous)) = state.last_shell
            && target == j
        {
            scale = (previous + delta).min(max);
        }
        state.last_shell = Some((j, scale));
    }
    let target = &b.actors()[j];
    let (def, _) = target.defenses();
    if def > 0. && target.alive && target.hp() > 0. {
        let mut event = shell_hit(i, def * scale);
        event.tags.push("cerber:shell");
        b.deal_damage(j, event);
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, i| {
        let Some(c) = b.actors()[i].unit_config::<Cerber>() else {
            return;
        };
        if c.lone_atk == 0. && c.lone_aspd == 0. {
            return;
        }
        if !c.lone_on_deploy {
            b.hooks_mut().on_tick.on_owned(i, 1, false, |b, _| {
                if let Some(i) = b.hook_owner() {
                    update_lone(b, i);
                }
            });
            b.hooks_mut()
                .on_tick
                .on_owned(i, 0, false, |b, _| sync_lone(b, false));
        }
        b.hooks_mut()
            .on_battle_start
            .on_owned(i, 0, false, |b| sync_lone(b, true));
        b.hooks_mut().on_deploy.on_owned(i, 0, false, |b, j, _| {
            if b.hook_owner() == Some(j) {
                sync_lone(b, true);
            }
        });
    });
    h.on_deploy.on(0, false, |b, i, _| {
        if b.actors()[i].unit_config::<Cerber>().is_some() {
            b.actor_mut(i)
                .content_mut()
                .get_or_default::<State>()
                .last_shell = None;
        }
    });
    h.on_damage_calculate.from_kit::<Cerber>(0, false, |b, j, event| {
        if let Some(i) = event.source
            && let Some(sp) = b.actors()[i].unit_config::<Cerber>().map(|c| c.elite_sp)
        {
            super::char_180_amgoat::add_elite_sp(b, i, j, sp);
        }
    });
    h.on_damage_output.from_kit::<Cerber>(0, false, |b, j, event, _| {
        let Some(i) = event.source else { return };
        if !event.is_attack() || event.off_target || !b.actors()[j].is_enemy()
        {
            return;
        }
        let Some(c) = b.actors()[i].unit_config::<Cerber>() else {
            return;
        };
        let (base, delta, max) = (c.shell_base, c.shell_delta, c.shell_max);
        shell(b, i, j, base, delta, max);
    });
    h.on_before_attack
        .on(0, false, |b, i, targets, skill, profile| {
            if !skill
                || targets.is_empty()
                || !b.actors()[i].unit_config::<Cerber>().is_some_and(|c| c.s1)
            {
                return;
            }
            let candidates = b.attack_candidates(i, profile.priority);
            if let Some(j) = candidates
                .iter()
                .find(|&&j| b.actors()[j].blocker().is_none())
                .or(candidates.first())
            {
                *targets = vec![*j];
            }
        });
}

fn shell_hit(source: usize, amount: f64) -> DamageEvent {
    DamageEvent::from_value(
        source,
        DamageType::Arts,
        amount,
        DamagePath::Ranged,
        AttackType::Normal,
    )
}

#[test]
fn shell_hit_classification() {
    let hit = shell_hit(1, 10.);
    assert_eq!(
        (hit.kind, hit.path, hit.attack_type),
        (DamageType::Arts, DamagePath::Ranged, AttackType::Normal),
    );
}
