use simcore_engine::engine::Beat;
use simcore_engine::engine::Cadence;
use super::*;
use serde_json::json;
use simcore_engine::engine::{
    Battle, Buff, DamageEvent, RedeployCost, StatusEvent, TileCoverage, hooks::Hooks,
};

const TOKEN: &str = "token_10037_mitm_trshrb";
const S2_BUFF: &str = "mitm:s2";
const ORTHO: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];
pub(super) const SKILLS: &[&str] = &["skchr_mitm_1", "skchr_mitm_2"];

#[derive(Clone, Copy, Debug)]
enum Skill {
    Blast {
        scale: f64,
        dp: f64,
    },
    Fortify {
        block: f64,
        defense: f64,
        interval: f64,
        packets: f64,
        per: f64,
    },
}

#[derive(Default, Debug)]
struct DpClock {
    acc: Beat,
    given: f64,
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let config = if skill.id == SKILLS[0] {
        skill.kind = SkillKind::Instant;
        Skill::Blast {
            scale: n(bb, "aoe_damage_scale", 1.),
            dp: n(bb, "cost", 0.),
        }
    } else {
        attack_bonus(skill, bb);
        skill.max_targets = Some(n(bb, "attack@max_target", 1.).max(1.) as usize);
        Skill::Fortify {
            block: n(bb, "mitm_s_2[to_token].block_cnt", 0.),
            defense: n(bb, "mitm_s_2[to_token].def", 0.),
            interval: n(bb, "mitm_s_2[cost].interval", 1.25).max(0.05),
            packets: n(bb, "mitm_s_2[cost].display", 12.).floor(),
            per: n(bb, "mitm_s_2[cost].cost", 1.),
        }
    };
    unit.board_token = Some(|_, u, def| {
        if u.id != TOKEN {
            return Ok(false);
        }
        let mut passive = skill_definition(&def["skill"])?;
        passive.kind = SkillKind::Passive;
        u.skill = Some(passive);
        car_kit(u, def);
        Ok(true)
    });
    unit.install_owned_hooks = Some(install_owned);
    unit.kit_config = Some(std::sync::Arc::new(config));
    Ok(())
}

fn apply_s2(b: &mut Battle, owner: usize, block: f64, defense: f64) {
    let Some(car) = living_car(b, owner) else {
        return;
    };
    if b.actors()[car].buffs.iter().any(|v| v.key == S2_BUFF) {
        return;
    }
    let talent = b.actors()[owner]
        .summon_definition(TOKEN)
        .and_then(|d| d["talents"].as_array())
        .into_iter()
        .flatten()
        .filter_map(|t| t["bb"]["block_cnt"].as_f64())
        .last()
        .or_else(|| {
            b.actors()[car]
                .buffs
                .iter()
                .find(|v| v.key == "mitm:block")
                .and_then(|v| v.mods()["blockCnt"].as_f64())
        })
        .unwrap_or(0.);
    let extra = block - talent;
    let mut mods = json!({"defPct":defense});
    if extra != 0. {
        mods["blockCnt"] = json!(extra);
    }
    let mut buff = Buff::new(S2_BUFF, mods);
    buff.source = Some(owner);
    b.actor_mut(car).put(buff);
    b.actor_mut(car).set_no_attack(true);
}

// S1: the DP comes and the car is chosen when the cast starts; the car blows up when the spell fires.
fn blast_open(b: &mut Battle, owner: usize, dp: f64) {
    b.add_dp(owner, dp);
    let car = living_car(b, owner).into_iter().collect();
    b.set_spell_targets(owner, car);
}

fn blast(b: &mut Battle, owner: usize, scale: f64) {
    let Some(car) = b.spell_targets(owner).first().copied().filter(|&car| b.actors()[car].alive) else {
        return;
    };
    let (r, c) = b.actors()[car].tile();
    let tiles = ORTHO.map(|(dy, dx)| (r + dy, c + dx));
    let amount = b.actors()[owner].s.atk * scale;
    for j in b.enemies_on_tiles(&tiles, TileCoverage::Occupied, true) {
        let mut hit = DamageEvent::classified(
            Some(owner), DamageType::Phys, amount,
            DamagePath::NotApplicable,
            AttackType::Normal,
        );
        hit.tags.push("mitm:blast");
        b.deal_damage(j, hit);
    }
    b.withdraw_token(car);
}

fn tick_dp(b: &mut Battle, owner: usize, interval: f64, packets: f64, per: f64) {
    let dt = b.dt();
    let Some(clock) = b
        .actor_mut(owner)
        .content_mut()
        .get_mut::<Option<DpClock>>()
        .and_then(Option::as_mut)
    else {
        return;
    };
    let added = clock.acc.advance_many(dt, Cadence::delayed(interval), ((packets-clock.given).ceil() as usize).min(64));
    clock.given += added as f64;
    for _ in 0..added {
        b.add_dp(owner, per);
    }
}

