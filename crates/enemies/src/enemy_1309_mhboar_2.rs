use super::*;

#[derive(Clone, Debug)]
pub(super) struct Params {
    speed: f64,
    interval: f64,
    limit: f64,
    delay: f64,
    first: f64,
    crash: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        speed: input.talent_or("Rush.mhboar_t[trigger].move_speed", 0.),
        interval: input.talent_or("Rush.mhboar_t[trigger].interval", 0.),
        limit: input.talent_or("Rush.mhboar_t[trigger].trig_cnt", 0.),
        delay: input.talent_or("Rush.mhboar_t_predelay.predelay", 0.),
        first: input.talent_or("FirstAttack.atk_scale", 0.),
        crash: input.talent_or("Crash.atk_scale", 0.),
    }
}

#[derive(Debug, Default)]
struct Rush {
    listen: f64,
    active: bool,
    tries: u32,
    layers: u32,
    interval: f64,
    elapsed: f64,
    inside: Vec<usize>,
}

fn listen(actor: &mut Actor, p: &Params) {
    let held = ["stun", "freeze", "levitate", "bind"]
        .iter()
        .any(|key| actor.has_catalogue_status(key));
    let blocked = actor.blocker().is_some();
    let dt = actor.dt();
    let s = actor.content_mut().get_or_default::<Rush>();
    s.listen += dt;
    if s.listen < 0.1 - 1e-9 {
        return;
    }
    s.listen -= 0.1;
    if held {
        if std::mem::take(&mut s.active) {
            actor.remove("reg:boarRush");
        }
        return;
    }
    if !s.active {
        if !blocked {
            s.active = true;
            s.tries = 0;
            s.layers = 0;
            s.interval = 0.;
            s.elapsed = 0.;
        }
        return;
    }
    if f64::from(s.tries) >= p.limit || p.interval <= 0. {
        return;
    }
    s.interval += 0.1;
    s.elapsed += 0.1;
    let before = s.layers;
    for _ in 0..4 {
        if s.interval < p.interval - 1e-9 || f64::from(s.tries) >= p.limit {
            break;
        }
        s.interval -= p.interval;
        s.tries += 1;
        if s.elapsed > p.delay + 1e-9 {
            s.layers += 1;
        }
    }
    if s.layers != before {
        let mut buff = Buff::new(
            "reg:boarRush",
            json!({"movePct": p.speed * f64::from(s.layers)}), // Each stack adds to percentage movement speed.
        );
        buff.persist = true;
        actor.put(buff);
    }
}

fn strike(battle: &mut Battle, i: usize, j: usize, scale: f64) {
    let mut event = DamageEvent::new(
        Some(i),
        DamageType::Phys,
        battle.actors()[i].movement_speed() * scale,
    );
    event.can_dodge = false;
    event.is_skill = true;
    // A crash hit grants the target SP from being hit.
    event.tags = vec!["enemyAbility", "rush"];
    battle.deal_damage(j, event);
}

pub(super) const HOOKS: Hooks = Hooks {
    tick_hidden: true,
    tick: Some(|battle, i, ability| {
        let p = ability.config::<Params>().unwrap();
        listen(battle.actor_mut(i), p);
        if p.crash <= 0. {
            return;
        }
        let (x, y) = battle.actors()[i].position();
        let targets: Vec<_> = helpers::area_allies(battle, i, x, y, 0.5)
            .filter(|&j| battle.low_ground(j))
            .collect();
        // Entering the boar's aura deals damage only while the boar is moving under
        // its own power. Blocking, waiting, stun and forced movement prevent the hit.
        let by_self = battle.actors()[i].is_moving()
            && !battle.actors()[i].displacement_active(battle.time());
        let state = battle.actor_mut(i).content_mut().get_or_default::<Rush>();
        let previous = std::mem::replace(&mut state.inside, targets.clone());
        for j in targets {
            if by_self && !previous.contains(&j) {
                strike(battle, i, j, p.crash);
            }
        }
    }),
    dealt: Some(|battle, i, j, ability, _, _| {
        let active = battle.actors()[i]
            .content()
            .get::<Rush>()
            .is_some_and(|s| s.active);
        if active {
            let scale = ability.config::<Params>().unwrap().first;
            if scale > 0. && battle.actors()[j].is_alive() {
                strike(battle, i, j, scale);
            }
            let actor = battle.actor_mut(i);
            actor.content_mut().get_or_default::<Rush>().active = false;
            actor.remove("reg:boarRush");
        }
    }),
    ..Hooks::EMPTY
};
