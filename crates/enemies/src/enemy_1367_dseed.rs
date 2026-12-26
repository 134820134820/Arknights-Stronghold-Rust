use super::*;

#[derive(Debug, Default)]
struct Elapsed(f64);

pub(super) fn read(input: AbilityInput<'_>) -> f64 {
    input.talent_or("Passive.hp_ratio", 0.)
}

pub(super) const HOOKS: Hooks = Hooks {
    supports_child: true,
    spawn: Some(|battle, i, _| {
        let actor = battle.actor_mut(i);
        let mut buff = Buff::new("ab:dseed", Value::Null);
        buff.persist = true;
        buff.flags = json!({
            "selfBound": true, "noMove": true, "unblockable": true, "noDisplace": true
        });
        actor.put(buff);
    }),
    attack_profile: Some(|_, _| EnemyAttackProfile {
        suppress: true,
        ..Default::default()
    }),
    tick_hidden: true,
    tick: Some(|battle, i, ability| {
        let dt = battle.dt();
        let ratio = *ability.config::<f64>().unwrap();
        let actor = battle.actor_mut(i);
        let elapsed = &mut actor.content_mut().get_or_default::<Elapsed>().0;
        *elapsed += dt;
        if *elapsed >= 1. - 1e-9 {
            *elapsed -= 1.;
            let loss = actor.effective_max_hp() * ratio;
            battle.apply_skipped_loss(i, loss, None, &[]);
        }
    }),
    ..Hooks::EMPTY
};
