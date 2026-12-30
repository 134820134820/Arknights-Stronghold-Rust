use simcore_engine::engine::{Cadence, First};
use super::{authored, n, num, status, string, yes};
use serde_json::{Value, json};
use simcore_engine::engine::{
    AttackType, Battle, Buff, DamageEvent, DeathReason, HealOptions,
    hooks::{Hooks, Watch},
};
use simcore_model::projectile_flight;
use simcore_model::unit_content::{
    Aftershocks, AttackProfile, Chain, DamageType, DollProfile, Funnel, Projectile, Status, Talent,
    TargetPriority, TraitBehavior,
};

pub(super) fn attack_profile(d: &Value, mode: &str) -> Result<AttackProfile, String> {
    let (attack, damage, projectile, can_hit_fly) = match string(d, "profession", "WARRIOR") {
        "SNIPER" => ("ranged", DamageType::Phys, Projectile::Arrow, true),
        "CASTER" | "SUPPORT" => ("ranged", DamageType::Arts, Projectile::Bolt, true),
        "MEDIC" => ("ranged", DamageType::Heal, Projectile::Orb, true),
        _ => ("melee", DamageType::Phys, Projectile::None, false),
    };
    let mut p = AttackProfile {
        doll: None,
        attack: attack.into(),
        damage,
        projectile,
        can_hit_fly,
        hit_sleep: false,
        priority: None,
        hit_all_blocked: false,
        all_in_range: false,
        skip_enemy_buff: None,
        take_enemy_buff: None,
        ground_only: false,
        range_tiles: false,
        no_heal: false,
        no_attack: false,
        no_attack_unless_skill: false,
        hits: 1,
        max_targets: 1,
        radius: None,
        splash_radius: 0.0,
        splash_scale: 1.0,
        aftershocks: None,
        splash_others_only: false,
        splash_ground_only: false,
        splash_dynamic: false,
        fly_scale: 1.0,
        blocked_scale: 1.0,
        front_scale: None,
        unblocked_scale: 1.0,
        status: None,
        heal_count: usize::from(damage == DamageType::Heal),
        element_heal_ratio: 0.,
        dp_on_kill: 0.0,
        chain: None,
        heal_chain: None,
        ranged_scale: None,
        two_hit_chance: 0.0,
        impact_critical: None,
        funnel: None,
        stored_energy_cap: 0,
        binding_attack: None,
        reinforcement_scale: None,
        heal_flight: None,
        trait_behavior: None,
    };
    use authored::ProfessionConfig;
    let config = authored::profession_config(string(d, "kitKey", ""), string(d, "charId", ""));
    let sub = string(d, "subProf", "");
    let kit_handles_profession = mode == "full"
        && matches!(config, ProfessionConfig::Authored(profession) if profession == sub);
    let tb = &d["traitBb"];
    if matches!(sub, "centurion" | "fearless" | "aoesniper" | "fortress") {
        p.blocked_scale = n(tb, "atk_scale", 1.);
    }
    if matches!(sub, "longrange" | "siegesniper" | "blastcaster")
        && (tb.get("min_dist").is_some() || tb.get("max_dist").is_some() || tb.get("damage_scale").is_some())
    {
        let id = string(d, "charId", "");
        let min = super::need(tb, "min_dist", id)?;
        let max = super::need(tb, "max_dist", id)?;
        let bonus = super::need(tb, "damage_scale", id)?;
        if max <= min {
            return Err(format!("{id}: max_dist must exceed min_dist"));
        }
        p.trait_behavior = Some(TraitBehavior::DistanceDamage { min, max, bonus });
    }
    let mut range_aoe = false;
    match sub {
        "dollkeeper" => {
            p.doll = Some(DollProfile {
                duration: n(tb, "duration", 20.0),
                token_hp: n(d, "dollTokenHp", 0.0),
                no_attack: false,
                hits_fly: false,
            });
        }
        "fastshot" => {
            p.priority = Some(TargetPriority::Fly);
            p.fly_scale = n(tb, "atk_scale", 1.0);
        }
        "closerange" => {
            if let Some(scale) = num(&tb["atk_scale"]) {
                p.front_scale = Some(((0..=5).map(|col| [0, col]).collect(), scale));
                p.trait_behavior = Some(TraitBehavior::Focus {
                    own_mark: false,
                });
            }
        }
        "longrange" => p.priority = Some(TargetPriority::LowDef),
        "loopshooter" => {
            if let Some(scale) = num(&tb["atk_scale"]) {
                p.trait_behavior = Some(TraitBehavior::NearTarget { scale });
            }
        }
        "bombarder" => {
            let times = n(tb, "attack@times", 2.);
            let ch = string(d, "charId", "");
            p.aftershocks = Some(Aftershocks {
                count: (times - 1.).max(1.) as usize,
                scale: n(tb, "attack@append_atk_scale", 0.5),
                timing: projectile_flight::aftershocks(ch)
                    .ok_or_else(|| format!("no aftershock timing for {ch}"))?,
            });
            p.splash_radius = 0.9;
            p.projectile = Projectile::Bomb;
            p.ground_only = true;
            p.can_hit_fly = false;
        }
        "siegesniper" => {
            p.priority = Some(TargetPriority::Heaviest);
            let talent = &d["namedTalents"][0]["bb"];
            if d["moduleActive"] == true && let Some(scale) = num(&talent["atk_scale"]) {
                p.trait_behavior = Some(TraitBehavior::HeavyTarget {
                    min_mass: super::need(talent, "value", string(d, "charId", ""))?,
                    scale,
                });
            }
        }
        "fortress" => fortress(&mut p),
        "soulcaster" => soulcaster(&mut p, tb),
        "aoesniper" => {
            // Artillery shells hit a 1.0-tile circle.
            p.splash_radius = 1.0;
            p.projectile = Projectile::Bomb;
        }
        "splashcaster" => {
            p.splash_radius = 1.1;
        }
        "blastcaster" => range_aoe = true,
        "mystic" => p.stored_energy_cap = n(tb, "times", 3.0).max(0.0).ceil() as usize,
        "funnel" => {
            p.projectile = Projectile::Drone;
            p.funnel = Some(Funnel {
                initial: n(tb, "init_atk_scale", 0.2),
                increment: n(tb, "delta_atk_scale", 0.15),
                maximum: n(tb, "max_atk_scale", 1.1),
            });
        }
        "chain" => {
            p.chain = Some(Chain {
                count: n(
                    tb,
                    "attack@max_target",
                    n(&d["traitNumbers"], "enemyChainCount", 3.0),
                ) as usize,
                falloff: num(&tb["attack@chain.atk_scale"])
                    .map(|v| 1.0 - v)
                    .unwrap_or(n(&d["traitNumbers"], "enemyChainFalloff", 0.15)),
                sluggish: n(tb, "attack@sluggish", 0.5),
            });
        }
        "chainhealer" => {
            let count = n(
                tb,
                "attack@chain.max_target",
                n(&d["traitNumbers"], "allyChainCount", 3.),
            );
            let falloff = num(&tb["attack@chain.atk_scale"])
                .map(|v| 1. - v)
                .unwrap_or(n(&d["traitNumbers"], "allyChainFalloff", 0.25));
            p.heal_chain = Some((count.max(1.) as usize, falloff, 1.));
        }
        "ringhealer" => p.heal_count = 3,
        "slower" => p.status = Some(status(Status::Sluggish, n(tb, "sluggish", 0.8))),
        "reaperrange" | "hunter" if kit_handles_profession => {}
        "underminer"
            if !kit_handles_profession && !tb["atk"].is_null() && !tb["duration"].is_null() =>
        {
            return Err(format!("unit status weaken {}", string(d, "id", "")));
        }
        "craftsman" => {
            p.trait_behavior = Some(TraitBehavior::Craftsman);
            p.attack = "melee".into();
            p.damage = DamageType::Phys;
            p.projectile = Projectile::None;
            p.can_hit_fly = false;
        }
        "shotprotector" => {
            p.attack = "ranged".into();
            p.can_hit_fly = true;
            p.projectile = Projectile::Arrow;
        }
        "wandermedic" => p.element_heal_ratio = n(tb, "ep_heal_ratio", 0.5),
        "unyield" => p.no_heal = true,
        "musha" => {
            p.no_heal = true;
            p.trait_behavior = Some(TraitBehavior::Musha {
                heal: n(tb, "value", 50.0),
            });
        }
        "reaper" => {
            p.no_heal = true;
            p.all_in_range = true;
            p.trait_behavior = Some(TraitBehavior::Reaper {
                heal: n(tb, "value", 50.0),
                ignore_buff_damage: false,
            });
        }
        "centurion" | "crusher" | "pusher" => {
            p.hit_all_blocked = true;
            if sub == "crusher" && let Some(scale) = num(&tb["damage_scale"]) {
                p.trait_behavior = Some(TraitBehavior::BlockedDamage { scale });
            }
        }
        "hammer" => {
            p.splash_radius = n(tb, "attack@ability_range_radius", 1.0);
            p.splash_scale = n(tb, "attack@atk_scale_2", 0.5);
            p.splash_others_only = true;
        }
        "sword" | "swordmaster" => {
            p.hits = 2;
            if let Some(scale) = num(&tb["damage_scale"]) {
                p.trait_behavior = Some(TraitBehavior::SwordSkillDamage { scale });
            }
        }
        "artsfghter" => p.damage = DamageType::Arts,
        "lord" => {
            p.can_hit_fly = true;
            p.ranged_scale = Some(n(tb, "atk_scale", 0.8));
        }
        "instructor" => p.unblocked_scale = n(tb, "atk_scale", 1.2),
        "bearer" => p.trait_behavior = Some(TraitBehavior::Bearer),
        "charger" => p.dp_on_kill = n(tb, "cost", 1.0),
        "reaperrange" if matches!(config, ProfessionConfig::AllInRange) => p.all_in_range = true,
        "tactician" => p.reinforcement_scale = Some(n(tb, "atk_scale", 1.5)),
        "agent" | "hookmaster" => p.can_hit_fly = true,
        // The dodge and taunt of this branch are added in `add_initial_talents`.
        "stalker" => p.all_in_range = true,
        "alchemist" => {
            p.attack = "ranged".into();
            p.can_hit_fly = true;
            p.projectile = Projectile::Lob;
        }
        "traper" => {
            p.attack = "ranged".into();
            p.can_hit_fly = false;
            p.projectile = Projectile::None;
        }
        "geek" => p.trait_behavior = Some(geek(tb)),
        "merchant" => {
            p.trait_behavior = Some(TraitBehavior::Merchant {
                interval: n(tb, "interval", 3.),
                cost: n(tb, "cost", -3.).abs(),
            });
        }
        "phalanx" => {
            p.no_attack_unless_skill = true;
            range_aoe = true;
            p.trait_behavior = Some(TraitBehavior::Phalanx {
                def: n(tb, "def", 2.0),
                res: n(tb, "magic_resistance", 20.0),
            });
        }
        "librator" => {
            p.no_attack_unless_skill = true;
            p.trait_behavior = Some(TraitBehavior::Librator {
                max: n(tb, "atk", 2.0),
                time: n(tb, "max_stack_cnt", 40.0),
                init: n(tb, "init_atk", 0.0),
            });
        }
        "bard" => {
            p.no_attack = true;
            p.damage = DamageType::Heal;
            p.trait_behavior = Some(TraitBehavior::Bard {
                ratio: n(tb, "attack@atk_to_hp_recovery_ratio", 0.1),
            });
        }
        "skywalker" => {
            p.can_hit_fly = true;
            p.trait_behavior = Some(SKYWALKER);
        }
        "incantationmedic" => {
            p.damage = DamageType::Arts;
            p.projectile = Projectile::Bolt;
            p.heal_count = 0;
            p.trait_behavior = Some(TraitBehavior::Incantation {
                ratio: n(tb, "scale", 0.5),
            });
        }
        "watchman" | "supportiveranger" | "primguard" => {}
        "" | "notchar1" | "artsprotector" | "primcaster" | "corecaster"
        | "physician" | "underminer" | "ritualist" | "summoner" | "protector" | "guardian"
        | "primprotector" | "blessing" | "duelist" | "fearless" | "fighter" | "pioneer"
        | "counsellor" | "executor" | "healer" => {}
        sub => return Err(format!("unit profession behavior {sub}")),
    }
    if let Some(damage) = d["dmgType"].as_str() {
        p.damage = DamageType::from_data(damage).ok_or_else(|| format!("damage type {damage}"))?;
    }
    match string(d, "attackKind", "") {
        "ranged" | "melee" => {
            p.attack = d["attackKind"].as_str().unwrap().into();
            if let Some(projectile) = d["projectile"].as_str() {
                p.projectile = Projectile::from_data(projectile)
                    .ok_or_else(|| format!("projectile {projectile}"))?;
            }
            p.can_hit_fly = d["canHitFly"]
                .as_bool()
                .unwrap_or(p.attack == "ranged" || p.can_hit_fly);
        }
        "heal" => {
            p.attack = "ranged".into();
            p.damage = DamageType::Heal;
        }
        "none" => p.no_attack_unless_skill = true,
        _ => {}
    }
    // This branch throws a boomerang whatever its generic projectile is.
    if d["subProf"] == "loopshooter" && p.attack == "ranged" {
        p.projectile = Projectile::Boomerang;
    }
    if let Some(value) = d["targetPriority"].as_str() {
        p.priority = Some(
            TargetPriority::from_data(value).ok_or_else(|| format!("target priority {value}"))?,
        );
    }
    if let Some(radius) = num(&d["splashRadius"]).filter(|v| *v > 0.0) {
        p.splash_radius = radius;
    }
    if d["type"] == "token" && n(&d["stats"], "atk", 0.0) <= 0.0 || p.damage == DamageType::None {
        p.no_attack = true;
    }
    if p.damage == DamageType::Heal && !p.no_attack {
        p.heal_count = p.heal_count.max(1);
    } else if p.damage != DamageType::Heal {
        p.heal_count = 0;
    }
    if p.ground_only {
        p.can_hit_fly = false;
    }
    if range_aoe {
        p.all_in_range = true;
        if p.attack == "ranged" {
            p.projectile = Projectile::Beam;
        }
    }
    Ok(p)
}

