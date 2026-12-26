use super::*;
use serde_json::json;
use simcore_engine::engine::{Battle, Buff, DamageEvent, Flag, HealOptions, StatusEvent};

pub(super) const SKILLS: &[&str] = &["skchr_huang_1", "skchr_huang_2", "skchr_huang_3"];

/// S3's cuts: 1.4 s to the first, then 1 s apart.
const FIRST_CUT: f64 = 1.4;
const CUTS: u32 = 8;
const RAMP: &str = "skill:huang:ramp";
const PENETRATION: &str = "talent:huang:defPen";
// Range 3-6.
const BURST_GRID: [[i32; 2]; 9] = [
    [1, 0],
    [1, 1],
    [1, 2],
    [0, 0],
    [0, 1],
    [0, 2],
    [-1, 0],
    [-1, 1],
    [-1, 2],
];

#[derive(Clone, Copy, Debug)]
struct Defib {
    threshold: f64,
    heal: f64,
    floor: f64,
    duration: f64,
}

#[derive(Clone, Copy, Debug)]
struct Huang {
    first: Defib,
    second: Option<Defib>,
    penetration: f64,
    penetration_hp: f64,
    resistance: f64,
    resistance_at: f64,
    atk: (f64, f64),
    aspd: (f64, f64),
    blocked_scale: f64,
    phys_reduction: f64,
    phys_reduction_hp: f64,
    attack_ramp: f64,
    defense_ramp: f64,
    burst_scale: f64,
    hp_loss: f64,
}

#[derive(Debug, Default)]
struct State {
    unspent: [bool; 2],
    lock_until: [f64; 2],
    ramp: Option<Ramp>,
}

#[derive(Debug, Default)]
struct Ramp {
    elapsed: f64,
    cycles: u32,
    cuts: u32,
}

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    k: &mut SkillContent,
) -> Result<(), String> {
    let raw = &d["skill"];
    let bb = &raw["bb"];
    let trait_bb = &d["traitBb"];
    let first = &d["namedTalents"][0]["bb"];
    let training = &d["namedTalents"][1]["bb"];
    let module = &d["moduleTalents"];
    match k.id.as_str() {
        "skchr_huang_1" => {
            k.kind = SkillKind::Instant;
            k.attack.enabled = true;
            k.attack.attack_scale = Some(n(bb, "atk_scale", 1.));
        }
        "skchr_huang_2" => {
            k.kind = SkillKind::Toggle;
            k.rule = SkillTrigger::SpFull;
            k.range = grid(&raw["rangeGrid"]).filter(|range| !range.is_empty());
            push_mod(&mut k.mods, "atkPct", n(bb, "atk", 0.));
            push_mod(&mut k.mods, "defPct", n(bb, "def", 0.));
        }
        _ => k.attack.no_attack = true,
    }
    u.kit_config = Some(std::sync::Arc::new(Huang {
        first: Defib {
            threshold: n(first, "hp_ratio", 0.25),
            heal: n(first, "huang_t_1[heal].hp_ratio", 0.5),
            floor: n(first, "huang_t_1[lock].min_hp_ratio", 0.5),
            duration: n(first, "huang_t_1[lock].duration", 6.),
        },
        second: num(&module["huang_e_003[lock].check_hp_ratio"]).map(|threshold| Defib {
            threshold,
            heal: n(module, "huang_e_003[lock].hp_ratio", 0.5),
            floor: n(module, "huang_e_003[lock].min_hp_ratio", 0.5),
            duration: n(module, "huang_e_003[lock].duration", 8.),
        }),
        penetration: n(module, "def_penetrate_fixed", 0.),
        penetration_hp: n(module, "hp_ratio", 0.5),
        resistance: (-n(
            training,
            "huang_t_2.one_minus_status_resistance",
            n(training, "one_minus_status_resistance", 0.),
        ))
        .clamp(0., 0.95),
        resistance_at: n(training, "huang_t_2.interval", n(training, "interval", 15.)),
        atk: (
            n(training, "huang_t_2[e_002_atk].atk", 0.),
            n(training, "huang_t_2[e_002_atk].interval", 0.),
        ),
        aspd: (
            n(training, "huang_t_2[e_002_atk_speed].attack_speed", 0.),
            n(training, "huang_t_2[e_002_atk_speed].interval", 0.),
        ),
        blocked_scale: n(trait_bb, "atk_scale", 1.),
        phys_reduction: n(trait_bb, "damage_resistance", 0.),
        phys_reduction_hp: n(trait_bb, "hp_ratio", 0.5),
        attack_ramp: n(bb, "atk", 0.),
        defense_ramp: n(bb, "def", 0.),
        burst_scale: n(bb, "damage_by_atk_scale", 1.),
        hp_loss: n(bb, "hp_ratio", 0.),
    }));
    Ok(())
}

