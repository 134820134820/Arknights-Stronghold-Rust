use crate::{
    board::{BOARD_ROWS_ABOVE_BOSS, BOSS_MIRROR_COL, DEFAULT_DIR},
    gamedata::GameData,
    player_state::PlayerState,
    shuffle,
};
use serde_json::Value;
use simcore_model::rng::Rng;
use std::collections::BTreeMap;

pub const BOSS_HIT_STEPS: [f64; 3] = [0.2, 0.5, 0.8];
const BOSS_POOL_MIN_HP: f64 = 1.;

pub fn boss_field_placement(
    side: &str,
    row: i32,
    col: i32,
    dir: &Value,
) -> (i32, i32, &'static str) {
    let dir = match dir
        .as_str()
        .map(|s| s.trim().to_ascii_uppercase())
        .as_deref()
    {
        Some("UP") => "UP",
        Some("DOWN") => "DOWN",
        Some("LEFT") => "LEFT",
        _ if dir.as_f64().is_some_and(|n| n < 0.) => "LEFT",
        _ => DEFAULT_DIR,
    };
    let row = if row >= BOARD_ROWS_ABOVE_BOSS {
        row - BOARD_ROWS_ABOVE_BOSS
    } else {
        row
    };
    if side == "R" {
        let mirrored = match dir {
            "RIGHT" => "LEFT",
            "LEFT" => "RIGHT",
            d => d,
        };
        (row, BOSS_MIRROR_COL - col, mirrored)
    } else {
        (row, col, dir)
    }
}

pub fn boss_pair_salt(gd: &GameData, round: i32) -> String {
    if gd.hidden_round() == Some(round) && round != gd.boss_round() {
        format!("boss-pairs:{round}")
    } else {
        "boss-pairs".into()
    }
}

pub fn pair_players<'a>(
    alive: &[&'a PlayerState],
    rng: &mut Rng,
    previous: Option<&[Vec<String>]>,
) -> Vec<Vec<&'a PlayerState>> {
    let mut sorted = alive.to_vec();
    sorted.sort_by_key(|p| p.seat);
    let mut groups = Vec::new();
    let mut singles = Vec::new();
    if let Some(previous) = previous {
        for ids in previous {
            let mut group = Vec::new();
            for id in ids {
                if let Some(i) = sorted.iter().position(|p| p.player_id == *id) {
                    group.push(sorted.remove(i));
                }
            }
            if group.len() == 2 {
                groups.push(group);
            } else {
                singles.extend(group);
            }
        }
        singles.extend(sorted);
    } else {
        shuffle(rng, &mut sorted);
        singles = sorted;
    }
    groups.extend(singles.chunks(2).map(<[_]>::to_vec));
    groups
}

pub fn boss_pool_hp(gd: &GameData, boss_id: &str, alive_count: Option<f64>) -> f64 {
    // GameData::boss_hp_mul is fixed at 1 in this season.
    gd.boss_pool_hp(boss_id, alive_count)
}

/// The caller handles callback errors. Credited damage is already committed.
pub type HitCallback<'a> = &'a mut (dyn FnMut(Option<&str>, f64) -> Result<(), String> + Send);

pub struct SharedBossPool<'a> {
    pub max_hp: f64,
    pub hp: f64,
    pub by_player: BTreeMap<String, f64>,
    on_hit: Option<HitCallback<'a>>,
}

impl<'a> SharedBossPool<'a> {
    pub fn new(hp: f64, on_hit: Option<HitCallback<'a>>) -> Self {
        let max_hp = if hp < BOSS_POOL_MIN_HP {
            BOSS_POOL_MIN_HP
        } else {
            hp
        };
        Self {
            max_hp,
            hp: max_hp,
            by_player: BTreeMap::new(),
            on_hit,
        }
    }

    pub fn damage(&mut self, player_id: Option<&str>, amount: f64) -> f64 {
        if !amount.is_finite() || amount <= 0. || self.hp <= 0. {
            return 0.;
        }
        let dealt = if self.hp - amount < BOSS_POOL_MIN_HP {
            self.hp
        } else {
            amount
        };
        self.hp -= dealt;
        if let Some(id) = player_id {
            *self.by_player.entry(id.to_owned()).or_default() += dealt;
        }
        if let Some(on_hit) = &mut self.on_hit {
            let _ = on_hit(player_id, dealt);
        }
        dealt
    }
}

pub fn hidden_eligible(gd: &GameData, layer_sum: f64, team_lp: f64) -> bool {
    let hc = gd.hidden_core();
    let threshold = if gd.is_solo() { "single" } else { "multi" };
    gd.hidden_round().is_some()
        && crate::array(&hc["difficulties"])
            .iter()
            .any(|d| d == gd.difficulty().as_ref())
        && layer_sum > crate::num(&hc[threshold], f64::NAN)
        && team_lp > crate::num(&hc["minTeamLpExclusive"], f64::NAN)
}

/// A takeover replays the already-acknowledged prefix before crediting the live pool.
pub struct CreditPool<'pool, 'hit> {
    pool: &'pool mut SharedBossPool<'hit>,
    acked: f64,
    pub acked_by: BTreeMap<String, f64>,
    cum: f64,
    on_credit: Option<HitCallback<'pool>>,
}

impl<'pool, 'hit> CreditPool<'pool, 'hit> {
    pub fn new(
        pool: &'pool mut SharedBossPool<'hit>,
        acked: f64,
        acked_by: BTreeMap<String, f64>,
        on_credit: Option<HitCallback<'pool>>,
    ) -> Self {
        Self {
            pool,
            acked: acked.max(0.),
            acked_by,
            cum: 0.,
            on_credit,
        }
    }

    pub fn hp(&self) -> f64 {
        self.pool.hp
    }

    pub fn set_hp(&mut self, _hp: f64) {
        // A fallback write to the wrapper cannot change the real pool.
    }

    pub fn max_hp(&self) -> f64 {
        self.pool.max_hp
    }

    pub fn damage(&mut self, player_id: Option<&str>, amount: f64) -> f64 {
        if !amount.is_finite() || amount <= 0. {
            return 0.;
        }
        let before = self.cum;
        self.cum += amount;
        let credit = (self.cum - before.max(self.acked)).max(0.);
        if credit <= 0. {
            return 0.;
        }
        let dealt = self.pool.damage(player_id, credit);
        if dealt > 0.
            && let Some(on_credit) = &mut self.on_credit
        {
            let _ = on_credit(player_id, dealt);
        }
        dealt
    }
}
