// 风丸 and her paper doll.
use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DamageEvent, Flag};
const DOLL: &str = "token_10022_kazema_shadow";
pub(super) const SKILLS: &[&str] = &["skchr_kazema_1", "skchr_kazema_2"];
#[derive(Clone, Copy, Debug)]
struct Kazemaru {
    s1: bool,
    loss: f64,
    burst: f64,
    bonus: f64,
    doll_atk: f64,
}
#[derive(Default, Debug)]
struct Paper {
    summon: Option<usize>,
    substitute: bool,
}
pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let s1 = s.id == SKILLS[0];
    if s1 {
        s.kind = SkillKind::Instant;
        s.attack.enabled = true;
        s.attack.attack_scale = Some(n(bb, "atk_scale", 1.));
    } else {
        s.kind = SkillKind::Duration;
        s.mods.push(("atkPct".into(), n(bb, "atk", 0.)));
    }
    if let Some(doll) = &mut u.profile.doll {
        doll.hits_fly = true;
    }
    u.install_owned_hooks = Some(install_owned);
    u.kit_config = Some(std::sync::Arc::new(Kazemaru {
        s1,
        loss: n(bb, "hp_ratio", 0.),
        burst: n(&d["namedTalents"][0]["bb"], "damage_scale", 0.),
        bonus: n(&d["traitBb"], "atk", 0.),
        doll_atk: n(bb, "atk", 0.),
    }));
    // A board doll with an authored owner delegates the appearance burst to the owner.
    u.board_token = Some(|_, u, _| Ok(u.id == DOLL));
    Ok(())
}
fn doll_tile(b: &mut Battle, owner: usize) -> Option<(i32, i32)> {
    let (r, c) = b.actors()[owner].tile();
    let free = |p: (i32, i32)| p != (r, c) && b.battlefield().can_stand(p) && !b.reserved(p, None);
    let mut enemies: Vec<_> = b
        .actors()
        .iter()
        .enumerate()
        .filter(|(_, a)| a.is_enemy() && a.alive && !a.hidden && !a.flag(Flag::Untargetable))
        .map(|(j, _)| j)
        .collect();
    b.sort_enemy_targets(owner, &mut enemies, None);
    for j in enemies {
        let p = b.actors()[j].tile();
        if (p.0 - r).abs().max((p.1 - c).abs()) == 1 && free(p) {
            return Some(p);
        }
    }
    let tiles: Vec<_> = (r - 1..=r + 1)
        .flat_map(|y| (c - 1..=c + 1).map(move |x| (y, x)))
        .filter(|&p| free(p))
        .collect();
    (!tiles.is_empty()).then(|| tiles[(b.rng_draw() * tiles.len() as f64) as usize])
}
fn burst(b: &mut Battle, i: usize, scale: f64) {
    if scale <= 0. {
        return;
    }
    let a = &b.actors()[i];
    let point = a.tile();
    let amount = a.s.atk * scale;
    for j in 0.. {
        let Some(a) = b.actors().get(j) else { break };
        let reach = if a.enemy_shape().is_some() {
            a.body_tile_reach(point)
        } else {
            let (r, c) = a.tile();
            (r - point.0).abs().max((c - point.1).abs())
        };
        // The stand-in's arrival burst hits only ground enemies in the surrounding tiles.
        if a.is_enemy()
            && a.alive
            && !a.hidden
            && !a.flag(Flag::Untargetable)
            && !a.is_flying()
            && reach <= 1
        {
            let mut e = DamageEvent::classified(
                Some(i), DamageType::Arts, amount,
                DamagePath::Melee,
                AttackType::Normal,
            );
            e.is_skill = true;
            e.tags = vec!["talent"];
            b.deal_damage(j, e);
        }
    }
}
fn install_owned(b: &mut Battle, unit: usize) {
    let h = b.hooks_mut();
    h.on_tick.on_owned(unit, 0, false, |b, _| {
        let i = b.hook_owner().unwrap();
        let a = &b.actors()[i];
        let c = *a.unit_config::<Kazemaru>().unwrap();
        let sub = a.alive
            && a.buffs.iter().any(|v| v.key == "trait:substitute")
            && !a.buffs.iter().any(|v| v.key == "trait:dollSwitching");
        if a.content.get::<Paper>().is_some_and(|p| p.substitute) == sub {
            return;
        }
        b.actor_mut(i)
            .content_mut()
            .get_or_default::<Paper>()
            .substitute = sub;
        if sub {
            burst(b, i, c.burst);
            if c.bonus > 0. && b.actors()[i].alive {
                b.actor_mut(i).put(Buff::new("kazema:doll", json!({"atkPct": c.bonus})));
            }
        } else {
            b.actor_mut(i).remove("kazema:doll");
        }
    });
    h.on_skill_attack_performed
        .on_owned(unit, 0, false, |b, i, _| {
            if b.hook_owner() != Some(i) {
                return;
            }
            if let Some(c) = b.actors()[i].unit_config::<Kazemaru>().filter(|c| c.s1) {
                let loss = b.actors()[i].max_hp() * c.loss;
                if loss > 0. && b.actors()[i].alive {
                    b.apply_skipped_loss(i, loss, Some(i), &["skill"]);
                }
            }
        });
    h.on_skill_open.on_owned(unit, 0, false, |b, i, _| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let Some(c) = b.actors()[i]
            .unit_config::<Kazemaru>()
            .filter(|c| !c.s1)
            .copied()
        else {
            return;
        };
        let hp = b.actors()[i].hp();
        b.pay_nonlethal_hp_cost(i, hp * c.loss);
        if let Some(p) = doll_tile(b, i) {
            if let Some(j) = b.spawn_kit_token(i, DOLL, p, |_, _| {}) {
                b.actor_mut(i)
                    .content_mut()
                    .get_or_default::<Paper>()
                    .summon = Some(j);
                b.actor_mut(j).put(Buff::new("kazema:s2", json!({"atkPct": c.doll_atk})));
                let deployment = b.actors()[j].deployment();
                b.after_effect(0.2, false, move |b| {
                    if b.actors()[j].alive && b.actors()[j].deployment() == deployment {
                        burst(b, j, c.burst);
                    }
                });
            }
        }
    });
    h.on_before_skill_cleanup.on_owned(unit, 0, false, |b, i| {
        if b.hook_owner() == Some(i)
            && let Some(j) = b
                .actor_mut(i)
                .content_mut()
                .get_mut::<Paper>()
                .and_then(|p| p.summon.take())
        {
            b.withdraw_token(j);
        }
    });
}