fn penetration(b: &mut Battle, i: usize) {
    let a = b.actor_mut(i);
    let Some(c) = a.unit_config::<Huang>() else {
        return;
    };
    if c.penetration <= 0. {
        return;
    }
    let want = a.alive && !a.hidden && a.hp_ratio() + 1e-9 >= c.penetration_hp;
    let has = a.buffs().iter().any(|buff| buff.key == PENETRATION);
    if want && !has {
        a.put(Buff::new(
            PENETRATION,
            json!({"defIgnoreFlat": c.penetration}),
        ));
    } else if !want && has {
        a.remove(PENETRATION);
    }
}

fn tal_after(b: &mut Battle, i: usize, delay: f64, action: impl FnOnce(&mut Battle) + 'static) {
    let deployment = b.actors()[i].deployment();
    b.after_effect(delay, false, move |b| {
        let a = &b.actors()[i];
        if a.alive && !a.hidden && a.deployment() == deployment {
            action(b);
        }
    });
}

fn skill_damage(b: &mut Battle, i: usize, j: usize, amount: f64) {
    if b.actors()[j].alive {
        let mut damage = DamageEvent::new(Some(i), DamageType::Phys, amount);
        damage.is_skill = true;
        damage.tags.push("skill");
        b.deal_damage(j, damage);
    }
}

fn attack(b: &Battle, i: usize) -> f64 {
    let a = &b.actors()[i];
    a.attack()
}

