use super::*;
use simcore_match::player_state::PlayerState;
const NAMED: &[&str] = &[
    "player_id",
    "seat",
    "loadout",
    "ops",
    "stand_ins",
    "diy",
    "band_id",
    "lp",
    "funds",
    "board",
    "hand",
    "layers",
    "bonds",
    "effects",
    "bounties",
    "deploy_cap_bonus",
    "deploy_cap_min",
    "round",
    "tile_overrides",
    "device_overrides",
    "deploy_field",
    "legality_stale",
];

fn carry(p: &PlayerState) -> Value {
    let mut rest = json!(p);
    if let Some(rest) = rest.as_object_mut() {
        rest.retain(|k, _| !NAMED.contains(&k.as_str()));
    }
    rest
}

pub(super) fn freeze(game: &Match, seat: usize, obs: &Value) -> Value {
    let p = &game.players[seat];
    let s = &game.state;
    let wave = if obs["activeBounties"].is_null() {
        &Value::Null
    } else {
        &obs["nextEnemies"]
    };
    let hidden = game.gd.hidden_round() == Some(s.round);
    json!({"mode":s.mode_id,"map":s.stage_id,"round":s.round,"seat":p.seat,"id":p.player_id,"uidSeq":s.uid_seq,
        "boss":if hidden{Value::Null}else{obs["boss"].clone()},"hiddenBoss":if hidden{obs["boss"].clone()}else{Value::Null},
        "factions":obs["factions"].as_array().cloned().unwrap_or_default(),"disabled":s.disabled_bonds,
        "board":p.board,"hand":p.hand,"preset":p.band_id,"hp":s.team_lp.unwrap_or(p.lp),"funds":p.funds,"level":p.shop.level,
        "layers":p.layers,"effects":p.effects,"bounties":p.bounties,"capMin":p.deploy_cap_min,"capBonus":p.deploy_cap_bonus,
        "roundCounts":p.round,"tileOverrides":p.tile_overrides,"deviceOverrides":p.device_overrides,"wave":wave,"carry":carry(p),
        "unread":if obs["activeTactics"].is_null(){json!(["activeTactics"])}else{json!([])}})
}
