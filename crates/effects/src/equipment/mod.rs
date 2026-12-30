use super::*;

pub(super) mod shadow;

/// Shadow loans and hand pieces can change the recipient list while a fight is running.
/// Keep the normal slot for these listeners on every field that may see one.
fn may_have_item<T: std::fmt::Debug + 'static>(battle: &Battle) -> bool {
    has_seat_hooks::<T>(battle)
        || battle.can_install_late_garrisons()
        || battle
            .player_effect_rosters()
            .any(|(effects, _)| effects.layers.is_active("victoriaShip"))
}

type Handler = fn(usize, &str, &str, &Value, &mut PlayerEffects);

include!(concat!(env!("OUT_DIR"), "/equipment.rs"));

enum ItemHit { Bone, Kinetic, Pegasus, Burn }

impl ItemHit {
    fn event(self, unit: usize, amount: f64) -> simcore_engine::engine::DamageEvent {
        use simcore_engine::engine::{AttackType::{self, Addition, Splash}, DamageEvent, DamagePath::NotApplicable};
        use simcore_model::combat::DamageType;
        let (kind, ty, key) = match self {
            Self::Bone => (DamageType::Arts, Addition, "item:bone"),
            Self::Kinetic => (DamageType::Phys, Splash, "item:kine"),
            Self::Pegasus => (DamageType::True, Addition, "item:pegasus"),
            Self::Burn => (DamageType::Element, AttackType::None, "item:hammer_burn"),
        };
        let mut hit = if matches!(self, Self::Pegasus) {
            DamageEvent::classified_sourceless(kind, amount, None, Some(unit), NotApplicable, ty)
        } else {
            DamageEvent::classified(Some(unit), kind, amount, NotApplicable, ty)
        };
        hit.off_target = ty == Splash;
        if kind == DamageType::Element { hit.element = Some("burn"); }
        hit.tags = if ty == Addition { vec!["item", key, "addition"] } else { vec!["item", key] };
        hit
    }
}

type Behavior = fn(usize, Option<&Value>, &mut PlayerEffects);

#[derive(Clone, Copy, Debug)]
enum DamageProc {
    Cold { chance: f64, duration: f64 },
    Bone { scale: f64, hits: usize },
    Supplement,
    Silence(f64),
    Hammer,
}

