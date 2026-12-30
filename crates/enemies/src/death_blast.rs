use super::*;
use simcore_model::combat::Status;

const LOOK: f64 = 0.2;
const BURN_MARK_RADIUS: f64 = 0.5;
const ONFIRE_CLIP: f64 = 20. / 30.;

/// A vine seed burns once its ignition cast ends, even on interruption. Burning seeds explode on death.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Fire {
    #[default]
    Cold,
    Catching,
    Burning,
}
#[derive(Debug, Default)]
struct Seed {
    look: Beat,
    fire: Fire,
}

fn tick_seed(b: &mut Battle, i: usize) {
    let a = b.actor_mut(i);
    let dt = a.dt();
    tick_skill(a, "onfire", 0.);
    let casting = skill_casting(a, "onfire");
    let castable = can_cast_skill(a, 0., "onfire");
    let seed = a.content_mut().get_or_default::<Seed>();
    match seed.fire {
        Fire::Cold => {
            let due = seed.look.at_frame_start(dt, Cadence::immediate(LOOK));
            if !due {
                return;
            }
            let lit = b.actors().iter().any(|v| {
                v.key() == "enemy_10067_ftsjc"
                    && v.is_alive()
                    && !v.is_hidden()
                    && b.actors()[i].overlaps_circle(v.x, v.y, BURN_MARK_RADIUS)
            });
            if !lit {
                return;
            }
            let a = b.actor_mut(i);
            if castable {
                a.interrupt_swing();
                let seconds = Cast::Clip(ONFIRE_CLIP).seconds(a);
                begin_skill(a, "onfire", f64::INFINITY, seconds);
                a.content_mut().get_or_default::<Seed>().fire = Fire::Catching;
                return;
            }
        }
        Fire::Catching if !casting => {}
        _ => return,
    }
    let a = b.actor_mut(i);
    a.content_mut().get_or_default::<Seed>().fire = Fire::Burning;
    a.switch_enemy_mode(1);
}

#[derive(Clone, Debug)]
pub(super) enum Params {
    Snow(enemy_1067_snslime_2::Params),
    Blast { vine: bool, scale: f64 },
}

pub(super) fn read(a: AbilityInput<'_>) -> Params {
    if a.key == "enemy_1067_snslime" {
        // The base snow slime bursts like its upgraded form.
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
            if cold > 0. {
                b.status(i, j, Status::Cold, cold);
            }
            helpers::hurt(b, Some(i), j, atk, kind, DamagePath::NotApplicable, AttackType::Splash);
        }
    };
    if delay > 0. {
        b.after_effect(delay, false, hit);
    } else {
        hit(b);
    }
}
pub(super) const HOOKS: Hooks = Hooks {
    tick: Some(|b, i, a| {
        if matches!(a.config::<Params>(), Some(Params::Blast { vine: true, .. })) {
            tick_seed(b, i);
        }
    }),
    death: Some(|b, i, a, _| match a.config::<Params>() {
        Some(Params::Snow(p)) => enemy_1067_snslime_2::explode(b, i, *p),
        Some(Params::Blast { vine, scale }) => {
            let burning = b.actors()[i].content().get::<Seed>().is_some_and(|s| s.fire == Fire::Burning);
            if *vine && !burning {
                return;
            }
            let (kind, delay) = if *vine { (DamageType::Arts, 0.4) } else { (DamageType::Phys, 1.) };
            blast(b, i, delay, 1.25, kind, *scale, 0., false);
        }
        None => {}
    }),
    ..Hooks::EMPTY
};
