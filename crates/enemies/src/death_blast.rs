use super::*;
use simcore_model::combat::Status;
#[derive(Debug)]
pub(super) struct Ignited;
#[derive(Clone, Debug)]
pub(super) enum Params {
    Snow(enemy_1067_snslime_2::Params),
    Blast { vine: bool, scale: f64 },
}

pub(super) fn read(a: AbilityInput<'_>) -> Params {
    if a.key == "enemy_1067_snslime" {
        // Older battle inputs used death_blast for the base snow slime.
        return Params::Snow(enemy_1067_snslime_2::read(a));
    }
    Params::Blast {
        vine: a.key == "enemy_10065_ftzlc",
        scale: a.talent_or("boom.atk_scale", 0.),
    }
}

pub(super) fn blast(
    b: &mut Battle,
    i: usize,
    delay: f64,
    r: f64,
    kind: DamageType,
    scale: f64,
    cold: f64,
    both: bool,
) {
    let e = &b.actors()[i];
    if e.flag(Flag::Silence) {
        return;
    }
    let (x, y) = e.position();
    let atk = e.attack() * scale;
    let hit = move |b: &mut Battle| {
        let allies = (0..b.actors().len()).filter(|&j| b.enemy_area_selectable(i, j));
        let enemies = (0..b.actors().len())
            .filter(|&j| both && b.actors()[j].is_enemy() && !b.actors()[j].is_hidden());
        let targets: Vec<_> = allies
            .chain(enemies)
            .filter(|&j| {
                let t = &b.actors()[j];
                t.is_alive() && !t.is_flying() && t.overlaps_circle(x, y, r)
            })
            .collect();
        for j in targets {
            helpers::hurt(b, Some(i), j, atk, kind);
            if cold > 0. && b.actors()[j].is_alive() {
                b.status(i, j, Status::Cold, cold);
            }
        }
    };
    if delay > 0. {
        b.after_effect(delay, false, hit);
    } else {
        hit(b);
    }
}
pub(super) const HOOKS: Hooks = Hooks {
    death: Some(|b, i, a, _| match a.config::<Params>() {
        Some(Params::Snow(p)) => enemy_1067_snslime_2::explode(b, i, *p),
        Some(Params::Blast { vine, scale }) => {
            if *vine && b.actors()[i].content().get::<Ignited>().is_none() {
                return;
            }
            let kind = if *vine {
                DamageType::Arts
            } else {
                DamageType::Phys
            };
            blast(b, i, 0., 1.25, kind, *scale, 0., false);
        }
        None => {}
    }),
    ..Hooks::EMPTY
};
