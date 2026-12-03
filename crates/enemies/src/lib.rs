use serde_json::{Value, json};
use simcore_engine::engine::{
    Actor, AttackPath, Battle, Buff, DT, DamageEvent, DeathReason, EnemyAttackProfile, Flag,
    WaveChildSpawn, WaveRegistry, WaveTimer,
};
use simcore_model::{
    json::num,
    wave_content::{EnemyAbility, finite_or},
};

use simcore_model::combat::{DamageType, Status};
type BattleHook = fn(&mut Battle, usize, &EnemyAbility);
type WaveDeath = fn(&mut Battle, usize, &EnemyAbility, Option<usize>);
type ActorHook = fn(&mut Actor, &EnemyAbility);
type DamageHook = fn(&mut Battle, usize, usize, &EnemyAbility);
type AfterAttack = fn(&mut Battle, usize, &EnemyAbility, &[(usize, u32)]);
type HitEvent = fn(&mut Battle, usize, usize, &EnemyAbility, &mut DamageEvent);

struct Hooks {
    incoming:
        Option<fn(&mut Battle, usize, &EnemyAbility, &mut simcore_engine::engine::DamageEvent)>,
    spawn: Option<BattleHook>,
    tick: Option<BattleHook>,
    tick_hidden: bool,
    before_tick: Option<ActorHook>,
    death: Option<WaveDeath>,
    companion_death: Option<simcore_engine::engine::CompanionDeath>,
    blocked: Option<DamageHook>,
    status_applied: Option<fn(&mut Battle, usize, &EnemyAbility, Status)>,
    before_attack: Option<BattleHook>,
    prepare_strike: Option<
        fn(
            &mut Battle,
            usize,
            &EnemyAbility,
            &mut Vec<usize>,
            &mut simcore_engine::engine::hooks::StrikeProfile,
        ),
    >,
    attack_turn: Option<fn(&mut Battle, usize, &EnemyAbility, bool) -> Option<f64>>,
    dealt: Option<fn(&mut Battle, usize, usize, &EnemyAbility, &DamageEvent, f64)>,
    taken: Option<fn(&mut Battle, usize, &EnemyAbility, &DamageEvent, f64)>,
    attack_profile: Option<fn(&Actor, &EnemyAbility) -> EnemyAttackProfile>,
    after_attack: Option<AfterAttack>,
    buff_tick: Option<fn(&mut Battle, usize, &EnemyAbility, &str)>,
    buff_expired: Option<fn(&mut Battle, usize, &EnemyAbility, &str)>,
    hit_out: Option<HitEvent>,
    prevent_death: Option<fn(&mut Battle, usize, &EnemyAbility) -> bool>,
    requires_child: bool,
    supports_child: bool,
}

impl Hooks {
    const EMPTY: Self = Self {
        incoming: None,
        spawn: None,
        tick: None,
        tick_hidden: false,
        before_tick: None,
        death: None,
        companion_death: None,
        blocked: None,
        status_applied: None,
        before_attack: None,
        prepare_strike: None,
        attack_turn: None,
        dealt: None,
        taken: None,
        attack_profile: None,
        after_attack: None,
        buff_tick: None,
        buff_expired: None,
        hit_out: None,
        prevent_death: None,
        requires_child: false,
        supports_child: false,
    };
}

#[derive(Debug)]
struct StatusRejection(fn(&Actor, Status) -> bool);

fn install_status_rejection(
    battle: &mut Battle,
    enemy: usize,
    priority: i32,
    reject: fn(&Actor, Status) -> bool,
) {
    battle
        .actor_mut(enemy)
        .content_mut()
        .insert(StatusRejection(reject));
    battle.hooks_mut().on_before_status.on_owned(
        enemy,
        priority,
        false,
        |battle, _, target, event| {
            if battle.hook_owner() == Some(target) {
                let actor = &battle.actors()[target];
                if let Some(rejection) = actor.content().get::<StatusRejection>() {
                    event.cancel |= (rejection.0)(actor, event.status);
                }
            }
        },
    );
}

struct AbilityInput<'a> {
    key: &'a str,
    record: &'a Value,
    overrides: &'a Value,
}

impl AbilityInput<'_> {
    fn skill(&self, key: &str) -> &Value {
        match self.overrides["skills"]
            .as_array()
            .or_else(|| self.record["skills"].as_array())
        {
            Some(skills) => skills
                .iter()
                .rev()
                .find(|s| s["prefabKey"] == key)
                .unwrap_or(&Value::Null),
            None => &self.record["skill"],
        }
    }
    fn talent(&self, key: &str) -> Option<f64> {
        simcore_model::json::number(
            self.overrides["talents"]["bb"]
                .get(key)
                .unwrap_or(&self.record["talent"][key]),
        )
    }

    fn talent_or(&self, key: &str, fallback: f64) -> f64 {
        self.talent(key).unwrap_or(fallback)
    }
}

struct Registration {
    kind: &'static str,
    read: fn(AbilityInput<'_>, usize) -> EnemyAbility,
    hooks: Hooks,
}

macro_rules! register_abilities {
    ($($module:ident => $kind:literal;)+) => {
        const ABILITIES: &[Registration] = &[
            $(Registration {
                kind: $kind,
                read: |input, slot| EnemyAbility::new(slot, $module::read(input)),
                hooks: $module::HOOKS,
            },)+
        ];
    };
}

mod helpers;

include!(concat!(env!("OUT_DIR"), "/abilities.rs"));

fn read_ability(
    key: &str,
    record: &Value,
    overrides: &Value,
    _spawn: &Value,
) -> Option<EnemyAbility> {
    let kind = record["kind"].as_str()?;
    let (slot, registration) = ABILITIES.iter().enumerate().find(|(_, a)| a.kind == kind)?;
    Some((registration.read)(
        AbilityInput {
            key,
            record,
            overrides,
        },
        slot,
    ))
}

fn hooks(ability: &EnemyAbility) -> &'static Hooks {
    &ABILITIES[ability.slot()].hooks
}

