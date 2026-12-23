use super::enemy_1224_dsuply::{SUPPLY_BUFFS, SupplyRiders};
use super::helpers::elem;
use super::*;
use simcore_engine::engine::Attr;
#[derive(Debug)]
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
    }),
    tick: Some(|b, i, a| {
        let Some(j) = b.actors()[i].blocker() else {
            return;
        };
        let p = a.config::<Params>().unwrap();
        if p.block <= 0. {
            return;
        }
        let n = b.actors()[j]
            .blocked_enemies()
            .iter()
            .map(|&k| &b.actors()[k])
            .filter(|e| e.blocker() == Some(j) && is_creation(e))
            .count();
        let mut f = Buff::stats(
            "reg:creationBlock",
            [(Attr::BlockCnt, p.block * (n as f64).min(p.cap))],
        );
        f.left = 0.25 + 0.1;
        b.actor_mut(j).put(f);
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