pub(super) fn add_initial_talents(d: &Value, talents: &mut Vec<Talent>) {
    // The trait buff comes before the unit's own talents.
    if string(d, "subProf", "") == "stalker" {
        let dodge = n(&d["traitBb"], "prob", 0.5);
        talents.push(Talent::Permanent {
            key: "trait:stalker".into(),
            mods: vec![
                ("dodgePhys".into(), dodge),
                ("dodgeArts".into(), dodge),

            ],
        });
    }
}

const PHALANX: &str = "trait:phalanxGuard";
const LIBRATOR_RAMP: &str = "trait:libratorRamp";
const LIBRATOR_BLOCK: &str = "trait:libratorBlock";
const COLS: i32 = 21;

// Applied before the kit's talents.
pub(super) const SKYWALKER: TraitBehavior = TraitBehavior::InitialFlag {
    key: "trait:skywalker",
    flag: "blockFly",
};

#[derive(Debug, Default)]
struct Ramp(f64);

/// Reaper heal queue; `generation` stands in for cancelling the pending delivery.
#[derive(Debug)]
struct ReaperHeal {
    window_end: f64,
    accepted: usize,
    limit: usize,
    next_heal_at: f64,
    pending: bool,
    generation: u64,
    queue: std::collections::VecDeque<f64>,
}
impl Default for ReaperHeal {
    fn default() -> Self {
        Self {
            window_end: f64::NEG_INFINITY,
            accepted: 0,
            limit: 0,
            next_heal_at: f64::NEG_INFINITY,
            pending: false,
            generation: 0,
            queue: Default::default(),
        }
    }
}

