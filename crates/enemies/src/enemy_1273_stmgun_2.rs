use super::helpers::hurt;
use super::*;

pub(super) fn read(input: AbilityInput<'_>) -> Value {
    input.skill("Cannon").clone()
}

const CLIP: f64 = 10.;

/// The Cannon cast (its serial) that the immunity lasts for, while it runs.
#[derive(Debug, Clone, Copy)]
struct Cannon(Option<u64>);
const SHOTS: u32 = 10;
const EVERY: f64 = 0.5;
const DAMAGE_DELAY: f64 = 0.2;

pub(super) const HOOKS: Hooks = Hooks {
    // While casting Cannon, a 10 s animation, it is immune to stun, silence, levitation, freeze, pushes and pulls.
    spawn: Some(|battle, enemy, _| {
        install_status_rejection(battle, enemy, 100, |actor, status| {
            matches!(status, Status::Stun | Status::Freeze | Status::Levitate | Status::Silence)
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
            .max_by(|(j, a), (k, b)| a.max_hp().total_cmp(&b.max_hp()).then_with(|| k.cmp(j)))?;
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
        for step in 1..=SHOTS {
            battle.after_effect(f64::from(step) * EVERY, false, move |battle| {
                if !battle.actors()[i].is_alive() {
                    return;
                }
                let mut best = None;
                let mut ratio = f64::NEG_INFINITY;
                for j in 0..battle.actors().len() {
                    let (y, x) = battle.actors()[j].tile();
                    if (y - r).abs().max((x - c).abs()) <= 1 && battle.enemy_area_selectable(i, j) {
                        let hp = battle.actor_mut(j).effective_hp_ratio();
                        if hp > ratio {
                            best = Some(j);
                            ratio = hp;
                        }
                    }
                }
                // A shell deals its magic damage 0.2 s after it hits, at the gunner's attack of that moment.
                if let Some(j) = best {
                    battle.after_effect(DAMAGE_DELAY, false, move |battle| {
                        if battle.actors()[i].is_alive() && battle.actors()[j].is_alive() {
                            let amount = battle.actors()[i].attack() * scale;
                            hurt(battle, Some(i), j, amount, DamageType::Arts);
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
