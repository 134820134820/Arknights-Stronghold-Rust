use super::*;
use simcore_engine::engine::{SpGainOptions, SpSource};
use serde_json::json;
use simcore_engine::engine::{
    Actor, UnitImpact, Attr, Battle, Buff, DamageEvent, EnemyShotTarget, Flag, hooks::Hooks,
};
const S1: &str = "skchr_cqbw_1";
const S2: &str = "skchr_cqbw_2";
const S3: &str = "skchr_cqbw_3";
const MINE: &str = "token_10008_cqbw_box";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];
#[derive(Clone, Debug)]
struct W {
    mode: u8,
    force: f64,
    stun: f64,
    limit: usize,
    blocked: f64,
    ambush: f64,
    prob: f64,
    taunt: f64,
    ramp: f64,
    max: usize,
    stunned: f64,
    sp: f64,
}
#[derive(Debug, Clone, Copy)]
struct Mine {
    scale: f64,
    stun: f64,
    blocked: f64,
}
#[derive(Debug, Default)]
struct Armed(bool);
#[derive(Debug)]
struct Planted(u32);
#[derive(Clone, Copy, Debug)]
struct D12 {
    target: usize,
    source: usize,
    point: (f64, f64),
    amount: f64,
    stun: f64,
    blocked: f64,
}
#[derive(Debug, Default)]
struct Bombs(Vec<Option<D12>>);
pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t = &d["namedTalents"];
    let tb = &d["traitBb"];
    s.kind = SkillKind::Instant;
    u.profile.splash_radius = 1.;
    let mode = match s.id.as_str() {
        S1 => {
            s.attack.enabled = true;
            s.attack.splash_radius = Some(1.2);
            s.attack.attack_scale = Some(n(bb, "atk_scale", 1.));
            1
        }
        S2 => {
            s.requires_free_summon_tile = true;
            2
        }
        S3 => 3,
        _ => unreachable!(),
    };
    let h = &t[2]["bb"];
    let pierce = n(tb, "def_penetrate_fixed", 0.);
    if pierce != 0. {
        u.talents.push(Talent::Permanent {
            key: "trait:cqbw:pierce".into(),
            mods: vec![("defIgnoreFlat".into(), pierce)],
        });
    }
    u.kit_config = Some(std::sync::Arc::new(W {
        mode,
        force: n(bb, "atk_scale", 1.),
        stun: n(bb, "stun", 0.),
        limit: n(bb, "max_target", 3.).max(1.) as usize,
        blocked: n(tb, "atk_scale", 1.),
        ambush: n(&t[0]["bb"], "interval", 0.),
        prob: n(&t[0]["bb"], "prob", 0.),
        taunt: n(&t[0]["bb"], "taunt_level", 0.),
        ramp: n(h, "atk", 0.),
        max: n(h, "max_stack_cnt", 0.) as usize,
        stunned: n(&t[1]["bb"], "damage_scale", 1.),
        sp: n(&t[1]["bb"], "sp", 0.),
    }));
    Ok(())
}
fn random<T: Copy>(b: &mut Battle, a: &[T]) -> Option<T> {
    if a.is_empty() {
        return None;
    }
    Some(a[(b.rng_draw() * a.len() as f64) as usize])
}
fn tile(b: &mut Battle, i: usize) -> Option<(i32, i32)> {
    let tiles = b.free_summon_tiles(i).collect::<Vec<_>>();
    if tiles.is_empty() {
        return None;
    }
    let foes = b.ordered_ground_foes(i);
    if foes.is_empty() {
        return random(b, &tiles);
    }
    for &j in &foes {
        let p = b.actors()[j].tile();
        if tiles.contains(&p) {
            return Some(p);
        }
    }
    let mut best = f64::INFINITY;
    let mut tied = vec![];
    for p in tiles {
        let d = foes
            .iter()
            .map(|&j| {
                let a = &b.actors()[j];
                simcore_engine::math::hypot(a.x - f64::from(p.1), a.y - f64::from(p.0))
            })
            .fold(f64::INFINITY, f64::min);
        if d < best - 1e-9 {
            best = d;
            tied.clear();
            tied.push(p)
        } else if (d - best).abs() <= 1e-9 {
            tied.push(p)
        }
    }
    if tied.len() == 1 {
        Some(tied[0])
    } else {
        random(b, &tied)
    }
}
fn victims(b: &Battle, position: (f64, f64), radius: f64) -> Vec<usize> {
    b.foes_overlapping_circle(position, radius)
}
fn mine(b: &mut Battle, i: usize) {
    let Some(p) = tile(b, i) else {
        b.replacement_found_no_target(i);
        return;
    };
    let mut life = 120.;
    let j = b.spawn_kit_token(i, MINE, p, |u, d| {
        let bb = &d["skill"]["bb"];
        life = d["talents"]
            .as_array()
            .into_iter()
            .flatten()
            .find_map(|t| num(&t["bb"]["duration"]))
            .unwrap_or(120.);
        u.profile.no_attack = true;
        u.initial_token_flags.after.push(("trait:untargetable", json!({"untargetable":true})));
        if let Ok(mut sk) = skill_definition(&d["skill"]) {
            sk.kind = SkillKind::Passive;
            u.skill = Some(sk);
        }
        u.kit_config = Some(std::sync::Arc::new(Mine {
            scale: n(bb, "atk_scale", 0.),
            stun: n(bb, "stun", 0.),
            blocked: n(&d["traitBb"], "atk_scale", 1.),
        }));
    });
    if let Some(j) = j {
        if life > 0. {
            b.expire_token_after(j, life)
        }
    }
}
fn arm(b: &mut Battle, i: usize, m: Mine) {
    let a = &b.actors()[i];
    if a.is_entering() || a.content.get::<Armed>().is_some_and(|x| x.0) {
        return;
    }
    if !victims(b, a.position(), 1.35)
        .into_iter()
        .any(|j| !b.actors()[j].is_flying())
    {
        return;
    }
    let Some(owner) = a.summon_owner() else { return };
    let atk = if b.actors()[owner].alive {
        b.actors()[owner].s.atk
    } else {
        0.
    };
    b.actor_mut(i).content_mut().insert(Armed(true));
    b.after_effect(1.5, false, move |b| {
        if !b.actors()[i].alive {
            return;
        }
        for j in victims(b, b.actors()[i].position(), 1.35) {
            if b.actors()[j].is_flying() {
                continue;
            }
            let mult = if b.actors()[j].blocker.is_some() {
                m.blocked
            } else {
                1.
            };
            let mut e = DamageEvent::new(Some(i), DamageType::Phys, atk * m.scale * mult);
            e.is_skill = true;
            e.tags = vec!["summon", "cqbw:mine"];
            b.deal_damage(j, e);
            if b.actors()[j].alive && m.stun > 0. {
                b.status(i, j, Status::Stun, m.stun);
            }
        }
        b.withdraw_token(i);
    });
}
fn gone(a: &Actor) -> bool {
    !a.alive || a.hidden || a.flag(Flag::Invulnerable) && a.flag(Flag::Untargetable)
}
fn burst(b: &mut Battle, d: D12) {
    let scale = if b.actors()[d.source].alive {
        d.blocked
    } else {
        1.
    };
    for j in victims(b, d.point, 1.2) {
        let m = if b.actors()[j].blocker.is_some() {
            scale
        } else {
            1.
        };
        let mut e = DamageEvent::sourceless(DamageType::Phys, d.amount * m, Some(d.source), Some(d.source));
        e.is_skill = true;
        e.tags = vec!["skill", "cqbw:d12"];
        b.deal_damage(j, e);
        if b.actors()[j].alive && d.stun > 0. {
            b.status(d.source, j, Status::Stun, d.stun);
        }
    }
}
// S3 targets: the highest-HP candidates, taken at the start of the cast.
fn bomb_targets(b: &Battle, i: usize, c: &W) -> Vec<usize> {
    let mut targets = b.attack_candidates(i, None);
    targets.sort_by(|&a, &z| b.actors()[z].hp().total_cmp(&b.actors()[a].hp()));
    targets.truncate(c.limit);
    targets
}
// S3 fires a shell at each starting target still alive.
fn bombs(b: &mut Battle, i: usize, c: &W) {
    let targets: Vec<usize> = b.spell_targets(i).into_iter().filter(|&j| b.actors()[j].alive).collect();
    let amount = b.actors()[i].s.atk * b.actors()[i].mul(Attr::AtkScaleMul) * c.force;
    let (stun, blocked) = (c.stun, c.blocked);
    for target in targets {
        b.enemy_projectile(
            i,
            EnemyShotTarget::Homing(target),
            8.,
            true,
            move |b, _, x, y| {
                let d = D12 {
                    target,
                    source: i,
                    point: (x, y),
                    amount,
                    stun,
                    blocked,
                };
                if gone(&b.actors()[target]) {
                    burst(b, d);
                    return;
                }
                let point = b.actors()[target].position();
                let list = &mut b.content_mut().get_or_default::<Bombs>().0;
                let idx = list.len();
                list.push(Some(D12 { point, ..d }));
                b.after_effect(3., false, move |b| {
                    let Some(mut d) =
                        b.content_mut().get_or_default::<Bombs>().0[idx].take()
                    else {
                        return;
                    };
                    if !gone(&b.actors()[target]) {
                        d.point = b.actors()[target].position();
                    }
                    burst(b, d);
                });
            },
        );
    }
}
fn grenade(b: &mut Battle, i: usize, j: usize, impact: UnitImpact) {
    let Some(cfg) = b.actors()[i].unit_config::<W>() else {
        return;
    };
    if impact.is_skill()
        && cfg.mode == 1
        && cfg.stun > 0.
        && b.actors()[j].is_enemy()
        && b.actors()[j].alive
        && b.actors()[j].hp() > 0.
    {
        b.status(i, j, Status::Stun, cfg.stun);
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.on_deploy.on(0, false, |b, i, _| {
        let Some(c) = b.actors()[i].unit_config::<W>().cloned() else {
            return;
        };
        let seq = b.actors()[i].deployment();
        if c.prob > 0. || c.taunt != 0. {
            b.after_effect(c.ambush, false, move |b| {
                if b.actors()[i].alive && !b.actors()[i].hidden && b.actors()[i].deployment() == seq {
                    b.actor_mut(i).put(Buff::new(
                        "talent:cqbw:ambush",
                        json!({"dodgePhys":c.prob,"dodgeArts":c.prob,"taunt":c.taunt}),
                    ));
                }
            })
        }
        if c.ramp > 0. && c.max > 0 {
            b.every_owned_effect(i, 1., false, move |b| {
                if !b.actors()[i].alive || b.actors()[i].deployment() != seq {
                    return false;
                }
                let a = b.actor_mut(i);
                let count = a
                    .buffs
                    .iter()
                    .find(|v| v.key == "talent:cqbw:ramp")
                    .map_or(1, |v| (v.stacks + 1).min(c.max));
                let mut v = Buff::new("talent:cqbw:ramp", json!({"atkPct":c.ramp}));
                v.stacks = count;
                a.put(v);
                true
            });
        }
    });
    h.on_skill_open.on(0, false, |b, i, _| {
        let Some(c) = b.actors()[i].unit_config::<W>().cloned() else {
            return;
        };
        if c.mode != 1 {
            let tick = b.tick;
            b.actor_mut(i).content_mut().insert(Planted(tick));
            if c.mode == 3 {
                let targets = bomb_targets(b, i, &c);
                b.set_spell_targets(i, targets);
            }
        }
    });
    // S2 picks its tile and plants the mine when the cast fires; S3 fires its shells then.
    h.on_skill_spell.on(0, false, |b, i, _| {
        let Some(c) = b.actors()[i].unit_config::<W>().cloned() else {
            return;
        };
        match c.mode {
            2 => mine(b, i),
            3 => bombs(b, i, &c),
            _ => {}
        }
    });
    h.on_before_attack.on(100, false, |b, i, list, _, _| {
        if b.actors()[i]
            .content
            .get::<Planted>()
            .is_some_and(|p| p.0 == b.tick)
        {
            list.clear();
            b.actor_mut(i).content_mut().insert(Planted(u32::MAX));
        }
    });
    h.on_damage_hit.on(0, false, |b, j, e| {
        if !b.actors()[j].is_enemy() {
            return;
        }
        if let Some(c) = e.source.and_then(|i| b.actors()[i].unit_config::<W>()) {
            if b.actors()[j].blocker.is_some() && e.kind != DamageType::Element {
                e.amount *= c.blocked;
            }
        }
        if e.kind == DamageType::Phys && b.actors()[j].buffs.iter().any(|x| x.key == "stun") {
            let scale = b.ally_indices()
                .filter(|&i| b.actors()[i].alive && !b.actors()[i].hidden && b.body_in_current_range(i, j))
                .filter_map(|i| b.actors()[i].unit_config::<W>().map(|c| c.stunned))
                .product::<f64>(); // every W counts
            e.multiplier *= scale;
        }
    });
    h.on_main_attack_hit.on(0, false, grenade);
    h.on_splash_attack_hit.on(0, false, grenade);
    h.on_damage_applied.on(0, false, |b, j, e, _, _| {
        if e.kind == DamageType::Element {
            return;
        }
        if b.actors()[j].unit_config::<W>().is_some() && !e.tags.contains(&"hpLoss") {
            b.actor_mut(j).remove("talent:cqbw:ramp");
        }
        if !b.actors()[j].is_enemy() || b.actors()[j].hp() > 0. {
            return;
        }
        for i in b.ally_indices().collect::<Vec<_>>() {
            let Some(c) = b.actors()[i].unit_config::<W>() else {
                continue;
            };
            let sp = c.sp;
            if sp <= 0. || !b.actors()[i].alive {
                continue;
            }
            let mine = e.source.is_some_and(|s| {
                b.actors()[s].key() == MINE && b.actors()[s].summon_owner() == Some(i)
            });
            let shot = (e.source == Some(i) && e.is_attack
                || e.credit == Some(i) && e.tags.contains(&"cqbw:d12"))
                && b.body_in_current_range(i, j);
            if mine || shot {
                b.gain_skill_points(i, sp, SpSource::Init, SpGainOptions::IGNORE_LOCK);
            }
        }
    });
    h.on_death.on(0, false, |b, i| {
        if b.actors()[i]
            .unit_config::<W>()
            .is_some_and(|c| c.mode == 2)
        {
            for j in 0..b.actors().len() {
                if b.actors()[j].key() == MINE && b.actors()[j].summon_owner() == Some(i) {
                    b.withdraw_token(j)
                }
            }
        }
    });
    // Mines and pending bombs only exist once a W or one of her mines is in the battle (bombs come from her
    // attacks): until then the tick has nothing to look at.
    let present = |a: &Actor| a.unit_config::<W>().is_some() || a.unit_config::<Mine>().is_some();
    on_matching_kit_tick(h, present, |b, _, slots| {
        for &j in slots {
            if let Some(m) = b.actors()[j].unit_config::<Mine>().copied() {
                if b.actors()[j].alive {
                    arm(b, j, m)
                }
            }
        }
        // Watchers run in projectile landing order, including bombs from different operators.
        let Some(mut v) = b.content_mut().get_mut::<Bombs>().map(|s| std::mem::take(&mut s.0)) else { return; };
        for slot in &mut v {
            let Some(d) = slot else { continue };
            if gone(&b.actors()[d.target]) { burst(b, slot.take().unwrap()); }
            else { d.point = b.actors()[d.target].position(); }
        }
        b.content_mut().get_or_default::<Bombs>().0 = v;
    });
}
