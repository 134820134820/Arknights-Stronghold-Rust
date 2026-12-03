use super::*;
use simcore_engine::engine::{Battle, Buff};

#[derive(Debug)]
struct Breath {
    unit: usize,
    key: String,
    attack: f64,
    block: f64,
    cap: f64,
    stacks: f64,
    deployment: Option<u32>,
}

pub(super) fn apply(i: usize, tag: &str, _: &str, p: &Value, effects: &mut PlayerEffects) {
    effects.add_seat_hook(Breath {
        unit: i,
        key: format!("{tag}:breath"),
        attack: n(&p["atk_cell"]),
        block: n(&p["block_cnt_cell"]),
        // JS installItem gives shadow copies their own @lend scope.
        cap: if tag.ends_with("@lend") {
            1.
        } else {
            n(&p["layer_max"]).floor().max(1.)
        },
        stacks: 0.0,
        deployment: None,
    });
}

pub(super) fn lend(b: &mut Battle, unit: usize, tag: &str, p: &Value) {
    let seq = b.actors()[unit].deployment();
    let Some((effects, local)) = b.owner_effects_mut(unit) else {
        return;
    };
    apply(local, tag, "", p, effects);
    if let Some(buff) = effects
        .seat_hooks_mut::<Breath>()
        .last_mut()
        .unwrap()
        .deploy(seq)
    {
        b.actor_mut(unit).put(buff);
    }
}

pub(super) fn dispose(b: &mut Battle, unit: usize, tag: &str) {
    let key = format!("{tag}:breath");
    if let Some((effects, local)) = b.owner_effects_mut(unit)
        && let Some(breaths) = effects.seat_state.get_mut::<Vec<Breath>>()
    {
        breaths.retain(|breath| breath.unit != local || breath.key != key);
    }
    b.actor_mut(unit).remove(&key);
}

impl Breath {
    fn deploy(&mut self, seq: u32) -> Option<Buff> {
        if self.deployment == Some(seq) {
            return None;
        }
        // Each own copy retains its stacks and last deployment through knockouts.
        self.deployment = Some(seq);
        self.stacks = (self.stacks + 1.0).min(self.cap);
        let mut mods = modifiers(self.attack * self.stacks, 0.0, 0.0);
        put(&mut mods, "blockCnt", self.block * self.stacks);
        let mut buff = Buff::new(&self.key, Value::Object(mods));
        buff.persist = true;
        Some(buff)
    }
}

pub(super) fn install(hooks: &mut Hooks) {
    // Items install after bonds and before bands.
    hooks.on_effect_setup.on(0, true, |b| {
        b.hooks_mut().on_deploy.on(0, false, deploy);
    });
}

fn deploy(battle: &mut Battle, unit: usize, _: bool) {
    let seq = battle.actors()[unit].deployment();
    let Some((effects, local)) = battle.owner_effects_mut(unit) else {
        return;
    };
    let buffs: Vec<_> = effects
        .seat_hooks_mut::<Breath>()
        .iter_mut()
        .filter(|breath| breath.unit == local)
        .filter_map(|breath| breath.deploy(seq))
        .collect();
    for buff in buffs {
        battle.actor_mut(unit).put(buff);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lent_copy_keeps_one_stack_across_redeploys() {
        let mut effects = PlayerEffects::default();
        apply(
            0,
            "item:test@lend",
            "",
            &json!({"layer_max": 4}),
            &mut effects,
        );
        let breath = &mut effects.seat_hooks_mut::<Breath>()[0];
        breath.deploy(1);
        breath.deploy(2);
        assert_eq!(breath.stacks, 1.);
    }

    #[test]
    fn only_a_new_deployment_adds_a_stack_up_to_the_cap() {
        let mut effects = PlayerEffects::default();
        apply(
            0,
            "item:test",
            "",
            &json!({"atk_cell": 0.2, "block_cnt_cell": 1, "layer_max": 2}),
            &mut effects,
        );
        let breath = &mut effects.seat_hooks_mut::<Breath>()[0];
        assert!(breath.deploy(7).unwrap().persist);
        assert_eq!(breath.stacks, 1.0);
        assert!(breath.deploy(7).is_none());
        assert!(breath.deploy(13).is_some());
        assert_eq!(breath.stacks, 2.0);
        assert!(breath.deploy(15).is_some());
        assert_eq!(breath.stacks, 2.0);
    }
}
