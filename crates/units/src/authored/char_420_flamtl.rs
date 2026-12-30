use simcore_engine::engine::Beat;
use simcore_engine::engine::Cadence;
use super::*;
use serde_json::json;
use simcore_engine::engine::{
    Attr, Battle, Buff, DamageEvent, Flag, InjuryDodge,
};

const S1: &str = "skchr_flamtl_1";
const S2: &str = "skchr_flamtl_2";
const S3: &str = "skchr_flamtl_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

#[derive(Debug)]
struct Flametail {
    aura: f64,
    module_atk: f64,
    module_def: f64,
    red_pine: Option<RedPine>,
    dp: f64,
    total: usize,
}

#[derive(Debug, Clone)]
struct RedPine {
    area: Range,
    scale: f64,
    limit: usize,
    stun: f64,
    duration: f64,
    dodge: f64,
}

#[derive(Debug, Default)]
struct Flame {
    riposte: bool,
    riposte_now: bool,
    elapsed: Beat,
    given: usize,
}

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let red_pine = if s.id == S1 {
        s.kind = SkillKind::Instant;
        s.rule = SkillTrigger::SpFull;
        s.manual = false;
        s.attack.enabled = false;
        s.start.push(SkillStart::Dp(n(bb, "cost", 6.)));
        None
    } else if s.id == S2 {
        s.kind = SkillKind::Instant;
        s.start.push(SkillStart::Dp(n(bb, "cost", 11.)));
        Some(RedPine {
            area: grid(&d["skill"]["rangeGrid"]).unwrap_or_else(|| vec![[0, 0], [0, 1]]),
            scale: n(bb, "atk_scale", 1.8),
            limit: (n(bb, "max_target", 6.) as usize).max(1),
            stun: n(bb, "stun", 0.5),
            duration: n(bb, "flamtl_s_2.duration", 10.),
            dodge: n(bb, "flamtl_s_2.prob", 0.4),
        })
    } else {
        attack_bonus(s, bb);
        bat_layered(&d["skill"], &mut s.mods, (n(bb, "base_attack_time", 1.) - 1.).max(-0.9));
        push_mod(&mut s.mods, "blockCnt", n(bb, "block_cnt", 1.));
        let chance = n(bb, "prob", 0.6);
        push_mod(&mut s.mods, "dodgePhys", chance);
        push_mod(&mut s.mods, "dodgeArts", chance);
        None
    };
    u.kit_config = Some(std::sync::Arc::new(Flametail {
        aura: n(&d["namedTalents"][1]["bb"], "prob", 0.22),
        module_atk: n(&d["traitBb"], "atk", 0.),
        module_def: n(&d["traitBb"], "def", 0.),
        red_pine,
        dp: n(bb, "cost", 1.),
        total: n(bb, "value", 8.) as usize,
    }));
    u.install_owned_hooks = Some(install_flametail);
    Ok(())
}

// S2: each strike picks its targets at the moment it lands.
fn red_pine_strike(b: &mut Battle, i: usize, c: &RedPine) {
    // Two strikes 0.2 s apart; both count towards the stun.
    let a = &b.actors()[i];
    let (cast, deployment) = (a.skill_casts(), a.deployment());
    red_pine_hit(b, i, c);
    let c = c.clone();
    b.after_effect(0.2, false, move |b| {
        let a = &b.actors()[i];
        if a.alive
            && !a.hidden
            && a.active
            && a.skill_casts() == cast
            && a.deployment() == deployment
        {
            red_pine_hit(b, i, &c);
        }
    });
}

fn red_pine_hit(b: &mut Battle, i: usize, c: &RedPine) {
    // Targets are chosen anew for each of the two strikes.
    let mut foes = b.side_units_in_grid(i, Some(&c.area), Some(true), 0, false);
    foes.retain(|&j| {
        let a = &b.actors()[j];
        !a.stealthed() && !a.flag(Flag::Untargetable) && !a.flag(Flag::Sleep)
    });
    b.sort_enemy_targets(i, &mut foes, None);
    for j in foes.into_iter().take(c.limit) {
        if !b.actors()[j].is_alive() {
            continue;
        }
        let mut d = DamageEvent::classified(
            Some(i), DamageType::Phys, b.actors()[i].attack() * c.scale,
            DamagePath::Melee,
            AttackType::Normal,
        );
        d.is_skill = true;
        d.tags = vec!["skill", "redPine"];
        b.deal_damage(j, d);
        if b.actors()[j].is_alive() {
            b.status(i, j, Status::Stun, c.stun);
        }
    }
}

fn red_pine_key(i: usize) -> String {
    format!("flamtl:redPine:{}", i + 1)
}

fn red_pine_dodge(b: &mut Battle, i: usize, aura: &Buff) {
    let Some(c) = b.actors()[i].unit_config::<Flametail>().and_then(|c| c.red_pine.clone()) else {
        return;
    };
    let key = red_pine_key(i);
    for j in b.side_units_in_grid(i, Some(&c.area), Some(false), 0, false) {
        let a = &b.actors()[j];
        if a.is_device() || (i != j && a.flag(Flag::Isolated)) || a.buffs().iter().any(|f| f.key == key) {
            continue;
        }
        let mut buff = Buff::new(&key, json!({"dodgePhys": c.dodge}));
        buff.left = aura.left;
        buff.source = Some(i);
        b.actor_mut(j).put(buff);
    }
}