/// Live multiplier of the reaper trait's self-heal, set by kits that change it during a skill
/// (圣约送葬人 S3 `trait_ratio`). `None` keeps the trait value.
#[derive(Debug, Default)]
pub(crate) struct ReaperHealScale(pub Option<f64>);

const SELF_THROUGH: HealOptions = HealOptions {
    ignore_heal_free: true,
    ..HealOptions::SELF
};

fn reaper_reset(b: &mut Battle, i: usize) {
    let st = b.actor_mut(i).content_mut().get_or_default::<ReaperHeal>();
    *st = ReaperHeal {
        generation: st.generation + 1,
        ..Default::default()
    };
}

fn reaper_schedule(b: &mut Battle, i: usize) {
    let now = b.time();
    let st = b.actor_mut(i).content_mut().get_or_default::<ReaperHeal>();
    if st.pending || st.queue.is_empty() {
        return;
    }
    st.pending = true;
    let (generation, delay) = (st.generation, (st.next_heal_at - now).max(0.0));
    b.after_effect(delay, false, move |b| {
        if b.actors()[i]
            .content
            .get::<ReaperHeal>()
            .map(|s| s.generation)
            != Some(generation)
        {
            return;
        }
        b.actor_mut(i)
            .content_mut()
            .get_or_default::<ReaperHeal>()
            .pending = false;
        if !b.actors()[i].alive {
            reaper_reset(b, i);
            return;
        }
        let first_tick_start = b.time() - b.dt();
        let st = b.actor_mut(i).content_mut().get_or_default::<ReaperHeal>();
        let amount = st.queue.pop_front().unwrap_or(0.0);
        // Reserve the next healing deadline before invoking callbacks.
        st.next_heal_at = match st.queue.is_empty() {
            true => f64::NEG_INFINITY,
            false if st.next_heal_at.is_finite() => st.next_heal_at + 0.12,
            false => first_tick_start + 0.12,
        };
        b.heal_with_options(i, i, amount, SELF_THROUGH);
        reaper_schedule(b, i);
    });
}

