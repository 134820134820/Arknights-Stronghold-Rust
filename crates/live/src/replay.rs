use super::*;

/// A seat at the end of its preparation: everything that decides the battle to come. A team shares its leader
/// fields, so there the wave is null, as it is while the bounties are unknown. `unread` names what the seat could not
/// see: a team tactic that a later seat took.
pub(super) fn freeze(game: &Match, seat: usize, obs: &Value) -> Value {
    let p = &game.players[seat];
    let s = &game.state;
    let shared = !game.gd.is_solo() && game.gd.is_leader_round(s.round);
    let wave = if shared || obs["activeBounties"].is_null() {
        &Value::Null
    } else {
        &obs["nextEnemies"]
    };
    let hidden = game.gd.hidden_round() == Some(s.round);
    json!({"mode":s.mode_id,"map":s.stage_id,"round":s.round,"seat":p.seat,"id":p.player_id,"uidSeq":s.uid_seq,
        "boss":if hidden{Value::Null}else{obs["boss"].clone()},"hiddenBoss":if hidden{obs["boss"].clone()}else{Value::Null},
        "factions":obs["factions"].as_array().cloned().unwrap_or_default(),"disabled":s.disabled_bonds,
        "board":p.board,"hand":p.hand,"preset":p.band_id,"hp":p.lp,"funds":p.funds,"level":p.shop.level,
        "layers":p.layers,"effects":p.effects,"bounties":p.bounties,"capMin":p.deploy_cap_min,"capBonus":p.deploy_cap_bonus,
        "roundCounts":p.round,"tileOverrides":p.tile_overrides,"deviceOverrides":p.device_overrides,"wave":wave,
        "unread":if obs["activeTactics"].is_null(){json!(["activeTactics"])}else{json!([])}})
}