fn end_dp(b: &mut Battle, owner: usize, packets: f64, per: f64) {
    let Some(clock) = b
        .actor_mut(owner)
        .content_mut()
        .get_mut::<Option<DpClock>>()
        .and_then(Option::take)
    else {
        return;
    };
    if b.actors()[owner].alive && clock.given < packets {
        b.add_dp(owner, (packets - clock.given) * per);
    }
}

#[derive(Clone, Copy, Debug)]
struct Car {
    block: f64,
    taunt: f64,
    respawn: f64,
    wreck: [f64; 4],
}
#[derive(Default, Debug)]
struct Point {
    tile: Option<(i32, i32)>,
    generation: u32,
    waiting: bool,
    sweeping: bool,
}

fn car_stats(def: &Value) -> Car {
    let get = |key: &str, default: f64| {
        def["talents"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|t| t["bb"][key].as_f64())
            .last()
            .unwrap_or(default)
    };
    Car {
        block: get("block_cnt", 0.),
        taunt: get("taunt_level", 0.),
        respawn: get("interval", 15.).max(0.05),
        wreck: [
            get("trshrb_t_1[trash_born].max_hp", 0.),
            get("trshrb_t_1[trash_born].atk", 0.),
            get("trshrb_t_1[trash_born].def", 0.),
            get("trshrb_t_1[trash_born].block_cnt", 0.),
        ],
    }
}

fn living_car(b: &Battle, owner: usize) -> Option<usize> {
    b.reinforcement(owner)
        .filter(|&i| b.actors()[i].unit_config::<Car>().is_some())
        .or_else(|| {
            b.actors().iter().position(|a| {
                a.alive && a.summon_owner() == Some(owner) && a.unit_config::<Car>().is_some()
            })
        })
}

fn car_kit(u: &mut UnitContent, def: &Value) {
    let c = car_stats(def);
    u.install_owned_hooks = Some(install_car);
    u.kit_config = Some(std::sync::Arc::new(c));
}

/// The car the player placed: only one can be deployed at a time, so it is the tactical point's only car.
fn placed_car(b: &Battle, owner: usize) -> Option<usize> {
    b.actors().iter().position(|a| {
        a.summon_owner() == Some(owner) && a.unit_config::<Car>().is_some() && !a.uid().is_null()
    })
}

fn try_spawn(b: &mut Battle, owner: usize) {
    let a = &b.actors()[owner];
    let point = a.content().get::<Point>();
    if !a.alive || point.is_some_and(|p| p.waiting || p.sweeping) || living_car(b, owner).is_some()
    {
        return;
    }
    let tile = point.and_then(|p| p.tile);
    if let Some(car) = placed_car(b, owner) {
        b.redeploy_home(car, RedeployCost::Free);
    } else if let Some(p) = tile.or_else(|| b.tactical_point(owner)) {
        b.spawn_kit_token(owner, TOKEN, p, car_kit);
    }
}

fn car_deployed(b: &mut Battle, owner: usize, car: usize) {
    let tile = b.actors()[car].tile();
    b.actor_mut(owner)
        .content_mut()
        .get_or_default::<Point>()
        .tile = Some(tile);
    b.set_reinforcement(owner, Some(car));
    b.actor_mut(car).set_no_attack(false);
    let block = b.actors()[car].unit_config::<Car>().unwrap().block;
    if block != 0. {
        b.actor_mut(car)
            .put(Buff::new("mitm:block", json!({"blockCnt": block})));
    }
}

fn clear_owned(b: &mut Battle, owner: usize) {
    let p = b.actor_mut(owner).content_mut().get_or_default::<Point>();
    p.generation = p.generation.wrapping_add(1);
    p.sweeping = true;
    p.tile = None;
    p.waiting = false;
    for i in 0..b.actors().len() {
        if b.actors()[i].alive
            && b.actors()[i].summon_owner() == Some(owner)
            && b.actors()[i].key() == TOKEN
        {
            b.withdraw_token(i);
        }
    }
    b.actor_mut(owner)
        .content_mut()
        .get_or_default::<Point>()
        .sweeping = false;
    b.set_reinforcement(owner, None);
}

fn spawn_wrecks(b: &mut Battle, owner: usize, car: usize, config: Car) {
    let (r, c) = b.actors()[car].tile();
    for (dr, dc) in ORTHO {
        let p = (r + dr, c + dc);
        if b.battlefield().can_stand(p) && !b.reserved(p, None) {
            b.spawn_kit_token(owner, TOKEN, p, |u, _| {
                let [hp, atk, def, block] = config.wreck;
                u.stats.max_hp = (u.stats.max_hp * (1. + hp)).max(1.);
                u.stats.atk = (u.stats.atk * (1. + atk)).max(0.);
                u.stats.def = (u.stats.def * (1. + def)).max(0.);
                u.stats.block_count = block.max(0.);
                u.profile.no_attack = true;
            });
        }
    }
}

