use super::*;
pub(super) fn read(input: AbilityInput<'_>) -> f64 {
    input.talent_or("speed.move_speed", 0.)
}
#[derive(Default, Debug)]
struct DroppedEgg(bool);
pub(super) const HOOKS: Hooks = Hooks {
    attack_profile: Some(|a, _| EnemyAttackProfile {
        no_air_targets: true,
        suppress: a.content().get::<DroppedEgg>().is_some_and(|d| d.0),
        ..Default::default()
    }),
    tick_hidden: true,
    tick: Some(|b, i, ability| {
        let a = b.actor_mut(i);
        if displaced(a).is_none() || a.content().get::<DroppedEgg>().is_some() {
            return;
        }
        a.content_mut().insert(DroppedEgg(true));
        let mut buff = Buff::new(
            "ab:noEgg",
            // enemy_xdpeng_t[speed]: MOVE_SPEED FINAL_SCALER from speed.move_speed 2 (x2, ProcessFinalScaler).
            json!({"moveMul": helpers::final_scaler(*ability.config::<f64>().unwrap())}),
        );
        buff.persist = true;
        buff.flags = json!({"unblockable":true});
        a.put(buff);
    }),
    ..Hooks::EMPTY
};
