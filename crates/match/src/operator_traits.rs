use crate::{
    array,
    bonds_meta::piece_bonds_for_record,
    dsl_meta::{DslError, Handler, compile_dsl_meta},
    entries,
    gamedata::GameData,
    player::diy::{DiyPick, diy_record},
    player_state::{Piece, PieceKind, PlayerState},
    truthy,
};
use serde_json::{Map, Value, json};
use std::{borrow::Cow, collections::BTreeMap};

fn traits_of(gd: &GameData) -> impl Iterator<Item = &Value> {
    entries(&gd.raw()["garrisons"])
        .map(|(_, g)| g)
        .filter(|g| g["operatorTrait"].is_object())
}

pub fn has_trait_for(gd: &GameData, char_id: &str) -> bool {
    traits_of(gd).any(|g| g["operatorTrait"]["charId"] == char_id)
}

pub fn operator_trait_layer_allowance(gd: &GameData, player: &Value) -> BTreeMap<String, f64> {
    fn visit(node: &Value, own: &[&str], out: &mut BTreeMap<String, f64>) {
        if let Some(bond) = node["layers"]["bond"].as_str() {
            let cap = node["layers"]["maxPerBattle"]
                .as_f64()
                .unwrap_or(f64::INFINITY);
            if bond == "selfActive" {
                for &id in own {
                    *out.entry(id.to_owned()).or_default() += cap;
                }
            } else {
                *out.entry(bond.into()).or_default() += cap;
            }
        }
        for child in array(node).iter().chain(entries(node).map(|(_, v)| v)) {
            visit(child, own, out);
        }
    }
    let mut out = BTreeMap::new();
    for unit in array(&player["units"])
        .iter()
        .filter(|u| u["kind"] != "token")
    {
        let Some(id) = unit["chessId"].as_str() else {
            continue;
        };
        let rec = if unit["standIn"] == true {
            gd.stand_in(id).map(Cow::Owned)
        } else if unit["diy"].is_object() && gd.chess(id).is_some_and(|r| r["isDiy"] == true) {
            serde_json::from_value::<DiyPick>(unit["diy"].clone())
                .ok()
                .and_then(|p| diy_record(gd, id, &p, false))
                .map(Cow::Owned)
        } else {
            gd.chess(id).map(Cow::Borrowed)
        };
        let Some(rec) = rec else {
            continue;
        };
        let piece = Piece {
            uid: 0,
            kind: PieceKind::Chess,
            id: id.into(),
            pool_copies: 0,
            bought_round: 0,
            meta: Map::new(),
            items: Some(
                array(&unit["items"])
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|id| Piece {
                        uid: 0,
                        kind: PieceKind::Item,
                        id: id.into(),
                        pool_copies: 0,
                        bought_round: 0,
                        meta: Map::new(),
                        items: None,
                        count: None,
                        owner_uid: None,
                        dir: None,
                        extra: Map::new(),
                    })
                    .collect(),
            ),
            count: None,
            owner_uid: None,
            dir: None,
            extra: Map::new(),
        };
        let own = piece_bonds_for_record(gd, Some(&rec), &piece, &Value::Null);
        for g in traits_of(gd) {
            let tr = &g["operatorTrait"];
            if tr["charId"] == rec["charId"] && tr["elite"] == truthy(&rec["isGolden"]) {
                visit(&tr["spec"]["talents"], &own, &mut out);
            }
        }
    }
    out
}

pub fn requires_trait_layer_authority(gd: &GameData, spec: &Value) -> bool {
    spec["flags"]["layerGainsEnabled"] != false
        && array(&spec["players"])
            .iter()
            .any(|p| !operator_trait_layer_allowance(gd, p).is_empty())
}

fn event(hook: &str) -> Option<&'static str> {
    Some(match hook {
        "onGain" | "onTraitGain" => "gain",
        "onTraitDeploy" => "deploy",
        "onRoundStart" => "roundStart",
        "onBuy" => "buy",
        "onSold" => "sell",
        "onMerge" => "merge",
        "onLevelUp" => "levelUp",
        "onBattleResult" => "battleResult",
        _ => return None,
    })
}

pub fn operator_trait_handler(tr: &Value, hook: &str) -> Result<Option<Handler>, DslError> {
    let mut on = Vec::new();
    for row in array(&tr["spec"]["meta"]["on"])
        .iter()
        .filter(|r| event(hook).is_some_and(|s| r["when"] == s))
    {
        let mut row = row.clone();
        row["when"] = json!("roundStart");
        let mut actions = Vec::new();
        for action in array(&row["do"]) {
            if let Some(item) = action.get("gainItem") {
                let count = item["count"].as_u64().unwrap_or(1);
                actions.extend((0..count).map(|_| json!({"gainItem":{"item":item["item"]}})));
            } else {
                actions.push(action.clone());
            }
        }
        row["do"] = json!(actions);
        on.push(row);
    }
    if on.is_empty() {
        return Ok(None);
    }
    compile_dsl_meta(
        &json!({"dsl":1,"meta":{"on":on}}),
        tr["pluginId"].as_str().unwrap_or_default(),
    )
    .map(Some)
}

pub fn dispatch_operator_traits<'a>(
    gd: &'a GameData,
    ps: &'a PlayerState,
    hook: &str,
    piece: Option<&'a Piece>,
    mut call: impl FnMut(&str, &Value, &Piece, Option<Handler>),
) -> Result<(), DslError> {
    if event(hook).is_none() || hook == "onGain" || !ps.alive {
        return Ok(());
    }
    let pieces: Vec<_> = if matches!(hook, "onTraitGain" | "onTraitDeploy") {
        piece.into_iter().collect()
    } else {
        ps.all_chess()
    };
    let mut holders = BTreeMap::new();
    for p in pieces.into_iter().filter(|p| p.kind == PieceKind::Chess) {
        let Some(rec) = ps.chess(gd, &p.id) else {
            continue;
        };
        let id = rec["charId"].as_str();
        if truthy(&rec["isGolden"]) || !holders.contains_key(&id) {
            holders.insert(id, (p, rec));
        }
    }
    if hook == "onSold"
        && let Some(p) = piece.filter(|p| p.kind == PieceKind::Chess)
        && let Some(rec) = ps.chess(gd, &p.id)
    {
        holders.insert(rec["charId"].as_str(), (p, rec));
    }
    for g in traits_of(gd) {
        let tr = &g["operatorTrait"];
        let Some((p, rec)) = holders.get(&tr["charId"].as_str()) else {
            continue;
        };
        if tr["elite"] == truthy(&rec["isGolden"]) {
            let key = format!("trait:{}", g["garrisonId"].as_str().unwrap_or_default());
            call(&key, g, p, operator_trait_handler(tr, hook)?);
        }
    }
    Ok(())
}
