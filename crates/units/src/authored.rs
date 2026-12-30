use simcore_engine::engine::Cadence;
use super::*;
use simcore_engine::engine::{
    Actor, AttackType, Battle, DamagePath, FRONT, HeldClock,
    hooks::{Fatal, Hooks, ON_CHANGE, Watch, fatal_order},
};

/// A ground contact keeps its derived buff until it leaves the module's unextended range.
fn install_ground_aspd(
    b: &mut Battle,
    i: usize,
    key: &'static str,
    grid: Option<&'static [[i32; 2]]>,
    needed: usize,
    aspd: f64,
) {
    use simcore_engine::engine::Attr;
    if aspd <= 0. {
        return;
    }
    b.hold_aura_on(i, Watch::ANYONE, move |b| {
        let on = b.actors()[i].alive && !b.actors()[i].hidden;
        let covered = b.aura_members(
            i,
            key,
            |b, j| {
                let e = &b.actors()[j];
                on && e.is_enemy() && e.alive && !e.hidden && match grid {
                    Some(grid) => b.inside_range(i, j, grid),
                    None => b.in_garrison_range(i, j, true),
                }
            },
            |b, j| !b.actors()[j].is_flying(),
        );
        b.hold_stats(i, key, (covered.len() >= needed).then_some([(Attr::Aspd, aspd)]));
    });
}

fn physical_guard(b: &mut Battle, i: usize, threshold: f64, resistance: f64) {
    if resistance > 0. {
        let on = b.actors()[i].hp_ratio() > threshold - 1e-5;
        b.hold_stats(i, "trait:physicalGuard", on.then_some([
            (simcore_engine::engine::Attr::PhysTakenMul, 1. - resistance),
        ]));
    }
}

fn recheck_on_deploy(
    b: &mut Battle,
    i: usize,
    key: &'static str,
    interval: f64,
    check: impl Fn(&mut Battle, usize) + 'static,
) {
    b.hold_timed_aura(i, Watch::ALLIES, move |b, now| {
        let a = &b.actors()[i];
        let inside = if a.is_alive() { &[i][..] } else { &[] };
        let due = b.pulse_targets(i, key, now, inside, Cadence::delayed(interval));
        if !due.is_empty() {
            check(b, i);
        }
        b.next_pulse(i, key)
    });
}

// Only the enabled parent can check its condition or trigger a derived buff.
fn first_aura(b: &mut Battle, i: usize, key: &str, targets: &[usize]) {
    b.lease_on(targets, key, i, simcore_engine::engine::Grant::unranked(0.), || Value::Null);
}

fn combined_miss(cuts: impl Iterator<Item = f64>) -> f64 {
    1. - cuts.map(|cut| (1. - cut).max(0.)).product::<f64>()
}

const X1: &[[i32; 2]] = &[
    [2, 0],
    [1, -1],
    [1, 0],
    [1, 1],
    [0, -2],
    [0, -1],
    [0, 0],
    [0, 1],
    [0, 2],
    [-1, -1],
    [-1, 0],
    [-1, 1],
    [-2, 0],
];

fn cannot_attack(b: &Battle, unit: usize) -> bool {
    use simcore_engine::engine::Flag;
    let a = &b.actors()[unit];
    a.flag(Flag::Stun)
        || a.palsying_until() > b.time()
        || (a.flag(Flag::Disarm) && !a.flag(Flag::Invulnerable) && !a.is_entering())
}

// While the owner cannot attack, its idle funnels can still pick a target once the attack timer is ready.
// Otherwise the owner's own shots assign the target.
fn idle_funnel_target(b: &Battle, unit: usize, autonomous: bool) -> Option<usize> {
    use simcore_engine::engine::Flag;
    let owner = &b.actors()[unit];
    if !autonomous && (!cannot_attack(b, unit) || owner.attack_cooldown() > 1e-9) {
        return None;
    }
    b.attack_candidates(unit, owner.unit_content()?.profile.priority)
        .into_iter()
        .find(|&j| !b.actors()[j].flag(Flag::Sleep))
}

// Preserve the fraction of the shot timer remaining when attack speed changes.
fn reperiod(held: &mut f64, period: f64) -> f64 {
    let last = std::mem::replace(held, period);
    if last > 0. { period / last } else { 1. }
}

/// The aura that marks the enemies on the tiles of the unit's `front_scale`.
pub(super) fn hold_front(b: &mut Battle, owner: usize, admits: fn(&Actor) -> bool) {
    b.hold_aura_on(owner, Watch::ANYONE, move |b| {
        b.aura_members(
            owner,
            FRONT,
            |b, j| {
                let (a, e) = (&b.actors()[owner], &b.actors()[j]);
                a.alive && !a.hidden && e.is_enemy() && e.alive && !e.hidden && {
                    let front = &a.unit_content().expect("an operator").profile.front_scale;
                    front.as_ref().is_some_and(|(grid, _)| b.inside_range(owner, j, grid))
                }
            },
            |b, j| admits(&b.actors()[j]),
        );
    });
}

