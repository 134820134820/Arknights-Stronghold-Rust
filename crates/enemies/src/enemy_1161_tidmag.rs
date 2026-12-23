pub(super) use super::burn_hit::read;
use super::helpers::area_allies_in_cross;
use super::*;

pub(super) const HOOKS: Hooks = Hooks {
    supports_child: true,
    dealt: super::burn_hit::HOOKS.dealt,
    // The attack also hits everyone in the cross of tiles around its target, as they stand when it lands.
    prepare_strike: Some(|battle, source, _, targets, _| {
        if let Some(&first) = targets.first() {
            let center = battle.actors()[first].tile();
            for i in area_allies_in_cross(battle, source, center) {
                if !targets.contains(&i) {
                    targets.push(i);
                }
            }
        }
    }),
    ..Hooks::EMPTY
};
