use super::*;
pub(super) fn read(a: AbilityInput<'_>) -> (f64, f64) {
    (
        a.talent_or("defup.range_radius", 2.5),
        a.talent_or("atkSpeedDown.attack_speed", 0.) * 100.,
    )
}
pub(super) const HOOKS: Hooks = Hooks {
    tick_hidden: true,
    tick: Some(|b, i, a| {
        let e = b.actor_mut(i);
        if e.flag(Flag::Silence) || !half_second_pulse(e) {
            return;
        }
        let (x, y) = e.position();
        let &(r, aspd) = a.config::<(f64, f64)>().unwrap();
        let mut f = Buff::new("ab:frost", json!({"aspd":aspd}));
        f.left = 0.6;
        for u in b.actors_mut() {
            if !u.is_enemy()
                && u.is_alive()
                && !u.is_hidden()
                && !u.is_device()
                && u.body_near(x, y, r)
            {
                u.put(f.clone());
            }
        }
    }),
    ..Hooks::EMPTY
};