fn withdraw_tokens_on_exit(b: &mut Battle, owner: usize) {
    b.hooks_mut().on_death.on_owned(owner, 0, false, |b, i| {
        if b.hook_owner() == Some(i) {
            b.withdraw_owned_devices(i);
        }
    });
}

// A hit spends one projectile, regardless of how many bodies it touches.
fn orbit_contact(
    b: &Battle,
    (x, y): (f64, f64),
    radius: f64,
    angle: f64,
    hit_radius: f64,
    ground_only: bool,
) -> Option<usize> {
    use simcore_engine::math::{cos, sin};
    let point = (x - radius * sin(angle), y + radius * cos(angle));
    b.foes_in_collider_radius(point, hit_radius)
        .into_iter()
        .find(|&j| !ground_only || !b.actors()[j].is_flying())
}

type Configure = fn(&mut UnitContent, &Value, &mut SkillContent) -> Result<(), String>;

#[derive(Clone, Copy, Default)]
pub(super) enum ProfessionConfig {
    #[default]
    Standard,
    Authored(&'static str),
    AllInRange,
}

// The actor list only grows, and an actor's kit type never changes after it is added, so each tick checks just
// the new actors, at this listener's turn within the frame.
fn on_kit_tick<T: 'static>(hooks: &mut Hooks, tick: impl Fn(&mut Battle, f64, &[usize]) + 'static) {
    on_matching_kit_tick(hooks, |a| a.unit_config::<T>().is_some(), tick);
}

fn on_matching_kit_tick(
    hooks: &mut Hooks,
    has_kit: impl Fn(&Actor) -> bool + 'static,
    tick: impl Fn(&mut Battle, f64, &[usize]) + 'static,
) {
    on_matching_tick(hooks, 0, has_kit, tick);
}

/// Match only immutable kit identity. Keep every owner's slot in encounter order,
/// including retired units whose aura may still need cleanup. Each listener sees
/// additions up to its own turn, just like a loop over 0..battle.actors().len().
fn on_matching_tick(
    hooks: &mut Hooks,
    priority: i32,
    has_kit: impl Fn(&Actor) -> bool + 'static,
    tick: impl Fn(&mut Battle, f64, &[usize]) + 'static,
) {
    let checked = std::cell::Cell::new(0);
    let slots = std::cell::RefCell::new(Vec::new());
    hooks.on_tick.on(priority, false, move |battle, now| {
        let actors = battle.actors();
        let start = checked.replace(actors.len());
        if start != actors.len() {
            slots
                .borrow_mut()
                .extend((start..actors.len()).filter(|&i| has_kit(&actors[i])));
        }
        let slots = slots.borrow();
        if !slots.is_empty() {
            tick(battle, now, &slots);
        }
    });
}

// Near-equal distances are decided by spawn order.
fn nearest_by_distance(candidates: impl IntoIterator<Item = (usize, f64)>) -> Option<usize> {
    let mut best = None;
    let mut distance = f64::INFINITY;
    for (target, d) in candidates {
        if d < distance - 1e-9 || ((d - distance).abs() <= 1e-9 && best.is_some_and(|i| target < i))
        {
            best = Some(target);
            distance = d;
        }
    }
    best
}

#[cfg(test)]
mod selection_tests {
    use super::nearest_by_distance;

    #[test]
    fn closest_colliders_use_spawn_order_within_tolerance() {
        assert_eq!(nearest_by_distance([(3, 1.), (5, 1. - 1e-12)]), Some(3));
        assert_eq!(nearest_by_distance([(5, 1.), (3, 1. + 1e-12)]), Some(3));
        assert_eq!(nearest_by_distance([(3, 1.), (5, 1. - 1e-8)]), Some(5));
    }
}

macro_rules! register_kits {
    ($($module:ident => $key:literal $( : $install:ident )?
        $(, profession $config:expr)? $(, character $character:literal => $character_config:expr)?;)+) => {

        pub fn install(hooks: &mut Hooks) {
            $($(if hooks.may_use_kit($key, $module::SKILLS) {
                $module::$install(hooks);
            })?)*
        }

        pub(super) fn profession_config(kit: &str, character: &str) -> ProfessionConfig {
            match character {
                $($($character => $character_config,)?)+
                _ => match kit {
                    $($($key => $config,)?)+
                    _ => ProfessionConfig::default(),
                },
            }
        }

        pub(super) fn kit(key: &str) -> Option<(&'static [&'static str], Configure)> {
            match key {
                $($key => Some(($module::SKILLS, $module::configure)),)+
                _ => None,
            }
        }
    };
}

