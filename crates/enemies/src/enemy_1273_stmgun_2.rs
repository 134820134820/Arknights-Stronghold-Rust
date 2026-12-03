use super::helpers::hurt;
use super::*;

pub(super) fn read(input: AbilityInput<'_>) -> Value {
    input.skill("Cannon").clone()
}

const CLIP: f64 = 10.;
const SHOTS: u32 = 10;
const EVERY: f64 = 0.5;

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, enemy, _| {
        install_status_rejection(battle, enemy, 100, |actor, status| {
            matches!(status, Status::Stun | Status::Freeze | Status::Cold | Status::Levitate)
                && actor.buffs().iter().any(|buff| buff.key == "ab:cannon")
        });
    }),
    tick_hidden: true,
    tick: Some(|battle, i, ability| {
        let skill = ability.config::<Value>().unwrap();
        tick_cooldown(battle.actor_mut(i), num(skill, "initCooldown", 0.));
    }),
    attack_turn: Some(|battle, i, ability, _| {
        let actor = &battle.actors()[i];
        let skill = ability.config::<Value>().unwrap();
        let left = actor
            .content()
            .get::<SkillCooldown>()
            .map_or(num(skill, "initCooldown", 0.), |cd| cd.0);
        if skill.is_null() || left > 1e-9 || !actor.can_cast_enemy_skill(battle.time(), false) {
            return None;
        }
        let (x, y) = actor.position();
        let radius = actor.enemy_definition()?.range_radius + 0.25;
        let target = battle
            .actors()
            .iter()
            .enumerate()
            .filter(|(j, actor)| {
                battle.enemy_can_target(i, *j, true) && actor.body_near(x, y, radius)
            })
            .max_by(|(j, a), (k, b)| a.max_hp().total_cmp(&b.max_hp()).then_with(|| k.cmp(j)))?;
        let (r, c) = target.1.tile();
        let scale = num(&skill["bb"], "atk_scale", 0.);
        let actor = battle.actor_mut(i);
        actor
            .content_mut()
            .insert(SkillCooldown((num(skill, "cooldown", 0.) + CLIP).max(DT)));
        let mut buff = Buff::new("ab:cannon", Value::Null);
        buff.flags = json!({"noDisplace": true});
        buff.left = f64::from(SHOTS) * EVERY;
        actor.put(buff);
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
                if let Some(j) = best {
                    let amount = battle.actors()[i].attack() * scale;
                    hurt(battle, Some(i), j, amount, DamageType::Arts);
                }
            });
        }
        Some(CLIP)
    }),
    ..Hooks::EMPTY
};
