// No JS kit (fid3 or upstream dev). 破城者 enemy_10123_uareap, from the real game:
// - skill SkyProjectile: cooldown 10, initCooldown 5, atk_scale 0.7;
// - prefab Skills/SkyProjectile: AbilitySequenceGroup of uareap_s[assign_addition_cnt] (more missiles under a
//   commander's order: no commander in this mode, so none) and MultiRangedAttack: physical, 1 + _additionalTimes 1 = 2
//   missiles _triggerDelta 0.2 s apart, AdvancedSelectorWithExCludeWhenSucceeded (HATRED_DES, ground, a target already
//   shot in this cast is excluded) in a 1-radius CircleRange; silence stops it (_ignoreSilence 0);
// - projectile_enemy_uareap_skill: AttachToTarget, hits on reaching, CircleCollider r 1.1, ground targets, any number.
// - BlockMcreep needs 矿工游击队 (absent here); uareap_t[kill_listener] is not attached by its prefab.
// [ASSUMED]: a missile lands on its target at once (attach) with the ATK at the shot; the second missile needs another
// target in range at its time.
use super::*;

const SELECT_RADIUS: f64 = 1.; // MainMultiRangedAttack/Selector collider.
const BLAST: f64 = 1.1; // projectile collider.
const DELTA: f64 = 0.2; // _triggerDelta.
const SHOTS: usize = 2; // 1 + _additionalTimes.

#[derive(Debug)]
pub(super) struct Params {
    cooldown: f64,
    initial: f64,
    scale: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    let skill = input.skill("SkyProjectile");
    Params {
        cooldown: num(skill, "cooldown", 10.),
        initial: num(skill, "initCooldown", 5.),
        scale: num(&skill["bb"], "atk_scale", 0.7),
    }
}

fn ground_targets(battle: &Battle, source: usize, shot: &[usize]) -> Vec<usize> {
    battle
        .enemy_skill_targets(source, SELECT_RADIUS)
        .into_iter()
        .filter(|&j| !battle.actors()[j].is_flying() && !shot.contains(&j))
        .collect()
}

fn missile(battle: &mut Battle, source: usize, target: usize, scale: f64) {
    let (x, y) = battle.actors()[target].position();
    let amount = battle.actors()[source].attack() * scale;
    let hit: Vec<usize> = helpers::area_allies(battle, Some(source), x, y, BLAST)
        .filter(|&j| !battle.actors()[j].is_flying())
        .collect();
    for j in hit {
        helpers::enemy_hit(
            battle,
            Some(source),
            j,
            amount,
            DamageType::Phys,
            &["skyProjectile"],
        );
    }
}

fn tick(battle: &mut Battle, source: usize, ability: &EnemyAbility) {
    let Some(p) = ability.config::<Params>() else {
        return;
    };
    let now = battle.time();
    let actor = battle.actor_mut(source);
    if !tick_cooldown(actor, p.initial) || !actor.can_cast_enemy_skill(now, true) {
        return;
    }
    if ground_targets(battle, source, &[]).is_empty() {
        return;
    }
    let actor = battle.actor_mut(source);
    actor.content_mut().insert(SkillCooldown(f64::INFINITY));
    // A new cast starts a fresh exclusion list (review: an interrupted cast must not carry its targets over).
    actor.content_mut().insert(Shot::default());
    let mut stand = Buff::new("ab:uareapCast", Value::Null);
    stand.left = CAST;
    stand.flags = json!({"noMove": true});
    actor.put(stand);
    let (scale, cooldown) = (p.scale, p.cooldown);
    battle.after_effect(CAST, false, move |b| {
        b.actor_mut(source)
            .content_mut()
            .insert(SkillCooldown(cooldown.max(DT)));
    });
    for k in 0..SHOTS {
        battle.after_effect(EVENT + DELTA * k as f64, false, move |b| {
            if !b.actors()[source].is_alive()
                || !b.actors()[source].can_cast_enemy_skill(b.time(), true)
            {
                // Interrupted: this cast is over, so its targets no longer count.
                b.actor_mut(source).content_mut().insert(Shot::default());
                return;
            }
            let shot = b.actors()[source]
                .content()
                .get::<Shot>()
                .map_or(vec![], |s| s.0.clone());
            if let Some(&next) = ground_targets(b, source, &shot).first() {
                b.actor_mut(source)
                    .content_mut()
                    .get_or_default::<Shot>()
                    .0
                    .push(next);
                missile(b, source, next, scale);
            }
            if k + 1 == SHOTS {
                b.actor_mut(source)
                    .content_mut()
                    .get_or_default::<Shot>()
                    .0
                    .clear();
            }
        });
    }
}

/// Targets already shot in this cast (AdvancedSelectorWithExCludeWhenSucceeded).
#[derive(Debug, Default)]
struct Shot(Vec<usize>);

/// Clip F_Skill: length and OnAttack time.
const CAST: f64 = 2.233;
const EVENT: f64 = 0.833;

pub(super) const HOOKS: Hooks = Hooks {
    tick: Some(tick),
    ..Hooks::EMPTY
};
