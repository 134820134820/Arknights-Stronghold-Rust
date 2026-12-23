//! Static thresholds and indexes of the bonds.
use crate::{array, truthy};
use foldhash::fast::RandomState;
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};

pub enum CountMode {
    Board,
    Owned,
    Golden,
}

pub struct BondRule {
    pub id: String,
    pub core: bool,
    pub lineup_top: f64,
    pub lineup_thresholds: usize,
    pub count: CountMode,
    pub thresholds: Vec<f64>,
    downward: bool,
    maximum: Option<f64>,
}

impl BondRule {
    fn new(id: &str, row: &Value) -> Self {
        let raw_thresholds = array(&row["thresholds"]);
        Self {
            id: id.into(),
            core: truthy(&row["isCore"]),
            lineup_top: raw_thresholds.last().and_then(Value::as_f64).unwrap_or(3.),
            lineup_thresholds: raw_thresholds.len(),
            count: if row["countMode"] == "BOARD_ALL_CHESS"
                || row["thresholdTemplate"] == "count_threshold_upward_golden"
            {
                CountMode::Golden
            } else if row["countMode"] == "BOARD_AND_DECK" {
                CountMode::Owned
            } else {
                CountMode::Board
            },
            thresholds: thresholds_of(row),
            downward: row["thresholdTemplate"] == "count_threshold_downward",
            maximum: row["maxCount"].as_f64(),
        }
    }

    pub fn tier(&self, count: i32) -> usize {
        tier_from_thresholds(&self.thresholds, self.downward, self.maximum, count)
    }
}

pub struct BondRules {
    pub rules: Vec<BondRule>,
    pub active_len: usize,
    pub index: HashMap<String, usize, RandomState>,
}

impl BondRules {
    pub fn new(rows: &Value, ids: &[String], inactive: &BTreeSet<String>) -> Self {
        let mut rules: Vec<_> = ids
            .iter()
            .filter(|id| !inactive.contains(*id))
            .map(|id| BondRule::new(id, &rows[id]))
            .collect();
        let active_len = rules.len();
        rules.extend(
            ids.iter()
                .filter(|id| inactive.contains(*id))
                .map(|id| BondRule::new(id, &rows[id])),
        );
        let index = rules
            .iter()
            .enumerate()
            .map(|(i, rule)| (rule.id.clone(), i))
            .collect();
        Self {
            rules,
            active_len,
            index,
        }
    }
}

pub fn thresholds_of(bond: &Value) -> Vec<f64> {
    if !array(&bond["thresholds"]).is_empty() {
        let mut thresholds: Vec<_> = array(&bond["thresholds"])
            .iter()
            .filter_map(Value::as_f64)
            .collect();
        thresholds.sort_by(f64::total_cmp);
        thresholds
    } else {
        vec![bond["activeCount"].as_f64().unwrap_or(2.)]
    }
}

pub fn tier_for(bond: &Value, count: i32) -> usize {
    tier_from_thresholds(
        &thresholds_of(bond),
        bond["thresholdTemplate"] == "count_threshold_downward",
        bond["maxCount"].as_f64(),
        count,
    )
}

fn tier_from_thresholds(th: &[f64], downward: bool, maximum: Option<f64>, count: i32) -> usize {
    let count = f64::from(count);
    if downward {
        return usize::from(
            th.first()
                .is_some_and(|&min| count >= min && count <= maximum.unwrap_or(min)),
        );
    }
    th.iter().filter(|&&n| count >= n).count()
}
