use super::*;
pub(super) fn read(a: AbilityInput<'_>) -> (f64, Value) {
    (
        a.talent_or("1.move_speed", 1.),
        a.skill("BlockedBoom")["bb"].clone(),
    )
}
#[derive(Debug)]
struct Spent;
pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|battle, i, a| {
        let e = battle.actor_mut(i);
        let mut f = Buff::new(
            "ab:barrel",
            json!({"moveMul":a.config::<(f64,Value)>().unwrap().0}),
        );
        f.persist = true;
        e.put(f);
    }),
    // Prefab enemy_10044_wintun: M1 (default) has an EmptyAbility _combat (no attack) and the talent
    // wintun_m0_t[switch_mode]: ON_OWNER_BLOCKEE_CHANGED + CheckBlocked -> SwitchMode 1 (M2, not silenceable, no way
    // back). Leaving M1 drops its passive wintun_m0_t[move_speed] (x3) at once, whether or not BlockedBoom then fires.
    blocked: Some(|b, i, _, _| {
        b.actor_mut(i).remove("ab:barrel");
    }),
    hit_out: Some(|b, i, _, ability, event| {
        let actor = &b.actors()[i];
        if event.is_attack
            && !actor.flag(Flag::Silence)
            && actor.content().get::<Spent>().is_none()
            && let Some((_, params)) = ability.config::<(f64, Value)>()
        {
            event.amount *= num(params, "blockee_atk_scale", 1.);
        }
    }),
    after_attack: Some(|b, i, a, _| {
        let e = b.actor_mut(i);
        if e.flag(Flag::Silence) || e.content().get::<Spent>().is_some() {
            return;
        }
        e.content_mut().insert(Spent);
        e.remove("ab:barrel");
        let (x, y) = e.position();
        let s = &a.config::<(f64, Value)>().unwrap().1;
        let mut left = num(s, "fixed_duration", 0.);
        let mut f = Buff::new(
            "ab:barrelZone",
            json!({"aspd":num(s,"attack_speed",0.),"dodgePhys":num(s,"prob",0.)}),
        );
        f.left = 0.6;
        b.every_effect(0.5, false, move |b| {
            for t in b.actors_mut() {
                if t.is_enemy() && t.is_alive() && !t.is_hidden() && t.body_near(x, y, 1.5) {
                    t.put(f.clone());
                }
            }
            left -= 0.5;
            left > 0.
        });
    }),
    ..Hooks::EMPTY
};