/// Damage output of an operator onto an enemy: 武者 / 收割者 self heals.
fn self_heal_output(b: &mut Battle, i: usize, target: usize, hit: &mut DamageEvent, amount: &mut f64) {
    if !(*amount > 0.0)
        || hit.kind == DamageType::Element
        || !b.actors()[target].is_enemy()
        || !b.actors()[i].alive
    {
        return;
    }
    match behavior(b, i) {
        Some(TraitBehavior::Musha { heal }) => {
            b.heal_with_options(i, i, heal, SELF_THROUGH);
        }
        Some(TraitBehavior::Reaper {
            heal,
            ignore_buff_damage,
        }) => {
            // Filter first, so that ignored damage does not use up a queue slot.
            if ignore_buff_damage && hit.attack_type == AttackType::Buff {
                return;
            }
            // A kit may change the self-heal ratio while it runs; the queue snapshots the live value.
            let heal = b.actors()[i]
                .content()
                .get::<ReaperHealScale>()
                .and_then(|s| s.0)
                .map_or(heal, |scale| heal * scale);
            let now = b.time();
            let cap = b.actors()[i].block_capacity().floor().max(0.0) as usize;
            let st = b.actor_mut(i).content_mut().get_or_default::<ReaperHeal>();
            if now + 1e-9 >= st.window_end {
                st.limit = cap;
                if st.limit == 0 {
                    return;
                }
                st.window_end = now + 0.05;
                st.accepted = 0;
            }
            if st.accepted >= st.limit {
                return;
            }
            st.accepted += 1;
            st.queue.push_back(heal);
            reaper_schedule(b, i);
        }
        _ => {}
    }
}

