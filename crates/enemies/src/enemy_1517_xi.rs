// Shield burst: a 15 s channel that needs an operator in range, ignores silence and restarts the main attack's
// interval when it ends. The burst comes 0.3 s before the end. Three shield layers absorb physical and Arts
// damage in turn, each up to its own amount; true damage passes through. Breaking the last layer ends the cast
// without a burst. Xi is always immune to stun, sleep, freeze and levitation, and to pushes and pulls while
// casting. Its rebirth ends a cast in progress.
//
// Marks: the first time each form can act with an operator on the field, it casts a mark. The mark has no
// effect of its own (the cross attack picks its own targets), but the cast takes that attack's place and
// restarts the main attack's full interval.
use super::channel::{casting, interrupt_skill_cast};
use super::helpers::{area_allies, hurt};
use super::*;
use simcore_engine::engine::BuffInjury;
use simcore_model::math::hypot;

const CROSS: usize = 2;
/// Length of the cross attack's animation in seconds.
const CROSS_CLIP: f64 = 40. / 30.;
/// The burst comes this long before the channel ends.
const BURST_BEFORE_END: f64 = 20. / 30. - 11. / 30.;
/// The shield layers in the order they take damage; the last one's break interrupts the cast.
const SHIELDS: [&str; 3] = ["ab:xiShield:a", "ab:xiShield:b", "ab:xiShield:c"];
const UNBALANCE_IMMUNE: &str = "ab:xiUnbalanceImmune";
/// CrossAttackMark and CrossAttackMarkReborn, the Default and Reborn forms' marks.
const MARKS: [&str; 2] = ["CrossAttackMark", "CrossAttackMarkReborn"];

#[derive(Clone, Debug)]
pub(super) struct Params {
    skills: [Value; 3],
    rebirth: f64,
    invincible: f64,
    attack: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        skills: ["ShieldBurst", "ShieldBurstReborn", "CrossAttack"]
            .map(|key| input.skill(key).clone()),
        rebirth: input.talent_or("reborn.duration", 0.),
        invincible: input.talent_or("reborn.invincible", 0.),
        attack: input.talent_or("reborn.atk", 0.),
    }
}

/// The current form's shield skill: ShieldBurst, then ShieldBurstReborn on the same slot, which the rebirth restarts
/// at ShieldBurstReborn's own initCooldown, as a fresh slot of that skill would hold.
const SHIELD: &str = "ShieldBurst";

/// xi's skill timers: CrossAttack's here, the current form's shield on the SHIELD slot (tick_skill).
#[derive(Debug)]
struct Xi {
    cross_left: f64,
    reborn: bool,
    form2: bool,
    /// The shield cast in progress, while its shields stand.
    shield_cast: Option<u64>,
    /// Whether each form has cast its mark; each does so only once.
    marked: [bool; 2],
}

fn finish(actor: &mut Actor, p: &Params) {
    let state = actor.content_mut().get_mut::<Xi>().unwrap();
    state.form2 = true;
    state.cross_left = num(&p.skills[CROSS], "initCooldown", 0.);
    set_skill_timer(actor, SHIELD, num(&p.skills[1], "initCooldown", 0.));
    let mut buff = Buff::new("ab:xiReborn", json!({"atkPct": p.attack, "maxTargets": 1}));
    buff.persist = true;
    actor.put(buff);
    actor.finish_enemy_rebirth(1.);
    if p.invincible > 0. {
        let mut buff = Buff::new("ab:reborn:inv", Value::Null);
        buff.flags = json!({"invulnerable": true, "untargetable": true});
        buff.left = p.invincible;
        actor.put(buff);
    }
}

/// The shields go when their cast ends.
fn drop_shields(actor: &mut Actor) {
    for key in SHIELDS {
        actor.remove(key);
    }
    actor.remove(UNBALANCE_IMMUNE);
    actor.content_mut().get_mut::<Xi>().unwrap().shield_cast = None;
}

fn skill_bb(skill: &Value, key: &str) -> f64 {
    skill["bb"][key].as_f64().unwrap_or_else(|| panic!("xi {} has no value {key}", skill["prefabKey"]))
}