pub const REGISTRY: WaveRegistry = WaveRegistry {
    read_ability,
    incoming: |b, i, a, d| {
        if let Some(f) = hooks(a).incoming {
            f(b, i, a, d);
        }
    },
    spawn: |battle, i, ability| {
        if let Some(run) = hooks(ability).spawn {
            run(battle, i, ability);
        }
    },
    tick: |b, i, ability| {
        if let Some(run) = hooks(ability).tick
            && (!b.actors()[i].is_hidden() || hooks(ability).tick_hidden)
        {
            run(b, i, ability);
        }
    },
    before_tick: |a, ability| {
        if let Some(run) = hooks(ability).before_tick {
            run(a, ability);
        }
    },
    companion_death: |a| hooks(a).companion_death,
    death: |b, i, ability, killer| {
        if let Some(run) = hooks(ability).death {
            run(b, i, ability, killer);
        }
    },
    taken: |b, i, ability, event, amount| {
        if let Some(run) = hooks(ability).taken {
            run(b, i, ability, event, amount);
        }
    },
    dealt: |b, i, j, ability, event, amount| {
        if let Some(run) = hooks(ability).dealt {
            run(b, i, j, ability, event, amount);
        }
    },
    attack_profile: |a, ability| {
        hooks(ability)
            .attack_profile
            .map_or_else(EnemyAttackProfile::default, |run| run(a, ability))
    },
    status_applied: |battle, i, ability, status| {
        if let Some(run) = hooks(ability).status_applied {
            run(battle, i, ability, status);
        }
    },
    blocked: |b, i, blocker, a| {
        if let Some(run) = hooks(a).blocked {
            run(b, i, blocker, a)
        }
    },
    attack_turn: |b, i, a, own| hooks(a).attack_turn.and_then(|run| run(b, i, a, own)),
    before_attack: |b, i, ability, targets, profile| {
        if let Some(run) = hooks(ability).prepare_strike {
            run(b, i, ability, targets, profile);
        }
        if let Some(run) = hooks(ability).before_attack {
            run(b, i, ability);
        }
    },
    after_attack: |b, i, ability, target| {
        hooks(ability)
            .after_attack
            .map_or((), |run| run(b, i, ability, target))
    },
    has_buff_callbacks: |a| hooks(a).buff_tick.is_some() || hooks(a).buff_expired.is_some(),
    buff_tick: |b, i, a, key| {
        if let Some(f) = hooks(a).buff_tick {
            f(b, i, a, key);
        }
    },
    buff_expired: |b, i, a, key| {
        if let Some(f) = hooks(a).buff_expired {
            f(b, i, a, key);
        }
    },
    hit_out: |b, i, j, ability, event| {
        if let Some(run) = hooks(ability).hit_out {
            run(b, i, j, ability, event);
        }
    },
    prevent_death: |b, i, ability| {
        hooks(ability)
            .prevent_death
            .is_some_and(|run| run(b, i, ability))
    },
    requires_child: |ability| hooks(ability).requires_child,
    supports_child: |ability| hooks(ability).supports_child,
};

#[derive(Debug, Default)]
struct PulseElapsed(f64);

fn half_second_pulse(source: &mut Actor) -> bool {
    let elapsed = &mut source.content_mut().get_or_default::<PulseElapsed>().0;
    *elapsed += DT;
    if *elapsed < 0.5 - 1e-9 {
        return false;
    }
    *elapsed -= 0.5;
    true
}

fn start_rebirth(
    battle: &mut Battle,
    i: usize,
    duration: f64,
    ticker: Option<simcore_engine::engine::BuffTicker>,
) {
    battle.actor_mut(i).clear_unbalance();
    battle.cleanse_enemy_rebirth(i);
    let actor = battle.actor_mut(i);
    actor.set_enemy_hp(1.);
    if duration > 0. {
        let mut buff = Buff::new("ab:reborn", Value::Null);
        buff.left = duration;
        buff.ticker = ticker;
        buff.persist = true;
        buff.flags = json!({
            "invulnerable": true, "untargetable": true, "unblockable": true,
            "noMove": true, "stun": true
        });
        actor.put(buff);
    }
}

#[derive(Debug)]
struct SkillCooldown(f64);
fn tick_cooldown(a: &mut Actor, initial: f64) -> bool {
    if a.content().get::<SkillCooldown>().is_none() {
        a.content_mut().insert(SkillCooldown(initial));
    }
    let left = &mut a.content_mut().get_mut::<SkillCooldown>().unwrap().0;
    *left -= DT;
    *left <= 1e-9
}

#[derive(Debug, Default)]
struct PreviousPosition(Option<(f64, f64, bool)>);

fn displaced(actor: &mut Actor) -> Option<(f64, f64, f64)> {
    let (x, y) = actor.position();
    let hidden = actor.is_hidden();
    let (px, py, was_hidden) = actor
        .content_mut()
        .get_or_default::<PreviousPosition>()
        .0
        .replace((x, y, hidden))?;
    let (dx, dy) = (x - px, y - py);
    let distance = simcore_model::math::hypot(dx, dy);
    (!hidden && !was_hidden && distance - (actor.movement_speed() * 0.5 * DT * 1.5 + 0.001) > 0.05)
        .then_some((dx, dy, distance))
}

mod pollution;
#[cfg(test)]
mod tests;
