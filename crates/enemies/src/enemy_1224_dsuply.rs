use super::creation::is_creation;
use super::*;

pub(super) const SUPPLY_BUFFS: [&str; 2] = [
    "reg:supply:enemy_1224_dsuply",
    "reg:supply:enemy_1224_dsuply_2",
];


#[derive(Clone, Copy, Debug)]
pub(super) struct Supply {
    slot: usize,
    attack: f64,
    cap: f64,
    ratio: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Supply {
    let stat = |field: &str, fallback| {
        input.record[field]
            .as_str()
            .map_or(fallback, |name| input.talent_or(name, fallback))
    };
    Supply {
        slot: usize::from(input.key == "enemy_1224_dsuply_2"),
        attack: stat("supplyAttackKey", 0.),
        cap: stat("supplyCapKey", 1.),
        ratio: input.talent_or("aura.ep_damage_ratio", 0.),
    }
}

// One [attr_buff] stack per unsilenced cart of the kind, valid up to max_valid_stack_cnt.
fn valid_stacks(count: usize, cap: f64) -> f64 {
    (count as f64).min(cap)
}

#[derive(Debug, Default)]
pub(super) struct SupplyRiders(pub(super) [f64; 2]);

/// Every unsilenced cart strengthens the creations by how many carts of its kind are up.
fn hold_supply(battle: &mut Battle, source: usize, p: Supply) {
    let cart = &battle.actors()[source];
    let up = cart.is_alive() && !cart.flag(Flag::Silence);
    let count = battle
        .actors()
        .iter()
        .filter(|a| a.is_alive() && a.key() == cart.key() && !a.flag(Flag::Silence))
        .count();
    let stacks = valid_stacks(count, p.cap);
    let attack = p.attack * stacks;
    if up {
        // Each active aura stack contributes ep_damage_ratio
        // to the apoptosis share, alongside its attack bonus.
        for actor in battle.actors_mut().iter_mut().filter(|a| a.is_alive() && is_creation(a)) {
            actor.content_mut().get_or_default::<SupplyRiders>().0[p.slot] = p.ratio * stacks;
        }
    }
    let all = 0..battle.actors().len();
    battle.lease_strongest(
        all,
        SUPPLY_BUFFS[p.slot],
        source,
        attack,
        |b, j| up && b.actors()[j].is_alive() && is_creation(&b.actors()[j]),
        |_, _| json!({"atkPct": attack}),
    );
}

pub(super) const HOOKS: Hooks = Hooks {
    attack_profile: Some(|_, _| EnemyAttackProfile {
        no_air_targets: true,
        ..Default::default()
    }),
    spawn: Some(|battle, i, ability| {
        if let Some(&supply) = ability.config::<Supply>() {
            battle.hold_aura_on(i, Watch::ANYONE, move |b| hold_supply(b, i, supply));
        }
    }),
    ..Hooks::EMPTY
};

#[cfg(test)]
mod tests {
    use super::valid_stacks;

    // Each active stack contributes to every bonus from this aura.
    #[test]
    fn stack_aura_apoptosis_rider_multiplies_valid_stacks() {
        // Real talent: [attr_buff].atk 0.1, max_valid_stack_cnt 5, aura.ep_damage_ratio 0.1; creation ATK 1000.
        let (ratio, cap, attack) = (0.1, 5., 1000.);
        for (carts, expected) in [(1, 100.), (3, 300.), (5, 500.), (7, 500.)] {
            let stacks = valid_stacks(carts, cap);
            assert!((attack * ratio * stacks - expected).abs() < 1e-9);
        }
    }
}
