use super::*;

#[derive(Debug, Default)]
struct Seen(Vec<usize>);

pub(super) fn read(input: AbilityInput<'_>) -> (f64, f64) {
    (
        input.talent_or("CriticalHit.damage_scale", 2.),
        input.talent_or("CriticalHit.duration", 5.),
    )
}

pub(super) const HOOKS: Hooks = Hooks {
    hit_out: Some(|battle, i, target, ability, hit| {
        let seen = &mut battle.actor_mut(i).content_mut().get_or_default::<Seen>().0;
        if seen.contains(&target) {
            return;
        }
        seen.push(target);
        let &(scale, duration) = ability.config::<(f64, f64)>().unwrap();
        hit.multiplier *= scale;
        if duration > 0. {
            let mut buff = Buff::new("reg:crit", Value::Null);
            buff.left = duration;
            buff.flags = json!({"healFree": true, "noHeal": true});
            battle.actor_mut(target).put(buff);
        }
    }),
    ..Hooks::EMPTY
};
