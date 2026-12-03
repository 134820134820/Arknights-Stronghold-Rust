use super::*;

pub(super) mod shadow;

type Handler = fn(usize, &str, &str, &Value, &mut PlayerEffects);

include!(concat!(env!("OUT_DIR"), "/equipment.rs"));

type Behavior = fn(usize, Option<&Value>, &mut PlayerEffects);

fn status_resistable(status: simcore_model::combat::Status) -> bool {
    use simcore_model::combat::Status;
    matches!(
        status,
        Status::Stun
            | Status::Freeze
            | Status::Fear
            | Status::Cold
            | Status::Attract
            | Status::Groundbind
    )
}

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

pub(super) fn install(
    player_units: &[Value],
    data: &Value,
    positions: &[&str],
    effects: &mut PlayerEffects,
) -> Result<(), String> {
    let mut copy_seq = 0;
    for (i, unit) in player_units.iter().enumerate() {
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
            // The season's spear and helmet fuse on acquisition. The older set uses a separate buff.
            let stat_only = match behavior_id {
                "eff_acarm117" => Some("act2autochess_equip_acarm117_global_buff"),
                "eff_acarm118" => Some("act2autochess_equip_acarm118_global_buff"),
                _ => None,
            }
            .is_some_and(|key| params(&item["buffs"], key).is_none());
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
                && positions[i] == "MELEE"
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
    use super::*;
    use simcore_model::combat::Status;

    #[test]
    fn class_status_list_status_resistable_category() {
        for status in [
            Status::Stun,
            Status::Freeze,
            Status::Fear,
            Status::Cold,
            Status::Attract,
            Status::Groundbind,
        ] {
            assert!(status_resistable(status), "{status:?}");
        }
        for status in [
            Status::Sleep,
            Status::Silence,
            Status::Palsy,
            Status::Tremble,
            Status::Disarm,
            Status::Levitate,
            Status::Bind,
        ] {
            assert!(!status_resistable(status), "{status:?}");
        }
    }
}
