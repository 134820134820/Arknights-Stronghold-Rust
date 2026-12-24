use super::*;
use serde_json::json;
use simcore_engine::engine::{Actor, Battle, Buff, Flag, HealFilter};
use simcore_model::projectile_flight::flight;

pub(super) const SKILLS: &[&str] = &["skchr_taraxa_1", "skchr_taraxa_2"];

#[derive(Clone, Copy, Debug)]
struct Taraxa {
    first: bool,
    bat: f64,
    atk: f64,
    splash_scale: f64,
    splash_count: usize,
    protect: f64,
    block: f64,
}

const S1_BAT: &str = "taraxa:s1:bat";
/// Both the buff key and its override group: only one instance applies at a time.
const BLOCK: &str = "taraxa:block";

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let talent = &d["namedTalents"][0]["bb"];
    u.profile.damage = DamageType::Heal;
    skill.kind = SkillKind::Duration;
    skill.attack.heal_scale = Some(n(bb, "attack@heal_scale", 1.));
    u.install_owned_hooks = Some(install_taraxa);
    u.kit_config = Some(std::sync::Arc::new(Taraxa {
        first: skill.id == SKILLS[0],
        bat: n(bb, "attack@base_attack_time", 0.),
        atk: n(bb, "attack@atk", 0.),
        splash_scale: n(bb, "attack@heal_scale_2", 0.),
        splash_count: n(bb, "attack@splash_num", 0.).floor() as usize,
        protect: n(talent, "damage_resistance", 0.),
        block: n(talent, "block_cnt", 0.),
    }));
    Ok(())
}

fn selectable(ally: &Actor, self_target: bool) -> bool {
    !ally.is_enemy()
        && ally.alive
        && !ally.hidden
        && !ally.is_device()
        && (self_target || !ally.is_isolated())
}

// Allies in the current range that block fliers, in the order they entered the battle.
fn air_allies(b: &Battle, source: usize) -> impl Iterator<Item = usize> + '_ {
    let keys = b.actors()[source].range_keys();
    b.actors().iter().enumerate().filter_map(move |(j, a)| {
        let (r, c) = a.tile();
        (keys.contains(&((r * 21 + c) as u16))
            && selectable(a, j == source)
            && a.flag(Flag::BlockFly))
        .then_some(j)
    })
}

// Heals up to `splash_count` allies on the eight tiles around the patient.
fn splash_heal(b: &mut Battle, i: usize, j: usize, c: Taraxa) {
    if c.splash_scale <= 0. || c.splash_count == 0 {
        return;
    }
    let (r, col) = b.actors()[j].tile();
    let mut nearby: Vec<_> = b
        .actors()
        .iter()
        .enumerate()
        .filter_map(|(k, a)| {
            let (y, x) = a.tile();
            (k != j && (y - r).abs().max((x - col).abs()) <= 1 && selectable(a, k == i))
                .then_some(k)
        })
        .collect();
    // Lowest HP ratio first.
    b.sort_patients(HealFilter::HpRatio, &mut nearby);
    // S2's splash throws one from the healed unit to each; the heal reads her ATK when it lands.
    let from = b.actors()[j].position();
    let speed = flight("projectile_chr_taraxa_s2_2").speed;
    for j in nearby.into_iter().take(c.splash_count) {
        b.projectile_from(i, from, j, speed, false, move |b, target, _, _| {
            if let Some(j) = target {
                let amount = b.actors()[i].attack() * c.splash_scale;
                b.heal(i, j, amount, false);
            }
        });
    }
}

