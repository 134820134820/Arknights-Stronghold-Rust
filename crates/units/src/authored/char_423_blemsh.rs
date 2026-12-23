use super::*;
use serde_json::json;
use simcore_engine::engine::{AuraClock, Battle, Buff, DamageEvent, Flag, SpGainOptions, SpSource};
use std::rc::Rc;

const S1: &str = "skchr_blemsh_1";
const S2: &str = "skchr_blemsh_2";
const S3: &str = "skchr_blemsh_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];
const REGEN: &str = "blemsh:s2-regen";

#[derive(Debug)]
struct Blemsh {
    grid: Range,
    mercy: f64,
    sp: f64,
    heal: f64,
    regen: f64,
    bonus: f64,
    module_heal: f64,
    module_threshold: f64,
}

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    sk: &mut SkillContent,
) -> Result<(), String> {
    let raw = &d["skill"];
    let bb = &raw["bb"];
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    let module = &d["traitBb"];
    u.install_owned_hooks = Some(install_talents);
    u.profile.hit_sleep = true;
    sk.trigger_allies = false;
    sk.trigger_heal = Some(false);
    match sk.id.as_str() {
        S1 => {
            sk.kind = instant_kind(sk.charges);
            sk.attack.enabled = true;
            sk.attack.attack_scale = Some(n(bb, "atk_scale", 1.));
        }
        S2 => {
            sk.kind = SkillKind::Duration;
            push_mod(&mut sk.mods, "atkPct", n(bb, "atk", 0.));
        }
        S3 => {
            sk.kind = SkillKind::Duration;
            // the default trigger, unless the data has its own auto-cast rule
            if sk.rule != SkillTrigger::Official {
                sk.rule = SkillTrigger::Default;
            }
            push_mod(&mut sk.mods, "atkPct", n(bb, "atk", 0.));
            push_mod(&mut sk.mods, "defPct", n(bb, "def", 0.));
            sk.attack.enabled = true;
        }
        _ => return Err(format!("unsupported Blemsh skill {}", sk.id)),
    }
    let guard = n(module, "damage_resistance", 0.);
    if guard > 0. {
        u.talents.push(Talent::Permanent {
            key: "trait:blemsh_guard".into(),
            mods: vec![("dmgTakenMul".into(), 1. - guard)],
        });
    }
    u.kit_config = Some(Rc::new(Blemsh {
        grid: grid(&raw["rangeGrid"]).unwrap_or_else(|| {
            (-1..=1)
                .flat_map(|r| (-1..=1).map(move |c| [r, c]))
                .collect()
        }),
        mercy: n(t1, "atk_scale", 1.),
        sp: n(t0, "sp", 1.),
        heal: n(bb, "heal_scale", 0.),
        regen: n(
            bb,
            "attack@atk_to_hp_recovery_ratio",
            n(bb, "atk_to_hp_recovery_ratio", 0.),
        ),
        bonus: n(bb, "attack@blemsh_s_3_extra_dmg[magic].atk_scale", 0.),
        module_heal: if guard > 0. {
            0.
        } else {
            n(module, "heal_scale", 0.)
        },
        module_threshold: n(module, "hp_ratio", 0.5),
    }));
    Ok(())
}

fn regen_key(i: usize) -> String {
    format!("blemsh:regen:{}", i + 1)
}

