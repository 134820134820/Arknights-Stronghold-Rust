//! Translate deployed pieces and effects into native combat inputs.
use crate::{
    board::parse_key,
    bonds_meta::bond_snapshot,
    match_state::Match,
    player_state::{Piece, PieceKind, PlayerState},
};
use serde_json::{Value, json};
pub(crate) fn player_battle_input(m: &Match, ps: &PlayerState) -> Value {
    let units: Vec<_> = ps
        .board_order()
        .into_iter()
        .filter_map(|(key, p)| {
            let (r, c) = parse_key(key)?;
            match p.kind {
                PieceKind::Item => None,
                PieceKind::Token => Some(json!({"uid":p.uid,"kind":"token","tokenId":p.id,
                "row":r,"col":c,"dir":p.dir(),"ownerUid":p.owner_uid})),
                PieceKind::Chess => {
                    let mut unit = chess_input(m, ps, p);
                    unit["row"] = json!(r);
                    unit["col"] = json!(c);
                    Some(unit)
                }
            }
        })
        .collect();
    let effects: Vec<_> = ps.effects.iter().filter(|e| e["battle"] != false).map(|e| json!({
        "id":e["id"],"key":e["key"],"source":e["iconKind"],"params":e["params"],"counter":e["counter"],"data":e["data"]
    })).collect();
    json!({"playerId":ps.player_id,"seat":ps.seat,"side":"L","colOffset":0,"units":units,
        "bonds":bond_snapshot(&ps.bonds),"bandId":ps.band_id,"playerEffects":effects,"deviceOverrides":ps.device_overrides})
}

pub(crate) fn chess_input(m: &Match, ps: &PlayerState, p: &Piece) -> Value {
    let mut unit = json!({"uid":p.uid,"kind":"chess","chessId":p.id,"dir":p.dir(),"items":p.items.iter().flatten().map(|i| &i.id).collect::<Vec<_>>()});
    let rec = ps.chess(&m.gd, &p.id).unwrap_or(&Value::Null);
    if let Some(pick) = ps.diy_pick_of(&p.id) {
        unit["diy"] = json!(pick);
    } else if ps.fields_stand_in(&m.gd, rec) {
        unit["standIn"] = json!(true);
    }
    apply_loadout(m, ps, rec, &mut unit);
    if let Some((potential, cultivate)) = ps.cultivation_for(&m.gd, rec) {
        unit["potential"] = json!(potential);
        unit["cultivate"] = json!(cultivate);
    }
    unit
}

/// Stand-ins use their fixed loadout. DIY units carry their choices in the nested pick.
pub(crate) fn apply_loadout(m: &Match, ps: &PlayerState, rec: &Value, unit: &mut Value) {
    if unit["standIn"] == true || unit["diy"].is_object() {
        return;
    }
    let lo = ps.loadout_for(&m.gd, rec);
    unit["skillIndex"] = lo["skillIndex"].clone();
    unit["moduleId"] = lo["moduleId"].clone();
}