fn behavior(b: &Battle, i: usize) -> Option<TraitBehavior> {
    b.actors()[i].unit_content()?.profile.trait_behavior
}

pub(super) fn fortress(profile: &mut AttackProfile) {
    profile.trait_behavior = Some(TraitBehavior::CloseMelee);
    profile.attack = "ranged".into();
    profile.splash_radius = 1.;
    profile.projectile = Projectile::Bomb;
    profile.can_hit_fly = false;
    profile.ground_only = true;
}

// Attacks also reach the enemies blocked by the owner's summons; 回光黯淡's SOC-X multiplies ATK against them.
pub(super) fn soulcaster(profile: &mut AttackProfile, trait_bb: &serde_json::Value) {
    profile.trait_behavior = Some(TraitBehavior::OwnedSummonBlockRange {
        blocked_scale: super::n(trait_bb, "atk_scale", 1.),
    });
}

pub(super) fn geek(trait_bb: &serde_json::Value) -> TraitBehavior {
    TraitBehavior::Geek {
        hp_drain: super::n(trait_bb, "hp_ratio", 0.03),
    }
}

// Merchants pay DP every `interval` seconds.
fn install_merchant(b: &mut Battle, i: usize, interval: f64, base_cost: f64) {
    b.schedule_periodic(Cadence::delayed(interval), Some(i), move |b| {
        if !b.actors()[i].is_alive() {
            return true;
        }
        let mut cancel = false;
        let mut cost = base_cost;
        b.notify_merchant_pay(i, &mut cost, &mut cancel);
        if b.actors()[i].is_alive() && !cancel {
            let cost = if cost.is_finite() {
                cost.max(0.)
            } else {
                base_cost
            };
            if !b.spend_dp(i, cost, 0.) {
                b.retreat(i, DeathReason::Merchant, false, false);
            }
        }
        true
    });
}

fn install_hp_drain(b: &mut Battle, i: usize, ratio: f64) {
    b.schedule_periodic(Cadence::delayed(1.), Some(i), move |b| {
        let a = &b.actors()[i];
        if a.is_alive() && !a.is_hidden() {
            b.pay_nonlethal_hp_cost(i, a.max_hp() * ratio);
        }
        true
    });
}

fn phalanx(b: &mut Battle, i: usize) {
    let Some(TraitBehavior::Phalanx { def, res }) = behavior(b, i) else {
        return;
    };
    let a = b.actor_mut(i);
    if a.active {
        a.remove(PHALANX);
    } else {
        a.put(Buff::new(PHALANX, json!({"defPct": def, "resFlat": res})));
    }
}

