use super::*;
use simcore_engine::engine::{Battle, Buff, DeathReason};
use simcore_model::grid::Tile;

pub(super) const CHEST: &str = "enemy_9038_achest";

#[derive(Clone, Debug)]
struct Mark {
    player: String,
    id: Option<Value>,
    tile: Tile,
    coin: f64,
}

#[derive(Debug, Default)]
struct Marks(Vec<Mark>);

#[derive(Debug)]
struct Chest {
    mark: Mark,
    tile: Tile,
    actor: Option<usize>,
    touched: bool,
}

#[derive(Debug, Default)]
struct Chests(Vec<Chest>);

pub(super) fn collect(
    player: &Value,
    mark: &Value,
    effects: &mut PlayerEffects,
) -> Result<(), String> {
    let (Some(row), Some(col)) = (mark["row"].as_i64(), mark["col"].as_i64()) else {
        return Err(unsupported("command chest location", CHEST));
    };
    let state = effects.seat_state.get_or_default::<Marks>();
    state.0.push(Mark {
        player: s(&player["playerId"]).to_owned(),
        id: mark.get("id").cloned(),
        tile: (row as i32, col as i32),
        coin: n(&mark["coin"]).trunc().max(0.),
    });
    Ok(())
}

fn deploy_chests(b: &mut Battle) {
    let marks: Vec<_> = b
        .player_effect_rosters()
        .filter_map(|(effects, _)| effects.seat_state.get::<Marks>())
        .flat_map(|marks| marks.0.iter().cloned())
        .collect();
    for mark in marks {
        let Some(tile) = b.map_player_tile(&mark.player, mark.tile) else {
            continue;
        };
        // act3autochess-v3_1 enemies.json enemy_9038_achest: name and maxHp.
        let actor = b.spawn_field_device(CHEST, "“模拟宝藏”", tile, 100.);
        if let Some(i) = actor {
            let mut buff = Buff::new("command:chest", Value::Null);
            buff.flags = json!({"untargetable":true,"invulnerable":true,"noMove":true});
            buff.persist = true;
            b.actor_mut(i).put(buff);
        }
        b.content_mut().get_or_default::<Chests>().0.push(Chest {
            mark,
            tile,
            actor,
            touched: false,
        });
    }
}

fn touch_chests(b: &mut Battle, _: f64) {
    let Some(chests) = b.content().get::<Chests>() else {
        return;
    };
    let mut touched = Vec::new();
    for (i, chest) in chests.0.iter().enumerate() {
        let Some(device) = chest.actor.filter(|_| !chest.touched) else {
            continue;
        };
        let key = (chest.tile.0 * 21 + chest.tile.1) as u16;
        if b.actors().iter().enumerate().any(|(enemy, actor)| {
            !actor.hidden
                && (!b.uses_regulation_hotfix() || !actor.is_flying())
                && b.in_enemy_list(enemy)
                && b.body_in_keys(enemy, &[key])
        }) {
            touched.push((i, device));
        }
    }
    for (i, device) in touched {
        b.content_mut().get_or_default::<Chests>().0[i].touched = true;
        b.retreat(device, DeathReason::Retreat, true, false);
    }
}

fn settle_chests(b: &mut Battle, result: &mut Value) {
    let Some(chests) = b.content_mut().get_mut::<Chests>() else {
        return;
    };
    for chest in std::mem::take(&mut chests.0) {
        let Some(pp) = result["perPlayer"].get_mut(&chest.mark.player) else {
            continue;
        };
        let standing = !chest.touched && chest.actor.is_some_and(|i| b.actors()[i].alive);
        let mut row = json!({"alive":standing || chest.actor.is_none()});
        if let Some(id) = &chest.mark.id {
            row["id"] = id.clone();
        }
        if let Some(pp) = pp.as_object_mut() {
            if standing && chest.mark.coin > 0. {
                let paid = b.add_field_coins(&chest.mark.player, chest.mark.coin);
                if b.uses_regulation_hotfix() {
                    row["paid"] = json!(paid);
                }
                let coins = pp.get("coins").and_then(number).unwrap_or(0.) + paid;
                pp.insert("coins".into(), json!(coins));
            }
            if let Some(list) = pp
                .entry("commandChests")
                .or_insert_with(|| json!([]))
                .as_array_mut()
            {
                list.push(row);
            }
        }
    }
}

pub(crate) fn install(hooks: &mut Hooks) {
    hooks.on_effect_setup.on(0, true, |battle| {
        battle
            .hooks_mut()
            .on_battle_start
            .on(0, true, deploy_chests);
        battle.hooks_mut().on_tick.on(0, false, touch_chests);
    });
    hooks.on_battle_end.on(0, false, settle_chests);
}