impl DamageProc {
    fn register(
        self,
        battle: &mut simcore_engine::engine::Battle,
        unit: usize,
    ) -> Option<simcore_engine::engine::hooks::Subscription> {
        match self {
            Self::Cold { chance, duration } => {
                Some(acarm062::register(battle, unit, chance, duration))
            }
            Self::Bone { scale, hits } => {
                Some(chess_item_3_14_e_a::register(battle, unit, scale, hits))
            }
            Self::Supplement => {
                let _ = unit;
                acarm131::ensure_listener(battle);
                None
            }
            Self::Silence(duration) => Some(attributes::register_silence(battle, unit, duration)),
            Self::Hammer => {
                attributes::register_hammer_damage(battle, unit);
                None
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct DamageRegistration(usize, DamageProc);

#[derive(Clone, Debug)]
enum EquipmentTimer {
    FirstAid(chess_item_2_09_e_a::FirstAid),
    BlockCell(acarm147::Cell),
}

/// Whose items start working: those of the whole opening roster, or of the one operator that has just landed.
#[derive(Clone, Copy, Debug)]
enum Landing {
    Opening,
    Unit(usize),
}

impl Landing {
    fn takes(self, unit: usize) -> bool {
        match self {
            Self::Opening => true,
            Self::Unit(landing) => landing == unit,
        }
    }

    /// The landing operators' items of one kind, each with its carrier's actor index.
    fn items<T: Clone + std::fmt::Debug + 'static>(
        self,
        battle: &Battle,
        carrier: fn(&T) -> usize,
    ) -> Vec<(usize, T)> {
        battle
            .player_effect_rosters()
            .flat_map(|(effects, roster)| {
                effects
                    .seat_hooks::<T>()
                    .iter()
                    .map(move |item| (roster.start + carrier(item), item))
            })
            .filter(|&(unit, _)| self.takes(unit))
            .map(|(unit, item)| (unit, item.clone()))
            .collect()
    }
}

/// An operator that joins from the hand brings its own items, and their clocks start as it lands.
pub(super) fn land(
    battle: &mut Battle,
    unit: usize,
    input: &Value,
    data: &Value,
    character: &Character,
) -> Result<(), String> {
    let (effects, local) = battle.owner_effects_mut(unit).expect("a landing character has a seat");
    install([(local, input, character.position)], data, effects)?;
    effects.sort_hooks_by_key::<ReviveOnExit, _>(|hook| std::cmp::Reverse(hook.priority()));
    let buffs = std::mem::take(&mut effects.buffs[local]);
    put_all(battle, unit, buffs);
    let landing = Landing::Unit(unit);
    acarm137::start_costs(battle, landing);
    attributes::name_hammers(battle, landing);
    attributes::start_teas(battle, landing);
    chess_item_1_05_e_a::start(battle, landing);
    attributes::start_damage(battle, landing);
    attributes::start_timers(battle, landing);
    acarm137::start_timers(battle, landing);
    acarm147::start(battle, landing);
    acarm134::start(battle, landing);
    chess_item_6_05_e_a::start(battle, landing);
    chess_item_2_10_e_a::start(battle, landing);
    chess_item_5_08_e_a::start(battle, landing);
    chess_item_6_09_e_a::start(battle, landing);
    Ok(())
}

/// `units` are (index in the seat, input, position).
pub(super) fn install<'a>(
    units: impl IntoIterator<Item = (usize, &'a Value, &'a str)>,
    data: &Value,
    effects: &mut PlayerEffects,
) -> Result<(), String> {
    let mut copy_seq = 0;
    for (i, unit, position) in units {
        if unit["kind"] == "token" {
            continue;
        }
        for (j, item_id) in list(&unit["items"]).iter().enumerate() {
            let id = s(item_id);
            let item = &data["equipment"][id];
            if item.is_null() {
                return Err(unsupported("equipment record", id));
            }
            if !enabled(&item["active"]) {
                continue;
            }
            let behavior_id = s(&item["behavior"]);
            let special = behavior(behavior_id);
            let registered = match behavior_id {
                "eff_acarm131" | "eff_acgarm131" => {
                    Some("act3autochess_equip_acarm131_global_buff")
                }
                "eff_acarm140" => Some("act3autochess_equip_acarm140_global_buff"),
                "eff_acarm155" => Some("act1autochess_equip_acarm079_global_buff"),
                "eff_acarm040" => Some("act1vautochess_equip_acarm024_global_buff"),
                "eff_acarm049" => Some("act1autochess_equip_acarm049_global_buff"),
                _ => None,
            };
            // The spear and helmet fuse on acquisition; in battle they only add attributes.
            let stat_only = matches!(behavior_id, "eff_acarm117" | "eff_acarm118");
            if !behavior_id.is_empty()
                && special.is_none()
                && !stat_only
                && !registered
                    .is_some_and(|bb| lookup(bb).is_some() && params(&item["buffs"], bb).is_some())
            {
                return Err(unsupported("equipment", id));
            }

            let mut tag = format!("item:{id}");
            if list(&unit["items"])[..j].contains(item_id) {
                copy_seq += 1;
                tag.push_str(&format!("#{copy_seq}"));
            }
            let mut supported = special.is_some();
            for buff in list(&item["buffs"]) {
                let key = s(&buff["bbKey"]);

                if let Some(handler) = lookup(key) {
                    handler(i, &tag, key, &buff["p"], effects);
                    supported = true;
                } else if !key.is_empty() && special.is_none_or(|(bb, _)| key != bb) {
                    return Err(unsupported("equipment effect", id));
                }
            }
            if let Some((bb, handler)) = special {
                handler(i, params(&item["buffs"], bb), effects);
            }
            if (enabled(&item["hammer"])
                || params(&item["buffs"], "act1autochess_equip_acarm079_global_buff").is_some())
                && position == "MELEE"
            {
                attributes::mark_ground(i, effects);
            }
            if !supported {
                return Err(unsupported("equipment effect", id));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use simcore_model::combat::Status;

    // The statuses that status resistance shortens.
    #[test]
    fn class_status_list_status_resistable_category() {
        for status in [
            Status::Stun,
            Status::Freeze,
            Status::Fear,
            Status::Cold,
            Status::Attract,
        ] {
            assert!(status.is_status_resistible(), "{status:?}");
        }
        for status in [
            Status::Sleep,
            Status::Silence,
            Status::Palsy,
            Status::Tremble,
            Status::Groundbind,
            Status::Disarm,
            Status::Levitate,
            Status::Bind,
        ] {
            assert!(!status.is_status_resistible(), "{status:?}");
        }
    }
}