pub(super) fn librator_charge(b: &Battle, i: usize) -> f64 {
    b.actors()[i]
        .content()
        .get::<Ramp>()
        .map_or(0., |ramp| ramp.0)
}

pub(super) fn set_librator_charge(b: &mut Battle, i: usize, charge: f64) {
    b.actor_mut(i).content_mut().get_or_default::<Ramp>().0 = charge;
    librator_ramp(b, i);
}

fn librator_ramp(b: &mut Battle, i: usize) {
    let a = b.actor_mut(i);
    let ramp = a.content_mut().get_or_default::<Ramp>().0;
    if ramp > 0.0 {
        a.put(Buff::new(LIBRATOR_RAMP, json!({"atkPct": ramp})));
    } else {
        a.remove(LIBRATOR_RAMP);
    }
}

fn librator_block(b: &mut Battle, i: usize) {
    if b.actors()[i].active {
        b.actor_mut(i).remove(LIBRATOR_BLOCK);
        b.search_blockees(i);
    } else {
        b.actor_mut(i)
            .put(Buff::new(LIBRATOR_BLOCK, json!({"blockCnt": -99})));
        b.release(i);
    }
}

/// Deployed, visible allies whose tile is in the unit's range, without devices and those under 孤立.
pub(super) fn allies_in_grid(b: &Battle, by: usize) -> Vec<usize> {
    let keys = b.actors()[by].range_keys();
    (0..b.actors().len())
        .filter(|&j| {
            let a = &b.actors()[j];
            let (r, c) = a.tile();
            !a.is_enemy()
                && a.alive
                && !a.hidden
                && !a.device
                && r >= 0
                && c >= 0
                && keys.contains(&((r * COLS + c) as u16))
                // Other isolated allies are excluded.
                && (j == by || !a.is_isolated())
        })
        .collect()
}

/// nothing `Watch::ANYONE` covers changes.
pub(super) fn bard_aura(
    b: &mut Battle,
    bard: usize,
    first: f64,
    ratio: f64,
    inside: Option<Vec<usize>>,
) -> f64 {
    let key = format!("trait:bard:{}", bard + 1);
    let clock = Cadence::new(1., First::After(first));
    let value = b.actors()[bard].s.atk * ratio;
    let targets = inside.as_deref().unwrap_or_default();
    let (held, next) = b.sample_aura(bard, "trait:bard", targets, clock, |b, j| {
        let mut v = value;
        b.notify_bard_regen(bard, j, &mut v);
        v.max(0.)
    });
    for j in 0..b.actors().len() {
        let mine = b.actors()[j]
            .buffs()
            .iter()
            .find(|f| f.key == key && f.source == Some(bard))
            .map(|f| (f.seq, n(f.mods(), "hpRegen", 0.)));
        match (held.get(&j), mine) {
            (Some(&v), Some((_, old))) if (old - v).abs() <= 1e-12 => {}
            (Some(&v), mine) => {
                let mut buff = Buff::new(&key, json!({"hpRegen": v}));
                buff.source = Some(bard);
                if let Some((seq, _)) = mine {
                    buff.seq = seq;
                }
                b.actor_mut(j).put(buff);
            }
            (None, Some((seq, _))) => b.actor_mut(j).remove_by_seq(seq),
            (None, None) => {}
        }
    }
    next
}

/// A bard's trait heal on the allies in her range, its first trigger `first` s after an ally comes in.
pub(super) fn install_bard(
    b: &mut Battle,
    i: usize,
    first: f64,
    ratio: impl Fn(&simcore_engine::engine::Actor) -> f64 + 'static,
) {
    b.hooks_mut().on_tick.when(i, 0, Watch::ANYONE, move |b, _| {
        let a = &b.actors()[i];
        let r = ratio(a);
        let on = a.alive && !a.hidden;
        let covered = b.aura_allies(i, "trait:bard", on, |b, j| b.in_current_range(i, j));
        let inside = on.then_some(covered);
        bard_aura(b, i, first, r, inside)
    });
}

