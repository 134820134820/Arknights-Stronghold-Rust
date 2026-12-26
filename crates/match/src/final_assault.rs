use crate::{gamedata::GameData, player_state::PlayerState, shuffle};
use simcore_model::rng::Rng;
use std::collections::BTreeMap;

const BOSS_POOL_MIN_HP: f64 = 1.;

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
    // The leader health multiplier is 1 in this season.
    gd.boss_pool_hp(boss_id, alive_count)
}

pub struct SharedBossPool {
    pub max_hp: f64,
    pub hp: f64,
    pub by_player: BTreeMap<String, f64>,
}

impl SharedBossPool {
    pub fn new(hp: f64) -> Self {
        let max_hp = if hp < BOSS_POOL_MIN_HP {
            BOSS_POOL_MIN_HP
        } else {
            hp
        };
        Self {
            max_hp,
            hp: max_hp,
            by_player: BTreeMap::new(),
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
        dealt
    }
}

/// Activated layers and team life that the hidden round requires.
pub fn hidden_limits(gd: &GameData) -> (f64, f64) {
    let hc = gd.hidden_core();
    let threshold = if gd.is_solo() { "single" } else { "multi" };
    (
        crate::num(&hc[threshold], f64::NAN),
        crate::num(&hc["minTeamLpExclusive"], f64::NAN),
    )
}

pub fn hidden_eligible(
    gd: &GameData,
    (layers, life): (f64, f64),
    layer_sum: f64,
    team_lp: f64,
) -> bool {
    gd.hidden_round().is_some()
        && crate::array(&gd.hidden_core()["difficulties"])
            .iter()
            .any(|d| d == gd.difficulty().as_ref())
        && layer_sum > layers
        && team_lp > life
}