fn clear_red_pine(b: &mut Battle, i: usize) {
    let key = red_pine_key(i);
    for j in 0..b.actors().len() {
        if b.actors()[j].buffs().iter().any(|f| f.key == key) {
            b.actor_mut(j).remove(&key);
        }
    }
}

fn install_flametail(b: &mut Battle, i: usize) {
    let c = b.actors()[i].unit_config::<Flametail>().unwrap();
    let (atk, def, aura) = (c.module_atk, c.module_def, c.aura);
    if atk != 0. || def != 0. {
        b.block_stats(i, "flamtl:module", move |holding| holding.then_some([(Attr::AtkPct, atk), (Attr::DefPct, def)]));
    }
    b.hold_aura_on(i, Watch::ANYONE, move |b| {
        let on = b.actors()[i].is_alive();
        let all = 0..b.actors().len();
        b.lease_strongest(
            all,
            "flamtl:dodge",
            i,
            aura,
            |b, j| {
                let a = &b.actors()[j];
                on && a.is_alive()
                    && !a.is_enemy()
                    && !a.is_device()
                    && super::group_tag::has_group_tag(a, "kazimierz")
            },
            |_, _| json!({"dodgePhys": aura}),
        );
    });

    let h = b.hooks_mut();
    h.on_dodge.on_owned(i, 0, false, |b, i, _| {
        if b.hook_owner() == Some(i) {
            b.actor_mut(i)
                .content_mut()
                .get_or_default::<Flame>()
                .riposte = true;
        }
    });
    h.on_death.on_owned(i, 0, false, |b, i| {
        if b.hook_owner() != Some(i) {
            return;
        }
        if let Some(f) = b.actor_mut(i).content_mut().get_mut::<Flame>() {
            f.riposte = false;
            f.riposte_now = false;
        }
        clear_red_pine(b, i);
    });
    h.on_before_attack
        .on_owned(i, 0, false, |b, i, targets, _, _| {
            if b.hook_owner() != Some(i) {
                return;
            }
            let Some(f) = b.actor_mut(i).content_mut().get_mut::<Flame>() else {
                return;
            };
            if !f.riposte {
                return;
            }
            f.riposte = false;
            f.riposte_now = true;
            let limit = b.actors()[i].block_capacity().max(1.) as usize;
            for j in b.attack_candidates(i, None) {
                if targets.len() >= limit {
                    break;
                }
                if !targets.contains(&j) {
                    targets.push(j);
                }
            }
        });
    h.on_attack.on_owned(i, 0, false, |b, i, targets, _, _| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let Some(f) = b.actor_mut(i).content_mut().get_mut::<Flame>() else {
            return;
        };
        if !std::mem::take(&mut f.riposte_now) {
            return;
        }
        for &j in targets {
            if b.actors()[j].is_alive() {
                let a = &b.actors()[i];
                let mut d = b.unit_attack(i).damage(
                    DamageType::Phys,
                    a.attack() * a.mul(Attr::AtkScaleMul),
                    DamagePath::Melee,
                    AttackType::Normal,
                );
                d.tags = vec!["riposte"];
                b.deal_damage(j, d);
            }
        }
    });
    h.on_skill_open.on_owned(i, 0, false, |b, i, skill| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let c = b.actors()[i].unit_config::<Flametail>().unwrap();
        if skill.id == S1 {
            // S1: dodges one physical attack from an enemy, without a roll.
            let mut buff = Buff::new("flamtl:evade", Value::Null);
            buff.injury.dodge = Some(InjuryDodge {
                matches: |_, _, hit| hit.kind == DamageType::Phys,
                probability: None,
                consume_on_success: true,
            });
            b.actor_mut(i).put(buff);
        } else if let Some(red) = c.red_pine.clone() {
            clear_red_pine(b, i);
            let mut aura = Buff::new("flamtl:redPineAura", Value::Null);
            aura.left = red.duration;
            aura.source = Some(i);
            aura.ticker = Some(Cadence::delayed(0.2).ticker(0., red_pine_dodge));
            b.actor_mut(i).put(aura);
        } else {
            let f = b.actor_mut(i).content_mut().get_or_default::<Flame>();
            f.elapsed.reset();
            f.given = 0;
        }
    });
    h.on_skill_spell.on_owned(i, 0, false, |b, i, skill| {
        if b.hook_owner() != Some(i) || skill.id != S2 {
            return;
        }
        if let Some(red) = b.actors()[i].unit_config::<Flametail>().unwrap().red_pine.clone() {
            red_pine_strike(b, i, &red);
        }
    });
    h.on_skill_tick.for_unit(i, |b, i, s| {
        let dt = b.dt();
        let c = b.actors()[i].unit_config::<Flametail>().unwrap();
        if s.id != S3 {
            return;
        }
        let (total, dp) = (c.total, c.dp);
        let step = s.duration / total.max(1) as f64;
        let expiring = b.actors()[i].time_left() - dt <= 1e-9;
        let f = b.actor_mut(i).content_mut().get_or_default::<Flame>();
        let grants = f.elapsed.advance_many(dt, Cadence::delayed(step), total.saturating_sub(f.given).min(8));
        f.given += grants;
        let remainder = if expiring { total - f.given } else { 0 };
        for _ in 0..grants {
            b.add_dp(i, dp);
        }
        if remainder != 0 {
            b.add_dp(i, dp * remainder as f64);
        }
    });
}