fn install_profession_hooks(b: &mut Battle, unit: usize) {
    match behavior(b, unit) {
        Some(TraitBehavior::HeavyTarget { .. }) => {
            b.hooks_mut().on_damage_calculate.from_unit(unit, 0, false, |b, i, j, hit| {
                if let Some(TraitBehavior::HeavyTarget { min_mass, scale }) = behavior(b, i)
                    && b.actors()[j].is_enemy()
                    && b.actors()[j].mass() >= min_mass
                {
                    hit.amount *= scale;
                }
            });
        }
        Some(TraitBehavior::NearTarget { .. }) => {
            b.hooks_mut().on_damage_calculate.from_unit(unit, 0, false, |b, i, j, hit| {
                if let Some(TraitBehavior::NearTarget { scale }) = behavior(b, i)
                    && b.actors()[j].body_tile_reach(b.actors()[i].tile()) <= 1
                {
                    hit.amount *= scale;
                }
            });
        }
        Some(TraitBehavior::Focus { .. }) => authored::hold_front(b, unit, |_| true),
        Some(TraitBehavior::BlockedDamage { scale }) => {
            b.hooks_mut().on_damage_output.from_unit(unit, 0, false, move |b, _, j, _, damage| {
                if b.actors()[j].blocker().is_some() {
                    *damage *= scale;
                }
            });
        }
        Some(TraitBehavior::DistanceDamage { min, max, bonus }) => {
            b.hooks_mut().on_damage_output.from_unit(unit, 0, false, move |b, unit, j, _, damage| {
                if b.actors()[j].is_enemy() {
                    let (x, y) = b.actors()[unit].position();
                    let (tx, ty) = b.actors()[j].position();
                    let distance = simcore_model::math::hypot(tx - x, ty - y);
                    *damage *= 1. + bonus * ((distance - min) / (max - min)).clamp(0., 1.);
                }
            });
        }
        Some(TraitBehavior::SwordSkillDamage { scale }) => {
            b.hooks_mut().on_damage_output.from_unit(unit, 0, false, move |b, unit, _, hit, damage| {
                if hit.is_skill || (hit.is_attack() && b.actors()[unit].active) {
                    *damage *= scale;
                }
            });
        }
        Some(TraitBehavior::Musha { .. }) => {
            b.hooks_mut()
                .on_damage_output
                .from_unit(unit, -10, false, self_heal_output);
        }
        Some(TraitBehavior::Reaper { .. }) => {
            b.hooks_mut().on_deploy.on_owned(unit, 0, false, |b, i, _| {
                if b.hook_owner() == Some(i) {
                    reaper_reset(b, i);
                }
            });
            b.hooks_mut().on_death.on_owned(unit, 0, false, |b, i| {
                if b.hook_owner() == Some(i) {
                    reaper_reset(b, i);
                }
            });
            b.hooks_mut()
                .on_damage_output
                .from_unit(unit, -10, false, self_heal_output);
        }
        Some(TraitBehavior::Incantation { .. }) => {
            b.hooks_mut()
                .on_damage_applied
                .from_unit(unit, 0, false, |b, i, j, _, amount, _| {
                    let Some(TraitBehavior::Incantation { ratio }) = behavior(b, i) else {
                        return;
                    };
                    if b.actors()[i].alive
                        && b.actors()[j].is_enemy()
                        && let Some(ally) = b.lowest_hp_ally_in_range(i)
                    {
                        // Use damage dealt, including any excess over remaining HP.
                        b.heal(i, ally, amount * ratio, false);
                    }
                });
        }
        Some(TraitBehavior::Phalanx { .. }) => {
            b.hooks_mut().on_deploy.on_owned(unit, 0, false, |b, i, _| {
                if b.hook_owner() == Some(i) {
                    phalanx(b, i);
                }
            });
            b.hooks_mut()
                .on_skill_open
                .on_owned(unit, 0, false, |b, i, k| {
                    if b.hook_owner() == Some(i) && !k.cast_event_only {
                        phalanx(b, i);
                    }
                });
            b.hooks_mut()
                .on_skill_end
                .on_owned(unit, 0, false, |b, i, emits| {
                    if b.hook_owner() == Some(i) && emits {
                        phalanx(b, i);
                    }
                });
        }
        Some(TraitBehavior::Librator { max, time, .. }) => {
            b.hooks_mut().on_deploy.on_owned(unit, 0, false, |b, i, _| {
                if b.hook_owner() == Some(i) {
                    set_librator_charge(b, i, 0.);
                    librator_block(b, i);
                }
            });
            // The module's opening stacks come at the end of the entrance.
            b.hooks_mut().on_located.on_owned(unit, 0, false, |b, i, _| {
                if b.hook_owner() == Some(i)
                    && let Some(TraitBehavior::Librator { max, init, .. }) = behavior(b, i)
                    && init > 0.
                {
                    set_librator_charge(b, i, max.min(librator_charge(b, i) + init));
                }
            });
            b.hooks_mut()
                .on_skill_open
                .on_owned(unit, 0, false, |b, i, k| {
                    if b.hook_owner() == Some(i) && !k.cast_event_only {
                        librator_block(b, i);
                    }
                });
            b.hooks_mut()
                .on_skill_end
                .on_owned(unit, 0, false, |b, i, emits| {
                    if b.hook_owner() == Some(i) && emits {
                        set_librator_charge(b, i, 0.);
                        librator_block(b, i);
                    }
                });
            b.schedule_periodic(Cadence::delayed(1.0), Some(unit), move |b| {
                if b.actors()[unit].alive && !b.actors()[unit].active {
                    let ramp = b.actor_mut(unit).content_mut().get_or_default::<Ramp>();
                    ramp.0 = max.min(ramp.0 + max / time);
                    let ramp = ramp.0;
                    b.actor_mut(unit)
                        .put(Buff::new(LIBRATOR_RAMP, json!({"atkPct": ramp})));
                }
                true
            });
        }
        Some(TraitBehavior::Bearer) => {
            b.hooks_mut()
                .on_skill_start
                .on_owned(unit, 0, false, |b, i, _| {
                    if b.hook_owner() == Some(i) {
                        b.actor_mut(i)
                            .put(Buff::new("trait:bearer", json!({"blockCnt": -99})));
                        b.release(i);
                    }
                });
            b.hooks_mut()
                .on_skill_end
                .on_owned(unit, 0, false, |b, i, emits| {
                    if b.hook_owner() == Some(i) && emits {
                        b.actor_mut(i).remove("trait:bearer");
                    }
                });
        }
        Some(TraitBehavior::OwnedSummonBlockRange { .. }) => {
            b.hooks_mut().on_tick.watch(unit, Watch::ANYONE, |b, _| {
                let i = b.hook_owner().unwrap();
                if b.actors()[i].is_alive() && !b.actors()[i].is_hidden() {
                    b.set_reached_targets(i, b.owned_summon_blocked(i));
                }
            });
        }
        Some(TraitBehavior::Merchant { interval, cost }) => {
            install_merchant(b, unit, interval, cost)
        }
        Some(TraitBehavior::Geek { hp_drain }) => install_hp_drain(b, unit, hp_drain),
        // continuous regeneration is an aura: stun does not stop it
        Some(TraitBehavior::Bard { ratio }) => {
            install_bard(b, unit, 0., move |_| ratio);
        }
        _ => {}
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, install_profession_hooks);
}