pub(super) fn install(h: &mut Hooks) {
    // The skill lifts her into the air, and she lets go of the ground enemies she was blocking.
    h.on_skill_open.on(0, false, |b, i, _| {
        let Some(c) = b.actors()[i].unit_config::<Taraxa>().copied() else {
            return;
        };
        let mods = if c.first {
            Value::Null
        } else {
            json!({"atkPct": c.atk})
        };
        let mut buff = Buff::new(&format!("skill:{}", i + 1), mods);
        buff.flags = json!({"liftoff": true, "blockFly": true});
        let a = b.actor_mut(i);
        a.put(buff);
        // The takeoff of S1 and S2 makes no attack. The heal loop starts only when the takeoff ends,
        // after its full 30 frames.
        let mut start = Buff::new("taraxa:takeoff", Value::Null);
        start.flags = json!({"disarm": true});
        start.left = 1.;
        a.put(start);
        // S1 multiplies the base attack interval by attack@base_attack_time.
        // A value of 0.2 gives one fifth of the usual interval.
        if c.first && c.bat > 0. {
            a.put(Buff::new(
                S1_BAT,
                json!({"batMul": crate::layers::final_scaler(c.bat)}),
            ));
        }
        b.release_held(i);
    });
    // On landing she lets go of the fliers she was blocking.
    h.on_skill_end.on(0, false, |b, i, _| {
        if b.actors()[i].unit_config::<Taraxa>().is_none() {
            return;
        }
        b.actor_mut(i).remove("taraxa:takeoff");
        b.actor_mut(i).remove(S1_BAT);
        b.release_held(i);
    });
    h.on_attack_heal.on(0, false, |b, i, j, _, _, _| {
        let a = &b.actors()[i];
        if let Some(c) = a
            .unit_config::<Taraxa>()
            .copied()
            .filter(|c| !c.first && a.active)
        {
            splash_heal(b, i, j, c);
        }
    });
}

fn install_taraxa(b: &mut Battle, unit: usize) {
    // S1 draws one target at random from the injured allies; S2 can heal a second ally.
    b.hooks_mut()
        .on_before_attack
        .on_owned(unit, 0, false, |b, i, targets, _, _| {
            if b.hook_owner() != Some(i) {
                return;
            }
            let a = &b.actors()[i];
            let Some(c) = a.unit_config::<Taraxa>() else {
                return;
            };
            if !a.active {
                return;
            }
            let first = c.first;
            let injured = b.injured_allies_in_range(i);
            if first {
                targets.clear();
                if !injured.is_empty() {
                    let pick = (b.rng_draw() * injured.len() as f64).floor() as usize;
                    targets.push(injured[pick]);
                }
            } else if let Some(target) = injured
                .iter()
                .copied()
                // Allies blocking fliers first, then the lowest HP ratio.
                .min_by(|&j, &k| b.heal_order(HealFilter::FlyFirst, j, k))
            {
                targets.clear();
                targets.push(target);
                // When the primary target is airborne, heal another
                // injured ally. The simulation chooses the next lowest HP
                // fraction regardless of whether that ally is airborne.
                if b.actors()[target].flag(Flag::BlockFly)
                    && let Some(&extra) = injured.iter().find(|&&j| j != target)
                {
                    targets.push(extra);
                }
            }
        });
    // Talent: allies in range that block fliers take less damage (a 'protect' effect, only the strongest source
    // counts) and gain block count (once, whoever gives it). Held each frame, so both end as soon as the ally
    // leaves the range or stops blocking fliers.
    let i = unit;
    let Some(c) = b.actors()[i].unit_config::<Taraxa>().copied() else {
        return;
    };
    if c.protect <= 0. && c.block <= 0. {
        return;
    }
    b.hooks_mut().on_tick.watch(unit, Watch::ALLIES, move |b, _| {
        let on = b.actors()[i].alive && !b.actors()[i].hidden;
        let air: Vec<usize> = if on { air_allies(b, i).collect() } else { Vec::new() };
        let allies: Vec<usize> = b.ally_indices().collect();
        if c.protect > 0. {
            let m = 1. - c.protect;
            b.lease_strongest(allies.clone(), "protect", i, c.protect, |_, j| air.contains(&j), |_, _| {
                json!({"physTakenMul": m, "artsTakenMul": m})
            });
        }
        if c.block > 0. {
            b.lease_aura(allies, BLOCK, Some(BLOCK), Some(i), |_, j| air.contains(&j), || {
                let mut buff = Buff::new(BLOCK, json!({"blockCnt": c.block}));
                buff.source = Some(i);
                buff
            });
        }
    });
}
