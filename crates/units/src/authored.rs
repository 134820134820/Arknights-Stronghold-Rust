use super::*;
use simcore_engine::engine::{
    Actor, Battle, HeldClock,
    hooks::{Hooks, ON_CHANGE, Watch},
};

// While the owner cannot attack, its idle funnels can still pick a target once the attack timer is ready.
// Otherwise the owner's own shots assign the target.
fn idle_funnel_target(b: &Battle, unit: usize, autonomous: bool) -> Option<usize> {
    use simcore_engine::engine::Flag;
    let owner = &b.actors()[unit];
    if !autonomous {
        let disabled = owner.flag(Flag::Stun)
            || owner.palsying_until() > b.time()
            || (owner.flag(Flag::Disarm) && !owner.flag(Flag::Invulnerable));
        if !disabled || owner.attack_cooldown() > 1e-9 {
            return None;
        }
    }
    b.attack_candidates(unit, owner.unit_content()?.profile.priority)
        .into_iter()
        .find(|&j| !b.actors()[j].flag(Flag::Sleep))
}

// Only for hosts whose tokens leave the field with them.
fn withdraw_tokens_on_exit(b: &mut Battle, owner: usize) {
    b.hooks_mut().on_death.on_owned(owner, 0, false, |b, i| {
        if b.hook_owner() == Some(i) {
            b.withdraw_owned_devices(i);
        }
    });
}

// Removes only the grants that came from this owner.
fn detach_ally_aura(b: &mut Battle, owner: usize, key: &str) {
    if b.hook_owner() == Some(owner) {
        for j in b.ally_indices().collect::<Vec<_>>() {
            b.withdraw_strongest(j, key, owner);
        }
    }
}

// The projectiles start at +Y and are spaced equally around the target.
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
    SplashRadius(f64),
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

// Allies under 孤立 are left out, except the unit itself.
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

// An ordinary attacker's targets are the enemies in range and those it blocks, then enemy-camp summons such as
// 白铁's 铁钳号·原型机, which come after every enemy. `attack_candidates` alone stops at the enemies, so a kit
// asking "is there anything to shoot" needs both.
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
