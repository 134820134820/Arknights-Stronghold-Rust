use crate::{
    bonds_meta::{BondStates, compute_bonds},
    gamedata::GameData,
    player::{
        common::{HAND_SIZE, TEMP_SIZE},
        diy::DiyStock,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PieceKind {
    Chess,
    Item,
    Token,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Piece {
    pub uid: u64,
    pub kind: PieceKind,
    pub id: String,
    pub pool_copies: i32,
    pub bought_round: i32,
    pub meta: Map<String, Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub items: Option<Vec<Piece>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_uid: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Piece {
    pub fn dir(&self) -> &str {
        self.dir.as_deref().unwrap_or(crate::board::DEFAULT_DIR)
    }

    pub fn count(&self) -> i32 {
        self.count.filter(|&n| n != 0).unwrap_or(1)
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Shop {
    pub level: i32,
    pub upgrade_price: Value,
    pub slots: Vec<Value>,
    pub frozen: bool,
    pub free_refreshes: i32,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerState {
    pub player_id: String,
    pub seat: i32,
    pub left: bool,
    pub alive: bool,
    pub lp: f64,
    pub band_id: Option<String>,
    pub command: Value,
    pub command_marks: Vec<Value>,
    pub command_drafts: Vec<Value>,
    pub command_discounts: Vec<Value>,
    pub funds: f64,
    pub pending_funds: f64,
    pub ready: bool,
    pub info_ready: bool,
    pub loadout: Map<String, Value>,
    pub ops: Map<String, Value>,
    pub stand_ins: Vec<String>,
    #[serde(rename = "_standInSet")]
    pub stand_in_set: Vec<String>,
    pub diy: Map<String, Value>,
    pub diy_stock: DiyStock,
    pub diy_banned: Vec<String>,
    pub diy_bring: Option<Vec<String>>,
    pub shop: Shop,
    pub offers: Vec<Value>,
    pub hand: Vec<Option<Piece>>,
    pub temp: Vec<Option<Piece>>,
    pub preps_ended: i32,
    #[serde(rename = "_tempDue")]
    pub temp_due: Vec<(u64, i32)>,
    pub board: Vec<(String, Piece)>,
    pub layers: BTreeMap<String, f64>,
    pub bonds: BondStates,
    pub pending_layer_gains: Option<BTreeMap<String, f64>>,
    /// The temporary layers the player's own battle ended with, carried into its 联防 battle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_temp_layers: Option<BTreeMap<String, f64>>,
    pub bond_count_bonus: BTreeMap<String, f64>,
    pub effects: Vec<Value>,
    pub bounties: Vec<Value>,
    pub personal_choice: Value,
    pub counters: Map<String, Value>,
    pub round: Map<String, Value>,
    pub deploy_cap_bonus: i32,
    pub deploy_cap_min: i32,
    pub device_overrides: Value,
    pub tile_overrides: Value,
    pub stats: Map<String, Value>,
    pub eliminated_round: Option<i32>,
    pub credited_kills: f64,
    pub lp_at_final: Option<f64>,
    pub last_result: Value,
    #[serde(rename = "_legalityStale")]
    pub legality_stale: bool,
    #[serde(
        rename = "_deployField",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub deploy_field: Option<String>,
    #[serde(skip)]
    pub box_seed: u64,
    #[serde(skip)]
    pub diy_records: std::sync::Arc<BTreeMap<String, Value>>,

    #[serde(flatten)]
    pub deferred: Map<String, Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Seat {
    pub player_id: String,
    pub seat: i32,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub loadout: Value,
    #[serde(default)]
    pub ops: Value,
    #[serde(default)]
    pub not_owned: Value,
    #[serde(default)]
    pub diy: Value,
}

impl PlayerState {
    pub fn new(
        gd: &GameData,
        seat: Seat,
        rules: &Value,
        kitted: Option<&std::collections::BTreeSet<String>>,
    ) -> Result<Self, String> {
        let mut ps = Self {
            player_id: seat.player_id,
            seat: seat.seat,
            left: false,
            alive: true,
            lp: 0.,
            band_id: None,
            command: Value::Null,
            command_marks: vec![],
            command_drafts: vec![],
            command_discounts: vec![],
            funds: 0.,
            pending_funds: 0.,
            ready: false,
            info_ready: false,
            loadout: Map::new(),
            ops: Map::new(),
            stand_ins: vec![],
            stand_in_set: vec![],
            diy: Map::new(),
            diy_stock: DiyStock::default(),
            diy_banned: vec![],
            diy_bring: None,
            shop: Shop {
                level: 1,
                upgrade_price: json!(gd.upgrade_base(1).unwrap_or(0.)),
                slots: vec![],
                frozen: false,
                free_refreshes: 0,
                extra: Map::new(),
            },
            offers: vec![],
            hand: vec![None; HAND_SIZE],
            temp: vec![None; TEMP_SIZE],
            preps_ended: 0,
            temp_due: vec![],
            board: vec![],
            layers: BTreeMap::new(),
            bonds: BTreeMap::new(),
            pending_layer_gains: None,
            pending_temp_layers: None,
            bond_count_bonus: BTreeMap::new(),
            effects: vec![],
            bounties: vec![],
            personal_choice: Value::Null,
            counters: Map::new(),
            round: ["refreshes", "buys", "sells", "spent", "gainedChess", "arts"]
                .into_iter()
                .map(|k| (k.into(), json!(0)))
                .collect(),
            deploy_cap_bonus: 0,
            deploy_cap_min: 0,
            device_overrides: json!({}),
            tile_overrides: json!({}),
            stats: [
                "dmgDealt",
                "kills",
                "leaks",
                "gold",
                "refreshes",
                "merges",
                "itemMerges",
                "itemsEquipped",
                "bossDamage",
                "lpLost",
                "buys",
                "sells",
                "perfectRounds",
                "fundsGained",
                "healing",
                "perfectStreak",
            ]
            .into_iter()
            .map(|k| (k.into(), json!(0)))
            .collect(),
            eliminated_round: None,
            credited_kills: 0.,
            lp_at_final: None,
            last_result: Value::Null,
            legality_stale: false,
            deploy_field: None,
            box_seed: 0,
            diy_records: Default::default(),
            deferred: Map::new(),
        };
        if let Some(name) = seat.name {
            ps.deferred.insert("name".into(), json!(name));
        }
        if !ps.set_loadout(gd, &seat.loadout, Some(&seat.ops), false) {
            return Err(format!("invalid loadout for {}", ps.player_id));
        }
        if !seat.not_owned.is_null() && !ps.set_not_owned(gd, &seat.not_owned) {
            return Err(format!("invalid notOwned for {}", ps.player_id));
        }
        if !seat.diy.is_null()
            && (!ps.set_diy(gd, &seat.diy, kitted)
                || seat.diy.as_object().is_none_or(|slots| {
                    slots
                        .iter()
                        .any(|(id, pick)| !pick.is_null() && !ps.diy.contains_key(id))
                }))
        {
            return Err(format!("invalid DIY roster for {}", ps.player_id));
        }
        ps.bonds = compute_bonds(gd, &ps, rules);
        Ok(ps)
    }
}