/// ShieldBurst(Reborn) begins: the shields stand for the cast and the burst comes 0.3 s before its end.
fn shield_burst(battle: &mut Battle, i: usize, skill: &Value) -> f64 {
    let actor = battle.actor_mut(i);
    let cast = Cast::Specified(skill_bb(skill, "duration")).seconds(actor);
    begin_skill(actor, SHIELD, num(skill, "cooldown", 0.), cast);
    reset_main_attack_at_cast_end(actor, SHIELD, true);
    let serial = cast_serial(actor, SHIELD);
    let layer = skill_bb(skill, "dynamic");
    for (n, key) in SHIELDS.into_iter().enumerate() {
        let mut shield = Buff::new(key, Value::Null);
        shield.persist = true;
        shield.set_absorption(layer);
        shield.injury = BuffInjury { shield_types: Some(&[DamageType::Phys, DamageType::Arts]), ..BuffInjury::default() };
        if n == SHIELDS.len() - 1 {
            shield.on_injury_remove = Some(|battle, i, _| {
                if battle.actors()[i].content().get::<Xi>().is_some_and(|x| x.shield_cast.is_some()) {
                    interrupt_skill_cast(battle.actor_mut(i), SHIELD);
                    drop_shields(battle.actor_mut(i));
                }
            });
        }
        actor.put(shield);
    }
    let mut immune = Buff::new(UNBALANCE_IMMUNE, Value::Null);
    immune.persist = true;
    immune.flags = json!({"noDisplace": true});
    actor.put(immune);
    actor.content_mut().get_mut::<Xi>().unwrap().shield_cast = Some(serial);
    let radius = num(&skill["bb"], "range_radius", 0.);
    let scale = num(&skill["bb"], "atk_scale", 0.);
    on_skill_event(battle, i, SHIELD, cast - BURST_BEFORE_END, move |battle| {
        let (x, y) = battle.actors()[i].position();
        let targets: Vec<_> = area_allies(battle, i, x, y, radius).collect();
        for j in targets {
            let amount = battle.actors()[i].attack() * scale;
            hurt(battle, Some(i), j, amount, DamageType::Arts, DamagePath::Melee, AttackType::Splash);
        }
    });
    cast
}

