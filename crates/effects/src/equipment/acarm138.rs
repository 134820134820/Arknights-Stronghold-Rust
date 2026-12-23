// 乌萨斯呼吸器: every copy is its own buff with its own layer count, atk_cell and layer_max, so two copies on
// one unit work side by side. Each deployment sets layer = min(layer + 1, layer_max) for each copy, and its
// modifiers are cell x layer. Two 30% copies give atk +60% and block +2 on the first deployment.
// A lent copy gives one cell.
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
        // A lent copy has its own scope and never exceeds one layer.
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
    let breath = effects.seat_hooks_mut::<Breath>().last_mut().unwrap();
    let layer = breath.stacks;
    if let Some(buff) = breath.deploy(seq, layer) {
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
    /// A deployment's step from the copy's layer `layer`.
    fn deploy(&mut self, seq: u32, layer: f64) -> Option<Buff> {
        if self.deployment == Some(seq) {
            return None;
        }
        // Each own copy retains its stacks and last deployment through knockouts.
        self.deployment = Some(seq);
        self.stacks = (layer + 1.0).min(self.cap);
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
    let buffs = step(effects.seat_hooks_mut::<Breath>(), local, seq);
    for buff in buffs {
        battle.actor_mut(unit).put(buff);
    }
}

/// One deployment of piece `local`: each of its copies steps its own layer (a lent one stays at one).
fn step(breaths: &mut [Breath], local: usize, seq: u32) -> Vec<Buff> {
    let mut buffs = Vec::new();
    for breath in breaths.iter_mut().filter(|breath| breath.unit == local) {
        let own = breath.stacks;
        buffs.extend(breath.deploy(seq, own));
    }
    buffs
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
        breath.deploy(1, 0.);
        let own = breath.stacks;
        breath.deploy(2, own);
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
        assert!(breath.deploy(7, 0.).unwrap().persist);
        assert_eq!(breath.stacks, 1.0);
        assert!(breath.deploy(7, 1.).is_none());
        assert!(breath.deploy(13, 1.).is_some());
        assert_eq!(breath.stacks, 2.0);
        assert!(breath.deploy(15, 2.).is_some());
        assert_eq!(breath.stacks, 2.0);
    }

    /// Two copies on one piece: each counts its own layer up to its own layer_max.
    fn layers(caps: [(f64, f64); 2], deployments: u32) -> Vec<f64> {
        let mut effects = PlayerEffects::default();
        for (cell, cap) in caps {
            apply(0, "item:test", "", &json!({"atk_cell": cell, "block_cnt_cell": 1, "layer_max": cap}), &mut effects);
        }
        let mut seen = Vec::new();
        for seq in 1..=deployments {
            let breaths = effects.seat_hooks_mut::<Breath>();
            assert_eq!(step(breaths, 0, seq).len(), 2);
            seen.extend(breaths.iter().map(|b| b.stacks));
        }
        seen
    }

    #[test]
    fn two_copies_count_their_own_layers() {
        assert_eq!(layers([(0.2, 2.), (0.3, 3.)], 3), [1., 1., 2., 2., 2., 3.]);
        assert_eq!(layers([(0.3, 3.), (0.3, 3.)], 2), [1., 1., 2., 2.]);
    }

    /// Two golden 呼吸器 (30%, block +1 a layer) on a block 1 unit: block 3 and atk +60% on the first deployment.
    #[test]
    fn two_golden_copies_on_the_first_deployment_give_block_two_and_sixty_percent() {
        let mut effects = PlayerEffects::default();
        for tag in ["item:a", "item:b"] {
            apply(0, tag, "", &json!({"atk_cell": 0.3, "block_cnt_cell": 1, "layer_max": 3}), &mut effects);
        }
        let buffs = step(effects.seat_hooks_mut::<Breath>(), 0, 1);
        let sum = |key: &str| buffs.iter().map(|b| b.mods()[key].as_f64().unwrap_or(0.)).sum::<f64>();
        assert!((sum("atkPct") - 0.6).abs() < 1e-9);
        assert!((sum("blockCnt") - 2.).abs() < 1e-9);
    }
}