fn finish(b: &mut Battle, i: usize, c: Huang) {
    let a = &b.actors()[i];
    b.pay_nonlethal_hp_cost(i, a.max_hp() * c.hp_loss);
    let a = &b.actors()[i];
    if a.alive && !a.hidden {
        let amount = attack(b, i) * c.burst_scale;
        // The final burst hits by tile, then encounter order, without a priority sort.
        for j in b.grid_targets_unsorted(i, &BURST_GRID, false) {
            skill_damage(b, i, j, amount);
        }
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.on_deploy.on(0, false, |b, i, _| {
        let Some(c) = b.actors()[i].unit_config::<Huang>().copied() else {
            return;
        };
        let state = b.actor_mut(i).content_mut().get_or_default::<State>();
        state.unspent = [true, c.second.is_some()];
        state.lock_until = [f64::NEG_INFINITY; 2];
        if c.resistance > 0. {
            tal_after(b, i, c.resistance_at, move |b| {
                let mut event = StatusEvent::new(Status::Resist, f64::INFINITY);
                event.value = Some(c.resistance);
                b.apply_status(Some(i), i, event);
            });
        }
        for ((value, delay), key, attr) in [
            (c.atk, "talent:huang:atk", "atkPct"),
            (c.aspd, "talent:huang:aspd", "aspd"),
        ] {
            if value != 0. {
                tal_after(b, i, delay, move |b| {
                    b.actor_mut(i).put(Buff::new(key, json!({(attr): value})));
                });
            }
        }
        penetration(b, i);
    });
    h.on_battle_start.on(0, false, |b| {
        for i in 0..b.operator_count() {
            penetration(b, i);
        }
    });
    // Each one has her own tick listener, registered when the talent is installed.
    h.install_unit.on(0, false, |b, i| {
        if b.actors()[i].unit_config::<Huang>().is_some() {
            b.hooks_mut().on_hp_tick(i, defibrillate);
            b.hooks_mut().on_tick.on_owned(i, 0, false, |b, _| {
                if let Some(i) = b.hook_owner() {
                    penetration(b, i);
                }
            });
        }
    });
    h.on_fatal.on(0, false, |b, i, _, _, prevented| {
        if b.actors()[i]
            .content
            .get::<State>()
            .is_some_and(|s| s.unspent.contains(&true))
        {
            *prevented = true;
        }
    });
    h.on_hp_damage.on(0, false, |b, i, _, damage| {
        let a = &b.actors()[i];
        let (Some(c), Some(s)) = (a.unit_config::<Huang>(), a.content.get::<State>()) else {
            return;
        };
        let floor = [Some(c.first), c.second]
            .into_iter()
            .zip(s.lock_until)
            .filter_map(|(defib, until)| defib.filter(|_| b.time() < until))
            .map(|defib| defib.floor)
            .fold(0., f64::max);
        if floor > 0. {
            // Cut the damage so that HP does not fall below the floor, a share of max HP.
            let hp = a.current_hp();
            damage.amount = damage.amount.min((hp - floor * a.max_hp()).max(0.));
        }
    });
    h.on_damage_hit.on(0, false, |b, j, damage| {
        let target = &b.actors()[j];
        if target.is_enemy()
            && target.blocker().is_some()
            && let Some(c) = damage
                .source
                .and_then(|i| b.actors()[i].unit_config::<Huang>())
        {
            damage.amount *= c.blocked_scale;
        }
        if let Some(c) = target.unit_config::<Huang>()
            && damage.kind == DamageType::Phys
            && target.hp_ratio() + 1e-9 >= c.phys_reduction_hp
        {
            damage.multiplier *= 1. - c.phys_reduction;
        }
    });
    h.on_skill_open.on(0, false, |b, i, k| {
        let a = b.actor_mut(i);
        if k.id == SKILLS[2] && a.unit_config::<Huang>().is_some() {
            a.content_mut().get_or_default::<State>().ramp = Some(Ramp::default());
            a.put(Buff::new(RAMP, json!({"atkPct": 0., "defPct": 0.})));
        }
    });
    h.on_skill_tick.on_kit::<Huang>(|b, i, k| {
        let dt = b.dt();
        let a = b.actor_mut(i);
        let Some(c) = a.unit_config::<Huang>().copied() else {
            return;
        };
        if !a.can_act() || a.flag(Flag::Sleep) {
            if a.content.get::<State>().is_some_and(|s| s.ramp.is_some()) {
                b.end_skill(i);
            }
            return;
        }
        let Some(ramp) = a
            .content_mut()
            .get_mut::<State>()
            .and_then(|s| s.ramp.as_mut())
        else {
            return;
        };
        ramp.elapsed += dt;
        let elapsed = ramp.elapsed + 1e-9;
        let cut = ramp.cuts < CUTS && elapsed >= FIRST_CUT + f64::from(ramp.cuts);
        ramp.cuts += u32::from(cut);
        // The stat increase steps every second on its own clock and the burst comes at nine seconds.
        let step = ramp.cycles < 9 && elapsed >= f64::from(ramp.cycles + 1);
        ramp.cycles += u32::from(step);
        let cycle = ramp.cycles;
        if step {
            // The S3 stat increase reaches its final value 1.05 s before the skill ends.
            let rate = (f64::from(cycle) / (k.duration - 1.05).max(1e-6)).min(1.);
            if let Some(buff) = a.buffs().iter().find(|buff| buff.key == RAMP) {
                let mut updated = Buff::new(
                    RAMP,
                    json!({"atkPct": c.attack_ramp * rate, "defPct": c.defense_ramp * rate}),
                );
                updated.seq = buff.seq;
                a.put(updated);
            }
        }
        if cut {
            for j in b.attack_range_candidates(i) {
                skill_damage(b, i, j, attack(b, i));
            }
        }
        if step && cycle == 9 {
            finish(b, i, c);
        }
    });
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        let a = b.actor_mut(i);
        let Some(c) = a.unit_config::<Huang>().copied() else {
            return;
        };
        let Some(ramp) = a
            .content_mut()
            .get_mut::<State>()
            .and_then(|s| s.ramp.take())
        else {
            return;
        };
        if ramp.cycles < 9 && a.alive && !a.hidden {
            finish(b, i, c);
        }
        b.actor_mut(i).remove(RAMP);
    });
}

fn defibrillate(b: &mut Battle, i: usize, _: f64) {
    let a = &b.actors()[i];
    let Some(c) = a.unit_config::<Huang>().copied() else {
        return;
    };
    let now = b.time();
    for (index, defib) in [Some(c.first), c.second].into_iter().enumerate() {
        let Some(defib) = defib else { continue };
        let a = b.actor_mut(i);
        if a.hp_ratio() > defib.threshold + 1e-9 {
            continue;
        }
        let health = a.max_hp();
        let s = a.content_mut().get_or_default::<State>();
        if s.unspent[index] && (index == 0 || !s.unspent[0]) {
            s.unspent[index] = false;
            s.lock_until[index] = now + defib.duration;
            if index == 0 || now >= s.lock_until[0] {
                b.heal_with_options(i, i, health * defib.heal, HealOptions::SELF);
            }
        }
    }
}
