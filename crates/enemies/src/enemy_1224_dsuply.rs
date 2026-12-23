use super::creation::is_creation;
use super::*;

pub(super) const SUPPLY_BUFFS: [&str; 2] = [
    "reg:supply:enemy_1224_dsuply",
    "reg:supply:enemy_1224_dsuply_2",
];
const INTERVAL: f64 = 0.25; // seconds between aura refreshes

#[derive(Debug)]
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

#[derive(Debug, Default)]
struct Aura(f64);

pub(super) const HOOKS: Hooks = Hooks {
    attack_profile: Some(|_, _| EnemyAttackProfile {
        no_air_targets: true,
        ..Default::default()
    }),
    tick_hidden: true,
    // The aura scales with the number of unsilenced carts of the same variant. Each refresh replaces the buff that
    // variant already gave a creation.
    tick: Some(|battle, source, ability| {
        let Some(p) = ability.config::<Supply>() else {
            return;
        };
        let actor = battle.actor_mut(source);
        if actor.flag(Flag::Silence) {
            return;
        }
        let elapsed = &mut actor.content_mut().get_or_default::<Aura>().0;
        *elapsed += DT;
        if *elapsed < INTERVAL - 1e-9 {
            return;
        }
        *elapsed -= INTERVAL;
        let key = battle.actors()[source].key();
        let count = battle
            .actors()
            .iter()
            .filter(|a| a.is_alive() && a.key() == key && !a.flag(Flag::Silence))
            .count();
        let stacks = valid_stacks(count, p.cap);
        let attack = p.attack * stacks;
        // Each active aura stack contributes ep_damage_ratio
        // to the apoptosis share, alongside its attack bonus.
        let rider = p.ratio * stacks;
        let buff_key = SUPPLY_BUFFS[p.slot];
        for actor in battle
            .actors_mut()
            .iter_mut()
            .filter(|a| a.is_alive() && is_creation(a))
        {
            let mut buff = Buff::new(buff_key, json!({"atkPct": attack}));
            buff.left = 0.35; // outlasts the 0.25 s refresh interval
            actor.content_mut().get_or_default::<SupplyRiders>().0[p.slot] = rider;
            actor.put(buff);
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