/// S2 regeneration for the allies in her grid. The rate is set from her ATK at the start and every 1 s after.
/// Held each frame from the moment the cast fires; gone the frame an ally leaves or the skill ends.
fn regen(b: &mut Battle, i: usize) {
    let a = &b.actors()[i];
    let Some(c) = a.unit_config::<Blemsh>().filter(|c| c.regen > 0.) else {
        return;
    };
    let grid = c.grid.clone();
    let on = a.alive
        && !a.hidden
        && a.active
        && !a.spell_pending()
        && a.skill_definition().is_some_and(|k| k.id == S2);
    let value = a.attack() * c.regen;
    let wants = |b: &Battle, j: usize| {
        let a = &b.actors()[j];
        on && a.alive && !a.hidden && !a.device && (j == i || !a.flag(Flag::Isolated)) && b.inside_range(i, j, &grid)
    };
    let allies: Vec<usize> = b.ally_indices().collect();
    let inside: Option<Vec<(usize, usize)>> =
        on.then(|| allies.iter().copied().filter(|&j| wants(b, j)).map(|j| (i, j)).collect());
    let now = b.time();
    let key = regen_key(i);
    let due = b.pulse_aura(i, REGEN, now, inside.as_deref(), |_| AuraClock { first: 0., interval: 1. });
    let make = || {
        let mut buff = Buff::new(&key, json!({"hpRegen": value}));
        buff.source = Some(i);
        buff
    };
    for (_, j) in due {
        if let Some(seq) = b.actors()[j].buffs().iter().find(|x| x.key == key && x.source == Some(i)).map(|x| x.seq) {
            let mut buff = make();
            buff.seq = seq;
            b.actor_mut(j).put(buff);
        }
    }
    b.lease_aura(allies, &key, None, Some(i), wants, make);
}

fn refresh_sleep_range(b: &mut Battle, i: usize) {
    let Some(c) = b.actors()[i].unit_config::<Blemsh>() else {
        return;
    };
    let mut tiles = b
        .tiles_in_grid(i, &c.grid)
        .filter(|&tile| {
            b.actors().iter().any(|a| {
                a.is_enemy()
                    && a.alive
                    && !a.hidden
                    && !a.is_flying()
                    && a.flag(Flag::Sleep)
                    && !a.flag(Flag::Untargetable)
                    && a.body_tile_reach(tile) == 0
            })
        })
        .collect::<Vec<_>>();
    tiles.sort_unstable();
    b.set_extra_range(i, tiles);
}

fn heal_in_grid(b: &mut Battle, i: usize, skip_self: bool) {
    let a = &b.actors()[i];
    let Some(c) = a.unit_config::<Blemsh>().filter(|c| c.heal > 0.) else {
        return;
    };
    let amount = a.attack() * c.heal;
    let target = b
        .injured_allies_in_grid(i, &c.grid)
        .into_iter()
        .find(|&j| !skip_self || j != i);
    if let Some(j) = target {
        b.heal(i, j, amount, false);
    }
}

pub(super) fn install(h: &mut Hooks) {
    // S2 picks its targets and puts them to sleep when the cast fires, and its healing mode starts then too.
    // Only the attack lock holds from the start of the cast.
    h.on_skill_spell.on(0, false, |b, i, sk| {
        if sk.id != S2 || b.actors()[i].unit_config::<Blemsh>().is_none() {
            return;
        }
        let a = &b.actors()[i];
        let duration = a.time_left;
        let tile = a.tile();
        let targets = b
            .actors()
            .iter()
            .enumerate()
            .filter_map(|(j, e)| {
                (e.is_enemy()
                    && e.alive
                    && !e.hidden
                    && (e.blocker == Some(i) || (!e.is_flying() && e.body_tile_reach(tile) == 0)))
                    .then_some(j)
            })
            .collect::<Vec<_>>();
        for j in targets {
            b.status(i, j, Status::Sleep, duration);
        }
        refresh_sleep_range(b, i);
    });
    h.on_skill_tick.on_kit::<Blemsh>(|b, i, sk| {
        if sk.id != S2 || b.actors()[i].unit_config::<Blemsh>().is_none() || b.actors()[i].spell_pending() {
            return;
        }
        refresh_sleep_range(b, i);
    });
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        let a = &b.actors()[i];
        if !a.skill_definition().is_some_and(|k| k.id == S2) || a.unit_config::<Blemsh>().is_none()
        {
            return;
        }
        b.set_extra_range(i, Vec::new());
    });
    h.on_main_attack_hit.on(0, false, |b, i, j, hit| {
        let a = &b.actors()[i];
        let Some(c) = a.unit_config::<Blemsh>().filter(|_| hit.is_skill()) else {
            return;
        };
        match a.skill_definition().map(|k| k.id.as_str()) {
            Some(S1) => heal_in_grid(b, i, false),
            Some(S3) if c.bonus > 0. && b.actors()[j].alive => {
                let mut damage = DamageEvent::new(Some(i), DamageType::Arts, a.attack() * c.bonus);
                damage.is_skill = true;
                damage.tags = vec!["skill", "blemshBonus"];
                b.deal_damage(j, damage);
            }
            _ => {}
        }
    });
    h.on_attack.on(0, false, |b, i, _, skill, _| {
        let a = &b.actors()[i];
        if !a.is_operator() {
            return;
        }
        if skill && a.skill_definition().is_some_and(|k| k.id == S3) {
            heal_in_grid(b, i, true);
        }
    });
}

