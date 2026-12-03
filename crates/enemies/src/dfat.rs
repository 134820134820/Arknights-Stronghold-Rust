use super::helpers::area_allies;
use super::*;
use simcore_model::combat::Status;
#[derive(Debug, Default)]
struct Attacks(u32);
pub(super) fn read(a: AbilityInput<'_>) -> (f64, f64) {
    let s = a.skill("StunAttack");
    let sp = num(s, "spCost", 0.);
    (
        if sp > 0. { sp + 1. } else { 3. },
        num(&s["bb"], "stun", 4.),
    )
}
pub(super) const HOOKS: Hooks = Hooks {
    requires_child: true,
    after_attack: Some(|b, i, a, locks| {
        if b.actors()[i].flag(Flag::Silence) {
            return;
        }
        let (nth, duration) = *a.config::<(f64, f64)>().unwrap();
        let n = &mut b.actor_mut(i).content_mut().get_or_default::<Attacks>().0;
        *n += 1;
        if *n as f64 % nth != 0. {
            return;
        }
        let e = &b.actors()[i];
        let (x, y) = e.position();
        let targets: Vec<_> = area_allies(b, i, x, y, 1.).collect();
        for j in targets {
            if !locks.iter().any(|&(t, _)| t == j) {
                helpers::hurt(b, Some(i), j, b.actors()[i].attack(), DamageType::Phys);
            }
            if duration > 0. && b.actors()[j].is_alive() {
                b.status(i, j, Status::Stun, duration);
            }
        }
    }),
    death: Some(|b, i, _, _| {
        let (x, y) = b.actors()[i].position();
        b.spawn_child_at(i, x, y, WaveChildSpawn::default());
    }),
    ..Hooks::EMPTY
};
