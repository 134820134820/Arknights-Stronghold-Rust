use super::enemy_1224_dsuply::{SUPPLY_BUFFS, SupplyRiders};
use super::helpers::elem;
use super::*;
use simcore_engine::engine::Attr;
#[derive(Clone, Debug)]
pub(super) struct Params {
    cut: f64,
    cap: f64,
    block: f64,
}
pub(super) fn read(input: AbilityInput<'_>) -> Params {
    Params {
        cut: input.talent_or("dmg_res.damage_resistance", 0.),
        cap: input.talent_or("buff_to_blocker.max_valid_stack_cnt", 6.),
        block: input.talent_or("buff_to_blocker.block_cnt", 0.),
    }
}
pub(super) fn is_creation(actor: &Actor) -> bool {
    matches!(
        actor.key(),
        "enemy_1220_dzoms" | "enemy_1220_dzoms_2" | "enemy_1221_dzomg" | "enemy_1221_dzomg_2"
    )
}
/// The unit blocking a creation blocks more, by how many creations it blocks.
fn hold_blocker(b: &mut Battle, i: usize, block: f64, cap: f64) {
    let e = &b.actors()[i];
    let blocker = e.blocker().filter(|_| e.is_alive());
    let more = blocker.map_or(0., |j| {
        let n = b.actors()[j]
            .blocked_enemies()
            .iter()
            .map(|&k| &b.actors()[k])
            .filter(|e| e.blocker() == Some(j) && is_creation(e))
            .count();
        block * (n as f64).min(cap)
    });
    b.lease_on(blocker.as_slice(), "reg:creationBlock", i, more, || json!({"blockCnt": more}));
}

pub(super) const HOOKS: Hooks = Hooks {
    supports_child: true,
    spawn: Some(|battle, i, a| {
        let e = battle.actor_mut(i);
        let mul = 1. - a.config::<Params>().unwrap().cut;
        let mut f = Buff::stats(
            "reg:creation",
            [(Attr::PhysTakenMul, mul), (Attr::ArtsTakenMul, mul)],
        );
        f.persist = true;
        e.put(f);
        let &Params { block, cap, .. } = a.config::<Params>().unwrap();
        if block > 0. {
            battle.hold_block_aura_on(i, Watch::ANYONE, move |b| hold_blocker(b, i, block, cap));
        }
    }),
    // Each active kind of supply cart buff adds its own apoptosis damage to the hit.
    dealt: Some(|battle, source, target, _, _, _| {
        let Some(&SupplyRiders(ratios)) = battle.actors()[source].content().get::<SupplyRiders>()
        else {
            return;
        };
        for (key, ratio) in SUPPLY_BUFFS.into_iter().zip(ratios) {
            let actor = &battle.actors()[source];
            if ratio > 0. && actor.buffs().iter().any(|buff| buff.key == key) {
                let amount = actor.attack() * ratio;
                elem(battle, source, target, amount, "apoptosis");
            }
        }
    }),
    ..Hooks::EMPTY
};
