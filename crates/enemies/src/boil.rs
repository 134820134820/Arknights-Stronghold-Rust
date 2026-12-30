// 鼎沸: periodic Arts and Burn damage.
use super::*;
use simcore_model::combat::Status;
#[derive(Debug, Default)]
struct Elapsed(Beat);
pub(super) fn read(a: AbilityInput<'_>) -> (f64, f64, f64) {
    let r = num(
        &a.overrides["stats"],
        "rawRangeRadius",
        num(a.record, "rawRange", 1.6),
    );
    (
        if r == 0. { 1.6 } else { r },
        a.talent_or("aoe.atk_scale", 1.),
        a.talent_or("aoe.ep_damage_ratio", 0.),
    )
}
pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|b, i, _| {
        // 鼎沸 is immune to sluggish.
        install_status_rejection(b, i, 50, |_, status| status == Status::Sluggish);
    }),
    tick_hidden: true,
    tick: Some(|b, i, a| {
        let dt = b.dt();
        let &(r, scale, ratio) = a.config::<(f64, f64, f64)>().unwrap();
        let e = b.actor_mut(i);
        let mut iv = e.enemy_definition().unwrap().bat;
        if iv == 0. {
            iv = 1.;
        }
        let elapsed = &mut e.content_mut().get_or_default::<Elapsed>().0;
        if !elapsed.advance(dt, Cadence::delayed(iv)) {
            return;
        }
        if e.is_born() {
            return;
        }
        let (x, y) = e.position();
        let ts: Vec<_> = (0..b.actors().len())
            .filter(|&j| {
                b.enemy_area_selectable(i, j)
                    && !b.actors()[j].is_flying()
                    && b.actors()[j].overlaps_circle(x, y, r)
            })
            .collect();
        for j in ts {
            helpers::hurt(
                b,
                Some(i),
                j,
                b.actors()[i].attack() * scale,
                DamageType::Arts,
                DamagePath::NotApplicable,
                AttackType::Buff,
            );
            flame_vine::burn(b, i, j, b.actors()[i].attack() * ratio);
        }
    }),
    ..Hooks::EMPTY
};