// Shared helpers of the kits.
mod group_tag;
mod tier1;
mod tier3;
mod tier5;
pub(super) use leto::is_student;

include!(concat!(env!("OUT_DIR"), "/kits.rs"));

// Queue sources per recipient. Only the active effect advances its trigger timer.
#[derive(Debug, Clone, Copy)]
struct SpAura {
    key: &'static str,
    interval: f64,
    grant: simcore_engine::engine::Grant,
    accepts: fn(&Actor) -> bool,
}

fn install_sp_aura(b: &mut Battle, source: usize, aura: SpAura) {
    use simcore_engine::engine::{SpGainOptions, SpSource};

    b.actor_mut(source).content_mut().insert(aura);
    let hooks = b.hooks_mut();
    hooks.on_deploy.on_owned(source, 0, false, |b, born, _| {
        let source = b.hook_owner().unwrap();
        if !b.actors()[source].alive {
            return;
        }
        let SpAura { key, interval, grant, accepts } = *b.actors()[source].content().get::<SpAura>().unwrap();
        let range = if source == born { 0..b.actors().len() } else { born..born + 1 };
        for j in range {
            let target = &b.actors()[j];
            if !target.alive || target.is_enemy() || target.is_device() || !accepts(target) {
                continue;
            }
            let clock = Cadence::delayed(interval).ticker(grant.value, |b, j, buff| {
                b.gain_skill_points(j, buff.ticker.unwrap().data, SpSource::Talent, SpGainOptions::default());
            });
            b.apply_strongest_ticking(j, key, f64::INFINITY, grant, Value::Null, Some(source), Some(clock));
        }
    });
    hooks.on_death.on_owned(source, 0, false, |b, i| {
        if b.hook_owner() == Some(i) {
            let key = b.actors()[i].content().get::<SpAura>().unwrap().key;
            for j in 0..b.actors().len() {
                b.withdraw_strongest(j, key, i);
            }
        }
    });
}

fn allies_for(b: &Battle, by: usize) -> Vec<usize> {
    b.actors()
        .iter()
        .enumerate()
        .filter(|&(i, a)| {
            a.alive && !a.is_enemy() && !a.is_device() && (i == by || !a.is_isolated())
        })
        .map(|(i, _)| i)
        .collect()
}

/// The target priority and target count of the unit's attack now, as the engine's StrikeProfile takes them (the active
/// skill's, else the profile's): what an on_select_attack_targets hook (which gets no profile) works with.
fn strike_targeting(b: &Battle, i: usize) -> (Option<TargetPriority>, usize) {
    let a = &b.actors()[i];
    let Some(u) = a.unit_content() else {
        return (None, 1);
    };
    let sk = u.skill.as_ref().filter(|_| a.active);
    (
        sk.and_then(|s| s.target_priority).or(u.profile.priority),
        sk.and_then(|s| s.max_targets)
            .unwrap_or(u.profile.max_targets),
    )
}
// The enemies in range and those the unit blocks, then enemy-camp summons such as 白铁's 铁钳号·原型机.
fn acquire_candidates(b: &Battle, i: usize, priority: Option<TargetPriority>) -> Vec<usize> {
    let mut all = b.attack_candidates(i, priority);
    all.extend(b.ally_targets_in_keys(i, b.actors()[i].range_keys()));
    all
}

pub(super) fn load(unit: &mut UnitContent, d: &Value) -> Result<SkillContent, String> {
    let raw = &d["skill"];
    if raw.is_null() {
        return Err(format!("unit authored passive kit {}", unit.id));
    }
    let mut skill = skill_definition(raw)?;
    let Some((_, configure)) = kit(d["kitKey"].as_str().unwrap())
        .filter(|(skills, _)| skills.contains(&skill.id.as_str()))
    else {
        return Err(format!("unit authored kit {} skill {}", unit.id, skill.id));
    };
    skill.kind = SkillKind::Duration;
    configure(unit, d, &mut skill)?;
    Ok(skill)
}

fn skill_index(skills: &[&str], id: &str) -> Option<usize> {
    skills.iter().position(|&skill| skill == id)
}

fn summon_owner_config<T: 'static>(
    battle: &simcore_engine::engine::Battle,
    summon: usize,
) -> Option<(usize, &T)> {
    let owner = battle.actors().get(summon)?.summon_owner()?;
    Some((owner, battle.actors().get(owner)?.unit_config::<T>()?))
}

// Every relative offset possible on the stage grid.
fn whole_field_grid() -> Range {
    use simcore_engine::engine::stage::{COLS, ROWS};
    (1 - ROWS..ROWS)
        .flat_map(|r| (1 - COLS..COLS).map(move |c| [r, c]))
        .collect()
}

fn attack_bonus(skill: &mut SkillContent, bb: &Value) {
    push_mod(&mut skill.mods, "atkPct", n(bb, "atk", 0.0));
}