pub(super) fn trait_attack_speed(d: &Value, id: &str) -> Result<Option<f64>, String> {
    let speed = if yes(d, "traitSpeedRule") {
        Some(
            d["traitBb"]["attack_speed"]
                .as_f64()
                .or_else(|| d["moduleTalents"]["attack_speed"].as_f64())
                .filter(|value| value.is_finite() && *value != 0.)
                .ok_or_else(|| format!("unit conditional attack speed value {id}"))?,
        )
    } else {
        None
    };
    Ok(speed)
}

// Installed after the unit's own kit.
pub(super) fn install_trait_attack_speed(b: &mut Battle, unit: usize) {
    let actor = &b.actors()[unit];
    if actor.is_summon()
        || actor
            .unit_content()
            .and_then(|op| op.trait_attack_speed)
            .is_none()
    {
        return;
    }
    b.hooks_mut()
        .on_tick
        .watch(unit, Watch::ANYONE, |b, _| refresh_attack_speed(b));
    b.hooks_mut()
        .on_battle_start
        .on_owned(unit, 0, false, refresh_attack_speed);
    b.hooks_mut()
        .on_deploy
        .on_owned(unit, 0, false, |b, deployed, _| {
            if b.hook_owner() == Some(deployed) {
                refresh_attack_speed(b);
            }
        });
}

fn refresh_attack_speed(b: &mut Battle) {
    const KEY: &str = "trait:attack_speed";
    let Some(unit) = b.hook_owner() else { return };
    let actor = &b.actors()[unit];
    let wanted = actor.alive && b.aura_has(unit, None, false, 2);
    let has = actor.buffs().iter().any(|buff| buff.key == KEY);
    if wanted && !has {
        if let Some(aspd) = actor.unit_content().and_then(|op| op.trait_attack_speed) {
            b.actor_mut(unit).put(Buff::new(KEY, json!({"aspd":aspd})));
        }
    } else if !wanted && has {
        b.actor_mut(unit).remove(KEY);
    }
}