fn cross(battle: &mut Battle, i: usize, center: usize, scale: f64) {
    let (r, c) = battle.actors()[center].tile();
    let targets: Vec<_> = (0..battle.actors().len())
        .filter(|&j| {
            let (y, x) = battle.actors()[j].tile();
            battle.enemy_area_selectable(i, j)
                && (y == r || x == c)
                && (y - r).abs() + (x - c).abs() <= 2
        })
        .collect();
    for j in targets {
        let amount = battle.actors()[i].attack() * scale;
        hurt(battle, Some(i), j, amount, DamageType::Arts, DamagePath::Ranged, AttackType::Splash);
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, ability| {
        let p = ability.config::<Params>().unwrap();
        let actor = battle.actor_mut(i);
        actor.content_mut().insert(Xi {
            cross_left: num(&p.skills[CROSS], "initCooldown", 0.),
            reborn: false,
            form2: false,
            shield_cast: None,
            marked: [false; 2],
        });
        set_skill_timer(actor, SHIELD, num(&p.skills[0], "initCooldown", 0.));
    }),
    prevent_death: Some(|battle, i, ability| {
        let state = battle.actor_mut(i).content_mut().get_mut::<Xi>().unwrap();
        if state.reborn {
            return false;
        }
        state.reborn = true;
        let p = ability.config::<Params>().unwrap();
        drop_shields(battle.actor_mut(i));
        start_rebirth(battle, i, p.rebirth, None);
        if p.rebirth <= 0. {
            finish(battle.actor_mut(i), p);
        }
        true
    }),
    buff_expired: Some(|battle, i, ability, key| {
        let actor = &battle.actors()[i];
        if !actor.is_alive() {
            return;
        }
        let p = ability.config::<Params>().unwrap();
        if key == "ab:reborn" {
            finish(battle.actor_mut(i), p);
        }
    }),
    tick_hidden: true,
    tick: Some(|battle, i, _| {
        let dt = battle.dt();
        let actor = battle.actor_mut(i);
        actor.content_mut().get_mut::<Xi>().unwrap().cross_left -= dt;
        tick_skill(actor, SHIELD, 0.);
        if actor.content().get::<Xi>().unwrap().shield_cast.is_some_and(|serial| !casting(actor, SHIELD, serial)) {
            drop_shields(actor);
        }
    }),
    // Every skill looks for its own targets: none needs the attack's target.
    attack_turn: Some(|battle, i, ability, _| {
        let actor = &battle.actors()[i];
        if !actor.can_cast_enemy_skill(battle.time(), false) {
            return None;
        }
        let state = actor.content().get::<Xi>().unwrap();
        let form2 = state.form2;
        let shield = usize::from(form2);
        let p = ability.config::<Params>().unwrap();
        let (x, y) = actor.position();
        let mut targets: Vec<_> = (0..battle.actors().len())
            .filter(|&j| battle.enemy_can_target(i, j, true))
            .collect();
        let now = battle.time();
        // The mark (priority 1) comes before the other skills (priority 0), once a form, instantly.
        if !state.marked[shield] && !targets.is_empty() && can_cast_skill(actor, now, MARKS[shield]) {
            let actor = battle.actor_mut(i);
            actor.content_mut().get_mut::<Xi>().unwrap().marked[shield] = true;
            reset_main_attack_at_cast_end(actor, SHIELD, true);
            return Some(0.);
        }
        let ready = |slot: usize| {
            let left = if slot == CROSS {
                state.cross_left
            } else {
                skill_timer(actor, SHIELD).unwrap_or(0.)
            };
            !p.skills[slot].is_null()
                && left <= 1e-9
                && can_cast_skill(actor, now, p.skills[slot]["prefabKey"].as_str().unwrap_or_default())
        };
        // The shield skill needs an operator within its own `range_radius`.
        let shield_trigger = || {
            !battle.enemy_skill_targets(i, skill_select_radius(&p.skills[shield], actor, 1., false)).is_empty()
        };
        let slot = match (ready(shield) && shield_trigger(), !targets.is_empty() && ready(CROSS)) {
            (false, false) => return None,
            (true, false) => shield,
            (false, true) => CROSS,
            (true, true) => {
                let a = num(&p.skills[shield], "priority", 0.);
                let b = num(&p.skills[CROSS], "priority", 0.);
                if a > b || (a == b && battle.rng_draw() < 0.5) {
                    shield
                } else {
                    CROSS
                }
            }
        };
        let skill = &p.skills[slot];
        if slot != CROSS {
            return Some(shield_burst(battle, i, skill));
        }
        let clip = CROSS_CLIP;
        let bb = &skill["bb"];
        let actor = battle.actor_mut(i);
        actor.content_mut().get_mut::<Xi>().unwrap().cross_left = (num(skill, "cooldown", 0.) + clip).max(CLIP_FRAME);
        targets.sort_by(|&a, &b| {
            let left = &battle.actors()[a];
            let right = &battle.actors()[b];
            let (ax, ay) = left.position();
            let (bx, by) = right.position();
            let (ta, sa) = left.enemy_target_priority();
            let (tb, sb) = right.enemy_target_priority();
            hypot(ax - x, ay - y)
                .total_cmp(&hypot(bx - x, by - y))
                .then_with(|| tb.total_cmp(&ta))
                .then_with(|| sb.cmp(&sa))
        });
        let scale = num(bb, "atk_scale", 1.);
        cross(battle, i, targets[0], scale);
        if form2 && targets.len() > 1 {
            cross(battle, i, *targets.last().unwrap(), scale);
        }
        Some(clip)
    }),
    // A lone target takes both shots.
    prepare_strike: Some(|battle, i, _, targets, profile| {
        if targets.len() == 1 && battle.actors()[i].content().get::<Xi>().is_some_and(|x| x.form2) {
            profile.hits = 2;
        }
    }),
    ..Hooks::EMPTY
};
