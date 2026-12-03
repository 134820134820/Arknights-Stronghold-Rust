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
    /// [atk_speed] ended this deployment (ON_APPLIED_MODIFIER IsDamage, HP delta < 0: FinishBuff).
    spent: bool,
    /// A lent copy (autochess_share_equip_flag > 0): [atk_speed] is created by ON_BUFF_START only, never by
    /// ON_OWNER_POST_BORN, so a redeployment does not bring it back once it ended.
    lent: bool,
}

impl Glove {
    /// One ON_BUFF_TRIGGER of [atk_speed]: +1 layer up to the cap while the buff lives. Returns whether it grew.
    fn tick(&mut self) -> bool {
        if self.spent || self.stacks >= self.cap {
            return false;
        }
        self.stacks += 1;
        true
    }

    /// Taking damage finishes [atk_speed]; only the next ON_OWNER_POST_BORN creates it again.
    fn hurt(&mut self) {
        self.stacks = 0;
        self.spent = true;
    }

    /// A new deployment creates a fresh [atk_speed] from zero layers (own copy only: ON_OWNER_POST_BORN is
    /// behind FilterByBlackboardValue autochess_share_equip_flag GT 0 + IfNot).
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
        b.hooks_mut()
            .on_damage_taken
            .on(0, false, |b, unit, damage, amount| {
                if amount > 0. && !damage.tags.contains(&"hpLoss") {
                    reset(b, unit, Glove::hurt);
                }
            });
        for seat in 0..b.player_effect_rosters().count() {
            for index in 0..b.field_effects(seat).seat_hooks::<Glove>().len() {
                start_timer(b, seat, index);
            }
        }
    });
    h.on_deploy
        .on(0, false, |b, unit, _| reset(b, unit, Glove::deployed));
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
    b.every_owned_effect(unit, 1., false, move |b| {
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

    // Round 7 item 9 (upstream 41341bca (2), which dropped the lent copy's stacking): act3autochess_equip_acarm132
    // creates the lent copy's [atk_speed] at ON_BUFF_START, so it stacks; once hurt, a redeployment does not renew it.
    #[test]
    fn round7_lent_glove_stacks_and_is_not_renewed_by_a_redeployment() {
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
