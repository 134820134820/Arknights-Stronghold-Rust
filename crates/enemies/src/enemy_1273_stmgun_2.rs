use super::helpers::hurt;
use super::*;

pub(super) fn read(input: AbilityInput<'_>) -> Value {
    input.skill("Cannon").clone()
}

const CLIP: f64 = 10.;

/// The Cannon cast (its serial) that the immunity lasts for, while it runs.
#[derive(Debug, Clone, Copy)]
struct Cannon(Option<u64>);
/// The projectile can hit ten times in six seconds. Each hit deals Arts damage after 0.2 s.
const SHOTS: u32 = 10;
const SEARCHES: u32 = 11;
const EVERY: f64 = 0.5;
const DAMAGE_DELAY: f64 = 0.2;

fn by_hatred(a: &Actor, b: &Actor) -> std::cmp::Ordering {
    let ((taunt, order), (other_taunt, other_order)) = (a.enemy_target_priority(), b.enemy_target_priority());
    taunt.total_cmp(&other_taunt).then(order.cmp(&other_order))
}

pub(super) const HOOKS: Hooks = Hooks {
    // While casting Cannon, a 10 s animation, it is immune to stun, silence, levitation, freeze, pushes and pulls.
    spawn: Some(|battle, enemy, _| {
        install_status_rejection(battle, enemy, 100, |actor, status| {
            use Status::{Freeze, Levitate, Silence, Sleep, Stun};
            matches!(status, Stun | Freeze | Levitate | Silence | Sleep)
                && actor.buffs().iter().any(|buff| buff.key == "ab:cannon")
        });
    }),
    tick_hidden: true,
    tick: Some(|battle, i, ability| {
        let skill = ability.config::<Value>().unwrap();
        let actor = battle.actor_mut(i);
        tick_skill(actor, "Cannon", num(skill, "initCooldown", 0.));
        if let Some(&Cannon(Some(serial))) = actor.content().get::<Cannon>()
            && !cast_running(actor, "Cannon", serial)
        {
            actor.content_mut().insert(Cannon(None));
            actor.remove("ab:cannon");
        }
    }),
    attack_turn: Some(|battle, i, ability, _| {
        let actor = &battle.actors()[i];
        let skill = ability.config::<Value>().unwrap();
        let left = skill_timer(actor, "Cannon").unwrap_or(num(skill, "initCooldown", 0.));
        if skill.is_null() || left > 1e-9 || !can_cast_skill(actor, battle.time(), "Cannon") {
            return None;
        }
        let (x, y) = actor.position();
        let radius = actor.enemy_definition()?.range_radius;
        let target = battle
            .actors()
            .iter()
            .enumerate()
            .filter(|(j, actor)| {
                battle.enemy_can_target(i, *j, true) && actor.overlaps_circle(x, y, radius)
            })
            .max_by(|(_, a), (_, b)| a.max_hp().total_cmp(&b.max_hp()).then_with(|| by_hatred(a, b)))?;
        let (r, c) = target.1.tile();
        let scale = num(&skill["bb"], "atk_scale", 0.);
        let actor = battle.actor_mut(i);
        begin_skill(actor, "Cannon", num(skill, "cooldown", 0.), Cast::Clip(CLIP).seconds(actor));
        let serial = cast_serial(actor, "Cannon");
        actor.content_mut().insert(Cannon(Some(serial)));
        let mut buff = Buff::new("ab:cannon", Value::Null);
        buff.flags = json!({"noDisplace": true});
        buff.persist = true;
        actor.put(buff);
        // The shell leaves 4.033 s into the cast and stays on its tile, striking every 0.5 s after that. Once
        // fired, it
        // remains even if the cast ends early.
        on_skill_event(battle, i, "Cannon", Cast::Clip(CLIP).at(&battle.actors()[i], 121. / 30.), move |battle| {
        let hits = std::rc::Rc::new(std::cell::Cell::new(0));
        for step in 1..=SEARCHES {
            let hits = hits.clone();
            battle.after_effect(f64::from(step) * EVERY, false, move |battle| {
                if hits.get() == SHOTS || !battle.actors()[i].is_alive() {
                    return;
                }
                let mut best: Option<(usize, f64)> = None;
                for j in 0..battle.actors().len() {
                    let (y, x) = battle.actors()[j].tile();
                    if (y - r).abs().max((x - c).abs()) <= 1 && battle.enemy_area_selectable(i, j) {
                        let hp = battle.actor_mut(j).effective_hp_ratio();
                        if best.is_none_or(|(k, ratio)| {
                            hp.total_cmp(&ratio).then_with(|| by_hatred(&battle.actors()[j], &battle.actors()[k])).is_gt()
                        }) {
                            best = Some((j, hp));
                        }
                    }
                }
                if let Some((j, _)) = best {
                    hits.set(hits.get() + 1);
                    battle.after_effect(DAMAGE_DELAY, false, move |battle| {
                        if battle.actors()[i].is_alive() && battle.actors()[j].is_alive() {
                            let amount = battle.actors()[i].attack() * scale;
                            hurt(
                                battle, Some(i), j, amount, DamageType::Arts,
                                DamagePath::NotApplicable,
                                AttackType::Normal,
                            );
                        }
                    });
                }
            });
        }
        });
        Some(CLIP)
    }),
    ..Hooks::EMPTY
};
