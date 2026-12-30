use simcore_engine::engine::Cadence;
use super::*;
use simcore_engine::engine::{Battle, Buff};

#[derive(Debug)]
struct Glove {
    unit: usize,
    key: String,
    step: f64,
    cap: usize,
    stacks: usize,
    disposed: bool,
    /// Losing HP to a hit ends attack-speed stacking for this deployment.
    spent: bool,
    /// A lent copy starts stacking when received. After its stacks
    /// are lost, redeploying the holder does not restart them.
    lent: bool,
}

impl Glove {
    /// Each pulse adds one layer up to the cap. Returns whether the stack grew.
    fn tick(&mut self) -> bool {
        if self.spent || self.stacks >= self.cap {
            return false;
        }
        self.stacks += 1;
        true
    }

    /// Taking damage ends stacking until the next deployment of an owned copy.
    fn hurt(&mut self) {
        self.stacks = 0;
        self.spent = true;
    }

    /// With an owned copy, each deployment starts a fresh stack
    /// from zero. A lent copy only starts stacking when received.
    fn deployed(&mut self) {
        if self.lent {
            return;
        }
        self.stacks = 0;
        self.spent = false;
    }
}

pub(super) fn apply(i: usize, tag: &str, _: &str, p: &Value, effects: &mut PlayerEffects) {
    let step = n(&p["attack_speed"]);
    if step != 0. {
        effects.add_seat_hook(Glove {
            unit: i,
            key: format!("{tag}:glove"),
            step,
            cap: number(&p["atk_speed_layer_max"]).unwrap_or(20.).max(1.) as usize,
            stacks: 0,
            disposed: false,
            spent: false,
            lent: false,
        });
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.on_effect_setup.on(0, true, |b| {
        if !may_have_item::<Glove>(b) {
            return;
        }
        b.hooks_mut()
            .on_damage_applied
            .to_actor(|b, i| b.owner_effects(i).is_some_and(|(effects, local)| {
            effects.seat_hooks::<Glove>().iter().any(|item| item.unit == local)
        }), 0, false, |b, unit, _, _, hp_removed| {
                if hp_removed > 0. {
                    reset(b, unit, Glove::hurt);
                }
            });
        start(b, Landing::Opening);
    });
    h.on_deploy
        .on(0, false, |b, unit, _| reset(b, unit, Glove::deployed));
}

pub(super) fn start(b: &mut Battle, landing: Landing) {
    for seat in 0..b.player_effect_rosters().count() {
        for index in 0..b.field_effects(seat).seat_hooks::<Glove>().len() {
            let (effects, roster) = b.player_effect_roster(seat);
            if landing.takes(roster.start + effects.seat_hooks::<Glove>()[index].unit) {
                start_timer(b, seat, index);
            }
        }
    }
}

pub(super) fn lend(b: &mut Battle, unit: usize, tag: &str, p: &Value) {
    let seat = b.field_slot(unit);
    let Some((effects, local)) = b.owner_effects_mut(unit) else {
        return;
    };
    let index = effects.seat_hooks::<Glove>().len();
    apply(local, tag, "", p, effects);
    if let Some(glove) = effects.seat_hooks_mut::<Glove>().get_mut(index) {
        glove.lent = true;
    }
    if effects.seat_hooks::<Glove>().len() > index {
        start_timer(b, seat, index);
    }
}

pub(super) fn dispose(b: &mut Battle, unit: usize, tag: &str) {
    let key = format!("{tag}:glove");
    let Some((effects, local)) = b.owner_effects_mut(unit) else {
        return;
    };
    if let Some(glove) = effects
        .seat_hooks_mut::<Glove>()
        .iter_mut()
        .find(|glove| !glove.disposed && glove.unit == local && glove.key == key)
    {
        glove.disposed = true;
        b.actor_mut(unit).remove(&key);
    }
}

fn start_timer(b: &mut Battle, seat: usize, index: usize) {
    // Keep the timer's original slot when a grant expires and the same item is lent again.
    let (effects, roster) = b.player_effect_roster(seat);
    let unit = roster.start + effects.seat_hooks::<Glove>()[index].unit;
    b.schedule_periodic(Cadence::delayed(1.), Some(unit), move |b| {
        let g = &b.field_effects(seat).seat_hooks::<Glove>()[index];
        if g.disposed {
            return false;
        }
        if b.actors()[unit].alive
            && b.field_effects_mut(seat).seat_hooks_mut::<Glove>()[index].tick()
        {
            let g = &b.field_effects(seat).seat_hooks::<Glove>()[index];
            let mut buff = Buff::new(&g.key, json!({"aspd": g.step * g.stacks as f64}));
            buff.persist = true;
            b.actor_mut(unit).put(buff);
        }
        true
    });
}

fn reset(b: &mut Battle, unit: usize, change: fn(&mut Glove)) {
    let seat = b.field_slot(unit);
    let Some((effects, local)) = b.owner_effects(unit) else {
        return;
    };
    for index in 0..effects.seat_hooks::<Glove>().len() {
        let g = &mut b.field_effects_mut(seat).seat_hooks_mut::<Glove>()[index];
        if !g.disposed && g.unit == local {
            let had = g.stacks > 0;
            change(g);
            if had {
                let key = g.key.clone();
                b.actor_mut(unit).remove(&key);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // once hurt, the glove gives no attack speed until the next deployment.
    #[test]
    fn glove_ends_on_damage_until_redeploy() {
        let mut effects = PlayerEffects::default();
        apply(
            0,
            "item:test",
            "",
            &json!({"attack_speed": 2, "atk_speed_layer_max": 20}),
            &mut effects,
        );
        let glove = &mut effects.seat_hooks_mut::<Glove>()[0];
        for _ in 0..5 {
            assert!(glove.tick());
        }
        assert_eq!(glove.stacks, 5);
        glove.hurt();
        assert_eq!(glove.stacks, 0);
        for _ in 0..30 {
            assert!(!glove.tick());
        }
        assert_eq!(glove.stacks, 0);
        glove.deployed();
        for _ in 0..25 {
            glove.tick();
        }
        assert_eq!(glove.stacks, 20);
    }

    // A lent copy can build attack speed. After taking damage,
    // its carrier cannot restart that bonus by redeploying.
    #[test]
    fn lent_glove_stacks_and_is_not_renewed_by_a_redeployment() {
        let mut effects = PlayerEffects::default();
        apply(0, "item:test", "", &json!({"attack_speed": 2, "atk_speed_layer_max": 20}), &mut effects);
        let glove = &mut effects.seat_hooks_mut::<Glove>()[0];
        glove.lent = true;
        assert!(glove.tick());
        glove.hurt();
        glove.deployed();
        assert!(!glove.tick());
        assert_eq!(glove.stacks, 0);
    }
}