fn on_car_down(b: &mut Battle, owner: usize, car: usize, c: Car) {
    if b.actors()[owner]
        .content()
        .get::<Point>()
        .is_some_and(|p| p.sweeping)
    {
        return;
    }
    b.set_reinforcement(owner, None);
    spawn_wrecks(b, owner, car, c);
    if !b.actors()[owner].alive {
        return;
    }
    let p = b.actor_mut(owner).content_mut().get_or_default::<Point>();
    if p.waiting {
        return;
    }
    p.waiting = true;
    let generation = p.generation;
    b.after_effect(c.respawn, false, move |b| {
        if !b.actors()[owner].alive {
            return;
        }
        let p = b.actor_mut(owner).content_mut().get_or_default::<Point>();
        if p.generation != generation {
            return;
        }
        p.waiting = false;
        try_spawn(b, owner);
    });
}

pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, owner| {
        if let Some(c) =
            b.actors()[owner].unit_config::<Car>().copied().filter(|c| c.taunt != 0.)
        {
            b.hold_block_aura_on(owner, Watch::ANYONE, move |b| {
                let up = b.actors()[owner].alive;
                let mut taunt = StatusEvent::new(Status::Taunt, 0.);
                taunt.value = Some(c.taunt);
                let all = 0..b.actors().len();
                b.lease_timed_event(owner, all, taunt, |b, j| {
                    up && b.actors()[j].alive && b.actors()[j].blocker() == Some(owner)
                });
            });
        }
        if b.actors()[owner].unit_config::<Skill>().is_some() {
            b.schedule_periodic(Cadence::delayed(0.5), Some(owner), move |b| {
                try_spawn(b, owner);
                true
            });
        }
    });
    h.on_deploy.on(-1, false, |b, i, _| {
        if b.actors()[i].unit_config::<Car>().is_some()
            && let Some(owner) = b.actors()[i].summon_owner()
        {
            b.switch_attack_mode(i, 1);
            car_deployed(b, owner, i);
        }
    });
    h.on_skill_open.on(0, false, |b, i, _| {
        match b.actors()[i].unit_config::<Skill>().copied() {
            Some(Skill::Blast { dp, .. }) => blast_open(b, i, dp),
            Some(Skill::Fortify { block, defense, .. }) => {
                b.actor_mut(i)
                    .content_mut()
                    .insert(Some(DpClock::default()));
                apply_s2(b, i, block, defense);
            }
            None => {}
        }
    });
    h.on_skill_spell.on(0, false, |b, i, _| {
        if let Some(Skill::Blast { scale, .. }) = b.actors()[i].unit_config::<Skill>().copied() {
            blast(b, i, scale);
        }
    });
    h.on_skill_tick.on_kit::<Skill>(|b, i, _| {
        if let Some(Skill::Fortify { interval, packets, per, .. }) = b.actors()[i].unit_config::<Skill>().copied()
        {
            tick_dp(b, i, interval, packets, per);
        }
    });
    h.on_skill_end.on(0, false, |b, i, _| {
        if let Some(Skill::Fortify { packets, per, .. }) =
            b.actors()[i].unit_config::<Skill>().copied()
        {
            end_dp(b, i, packets, per);
            if let Some(car) = living_car(b, i)
                .filter(|&car| b.actors()[car].buffs.iter().any(|v| v.key == S2_BUFF))
            {
                b.actor_mut(car).remove(S2_BUFF);
                b.actor_mut(car).set_no_attack(false);
                // The tactical kit replaces a recalled car with its own summon.
                b.withdraw_token(car);
            }
        }
    });
}

fn install_owned(b: &mut Battle, owner: usize) {
    let h = b.hooks_mut();
    h.on_deploy.on_owned(owner, -1, false, |b, i, _| {
        if b.hook_owner() == Some(i) {
            clear_owned(b, i);
            try_spawn(b, i);
        }
    });
    h.on_death.on_owned(owner, 0, false, |b, i| {
        if b.hook_owner() == Some(i) {
            clear_owned(b, i);
        }
    });
}

fn install_car(b: &mut Battle, car: usize) {
    // A downed car comes back in its own time.
    b.set_summon_deployment_condition(car, |b, i, _| {
        b.actors()[i]
            .summon_owner()
            .and_then(|o| b.actors()[o].content().get::<Point>())
            .is_none_or(|p| !p.waiting)
    });
    b.hooks_mut().on_death.on_owned(car, 0, false, |b, i| {
        if b.hook_owner() == Some(i)
            && let Some(owner) = b.actors()[i].summon_owner()
        {
            let c = *b.actors()[i].unit_config::<Car>().unwrap();
            on_car_down(b, owner, i, c);
        }
    });
}