fn install_talents(b: &mut Battle, unit: usize) {
    b.hooks_mut().on_tick.on_owned(unit, 0, false, |b, _| regen(b, b.hook_owner().unwrap()));
    b.hooks_mut()
        .on_attack
        .on_owned(unit, 0, false, |b, i, _, _, _| {
            let o = b.hook_owner().unwrap();
            let owner = &b.actors()[o];
            let a = &b.actors()[i];
            if !owner.alive
                || owner.hidden
                || !a.is_operator()
                || a.field_seat() != owner.field_seat()
                || !a
                    .skill_definition()
                    .is_some_and(|k| k.sp_type == SpType::Hurt)
            {
                return;
            }
            // Only the first living holder on this field grants SP.
            if b.actors()[..o].iter().any(|u| {
                u.alive
                    && !u.hidden
                    && u.field_seat() == owner.field_seat()
                    && u.unit_config::<Blemsh>().is_some()
            }) {
                return;
            }
            let sp = owner.unit_config::<Blemsh>().unwrap().sp;
            b.gain_skill_points(i, sp, SpSource::Talent, SpGainOptions::default());
        });
    b.hooks_mut()
        .on_before_attack
        .on_owned(unit, 0, false, |b, i, targets, _, _| {
            if b.hook_owner() != Some(i) {
                return;
            }
            if let Some(j) = b.actors().iter().position(|e| {
                e.is_enemy()
                    && e.alive
                    && !e.hidden
                    && !e.is_flying()
                    && e.flag(Flag::Sleep)
                    && !e.flag(Flag::Untargetable)
                    && b.range_tiles_of(i).any(|tile| e.body_tile_reach(tile) == 0)
            }) {
                let limit = targets.len().max(1);
                targets.retain(|&target| target != j);
                targets.insert(0, j);
                targets.truncate(limit);
            }
        });
    b.hooks_mut()
        .on_damage_hit
        .on_owned(unit, 0, false, |b, j, hit| {
            let i = b.hook_owner().unwrap();
            if hit.source == Some(i)
                && b.actors()[j].is_enemy()
                && b.actors()[j].flag(Flag::Sleep)
                && let Some(c) = b.actors()[i].unit_config::<Blemsh>()
            {
                // Increase attack strength against sleeping targets before defence.
                hit.amount *= c.mercy;
            }
        });
    if b.actors()[unit]
        .unit_config::<Blemsh>()
        .unwrap()
        .module_heal
        > 0.
    {
        b.hooks_mut()
            .on_heal
            .on_owned(unit, 0, false, |b, i, j, amount, _| {
                let o = b.hook_owner().unwrap();
                if i != Some(o) {
                    return;
                }
                if let Some(c) = b.actors()[o].unit_config::<Blemsh>()
                    && c.module_heal > 0.
                    && b.actors()[j].hp_ratio() < c.module_threshold
                {
                    *amount *= c.module_heal;
                }
            });
    }
}
