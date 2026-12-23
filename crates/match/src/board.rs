use crate::{array, entries, int, truthy};
use serde_json::Value;
use simcore_model::grid::{Tile, rotate_offset};
use std::collections::HashSet;

// The normal deployment field: first and last row, first and last column.
pub const FIELD: [i32; 4] = [9, 12, 2, 10];
pub const BOARD_ROWS_ABOVE_BOSS: i32 = 7;
pub const BOSS_MIRROR_COL: i32 = 20;
pub const DEPLOY_FIELDS: [&str; 3] = ["normal", "bossL", "bossR"];
pub const DEFAULT_DIR: &str = "RIGHT";

pub fn tile_key((r, c): Tile) -> String {
    format!("{r},{c}")
}
pub fn parse_key(key: &str) -> Option<Tile> {
    let mut parts = key.split(',');
    let parse = |s: &str| -> Option<i32> {
        let s = s.trim();
        let n: f64 = if s.is_empty() { 0. } else { s.parse().ok()? };
        (n.fract() == 0. && n >= i32::MIN as f64 && n <= i32::MAX as f64).then_some(n as i32)
    };
    Some((parse(parts.next()?)?, parse(parts.next()?)?))
}
pub fn parse_dir(dir: &Value) -> Option<&str> {
    match dir {
        Value::Null => Some(DEFAULT_DIR),
        Value::String(d) if ["UP", "RIGHT", "DOWN", "LEFT"].contains(&d.as_str()) => Some(d),
        _ => None,
    }
}
pub fn in_field((r, c): Tile) -> bool {
    let [r0, r1, c0, c1] = FIELD;
    (r0..=r1).contains(&r) && (c0..=c1).contains(&c)
}
fn field_of(field: &str) -> &str {
    if DEPLOY_FIELDS.contains(&field) {
        field
    } else {
        "normal"
    }
}
pub fn field_tile(field: &str, (r, c): Tile) -> Tile {
    match field_of(field) {
        "bossL" => (r - BOARD_ROWS_ABOVE_BOSS, c),
        "bossR" => (r - BOARD_ROWS_ABOVE_BOSS, BOSS_MIRROR_COL - c),
        _ => (r, c),
    }
}
pub fn board_tile_of(field: &str, (r, c): Tile) -> Tile {
    match field_of(field) {
        "bossL" => (r + BOARD_ROWS_ABOVE_BOSS, c),
        "bossR" => (r + BOARD_ROWS_ABOVE_BOSS, BOSS_MIRROR_COL - c),
        _ => (r, c),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Position {
    Melee,
    Ranged,
    All,
    High,
}
impl Position {
    /// Ground and ranged-only are tile types. A ranged operator can use either.
    pub fn tile_types(self) -> &'static [Position] {
        use Position::*;
        match self {
            Melee => &[Melee],
            High => &[Ranged],
            Ranged | All => &[Melee, Ranged],
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Melee => "melee",
            Self::Ranged => "ranged",
            Self::All => "all",
            Self::High => "high",
        }
    }
}
pub type DeployMap = Vec<(Tile, Position)>;

pub(crate) fn stage_tile(stage: &Value, (row, col): Tile) -> &Value {
    let line = &stage["rows"][row as usize];
    if let Some(glyph) = line.as_str().and_then(|s| s.chars().nth(col as usize)) {
        return &stage["tiles"][glyph.to_string()];
    }
    let tile = &line[col as usize];
    if let Some(i) = tile.as_u64() {
        &stage["tiles"][i as usize]
    } else if let Some(s) = tile.as_str() {
        &stage["tiles"][s]
    } else {
        &Value::Null
    }
}

pub fn build_deploy_map(
    stage: Option<&Value>,
    device_overrides: &Value,
    tile_overrides: &Value,
    field: &str,
) -> DeployMap {
    let mut map = Vec::new();
    let mut prep_slots = Vec::new();
    let [r0, r1, c0, c1] = FIELD;
    for r in r0..=r1 {
        for c in c0..=c1 {
            let (sr, sc) = field_tile(field, (r, c));
            let cls = match stage {
                Some(stage) => {
                    let tile = stage_tile(stage, (sr, sc));
                    if simcore_model::grid::prep_slot(tile["tileKey"].as_str()) {
                        prep_slots.push((r, c));
                        continue;
                    }
                    match (tile["height"].as_str(), tile["buildable"].as_str()) {
                        (Some("LOW"), Some("ALL" | "MELEE")) => Some(Position::Melee),
                        (Some("HIGH"), Some("ALL" | "RANGED")) | (Some("LOW"), Some("RANGED")) => {
                            Some(Position::Ranged)
                        }
                        _ => None,
                    }
                }
                None if c != 9 => Some(Position::Melee),
                None => None,
            };
            if let Some(position) = cls {
                map.push(((r, c), position));
            }
        }
    }
    let mut set = |tile, position| {
        if prep_slots.contains(&tile) {
            return;
        }
        let idx = map.iter().position(|&(old, _)| old == tile);
        match (idx, position) {
            (Some(i), Some(p)) => map[i].1 = p,
            (Some(i), None) => {
                map.remove(i);
            }
            (None, Some(p)) => map.push((tile, p)),
            (None, None) => {}
        }
    };
    if let Some(stage) = stage {
        for d in array(&stage["devices"]) {
            let (Some(r), Some(c)) = (int(&d["pos"][0]), int(&d["pos"][1])) else {
                continue;
            };
            let tile = board_tile_of(field, (r, c));
            if !in_field(tile) {
                continue;
            }
            let active = d["alias"]
                .as_str()
                .and_then(|alias| device_overrides.get(alias))
                .map(truthy)
                .or_else(|| d["active"].as_bool())
                .unwrap_or_else(|| !truthy(&d["hidden"]));
            if !active {
                continue;
            }
            match d["role"].as_str() {
                Some("crate" | "mound") => set(tile, None),
                Some("platform") => set(tile, Some(Position::Ranged)),
                Some("waterPlatform") => set(tile, Some(Position::Melee)),
                _ => {}
            }
        }
    }
    for (key, v) in entries(tile_overrides) {
        let Some(tile) = parse_key(key).filter(|&tile| in_field(tile)) else {
            continue;
        };
        match v.as_str() {
            Some("melee") => set(tile, Some(Position::Melee)),
            Some("ranged") => set(tile, Some(Position::Ranged)),
            Some("none") => set(tile, None),
            _ => {}
        }
    }
    map
}

pub fn position_class(rec: &Value) -> Position {
    // Only the base trait text is checked; localized records carry the explicit flag instead.
    if rec["rangedTilesOnly"] == true {
        return Position::High;
    }
    let trait_rec = if truthy(&rec["traitBase"]) {
        &rec["traitBase"]
    } else {
        &rec["trait"]
    };
    if rec["position"] == "MELEE"
        && (rec["placeOnRanged"] == true
            || trait_rec["desc"]
                .as_str()
                .is_some_and(|s| s.contains("可以放置于远程位")))
    {
        return Position::All;
    }
    base_position_class(rec)
}
pub fn place_class(rec: &Value, field_record: Option<&Value>) -> Position {
    position_class(
        field_record
            .filter(|_| truthy(&rec["chessId"]))
            .unwrap_or(rec),
    )
}
pub fn base_position_class(rec: &Value) -> Position {
    match rec["position"]
        .as_str()
        .map(str::to_ascii_uppercase)
        .as_deref()
    {
        Some("MELEE") => Position::Melee,
        Some("RANGED") => Position::Ranged,
        _ => Position::All,
    }
}
pub fn can_place(map: &DeployMap, pos: Position, tile: Tile) -> bool {
    in_field(tile)
        && map
            .iter()
            .any(|&(at, cls)| at == tile && pos.tile_types().contains(&cls))
}
pub fn owner_range_keys(grid: &[Tile], (r, c): Tile, dir: &str) -> Vec<Tile> {
    let mut seen = HashSet::new();
    grid.iter()
        .map(|&offset| {
            let (dr, dc) = rotate_offset(offset, dir);
            (r + dr, c + dc)
        })
        .filter(|tile| seen.insert(*tile))
        .collect()
}
pub fn legal_tiles(map: &DeployMap, pos: Position) -> Vec<Tile> {
    let [r0, r1, c0, c1] = FIELD;
    (r0..=r1)
        .rev()
        .flat_map(|r| (c0..=c1).map(move |c| (r, c)))
        .filter(|&tile| can_place(map, pos, tile))
        .collect()
}
pub fn board_order<P>(board: &[(Tile, P)]) -> Vec<&(Tile, P)> {
    let mut cells: Vec<_> = board.iter().collect();
    cells.sort_by_key(|&&((r, c), _)| (std::cmp::Reverse(r), c));
    cells
}
// Of the legal tiles, a copy with equipment wins over a bare one, then the greatest (row, column).
pub fn merge_tile<P>(
    tiles: &[(Tile, bool, P)],
    mut legal: impl FnMut(Tile) -> bool,
) -> Option<&(Tile, bool, P)> {
    tiles
        .iter()
        .filter(|&&(tile, _, _)| in_field(tile) && legal(tile))
        .max_by_key(|&&(tile, equipped, _)| (equipped, tile))
}
pub fn free_slot<T>(slots: &[Option<T>]) -> Option<usize> {
    slots.iter().rposition(Option::is_none)
}
pub fn count_free<T>(slots: &[Option<T>]) -> usize {
    slots.iter().filter(|slot| slot.is_none()).count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_merge_keeps_the_highest_legal_position_and_its_facing() {
        let tiles = [
            ((10, 5), false, "DOWN"),
            ((9, 6), false, "LEFT"),
            ((10, 4), false, "RIGHT"),
        ];
        assert_eq!(merge_tile(&tiles, |_| true), Some(&tiles[0]));
        assert_eq!(merge_tile(&tiles, |at| at != (10, 5)), Some(&tiles[2]));
    }

    #[test]
    fn ranged_operators_are_not_restricted_to_ranged_tiles() {
        use Position::*;
        let map = vec![((10, 5), Melee), ((10, 6), Ranged)];
        for (unit, ground, high) in [
            (Melee, true, false),
            (Ranged, true, true),
            (High, false, true),
            (All, true, true),
        ] {
            assert_eq!(can_place(&map, unit, (10, 5)), ground);
            assert_eq!(can_place(&map, unit, (10, 6)), high);
            assert!(!can_place(&map, unit, (10, 7)));
        }
    }

    #[test]
    fn boss_candidates_exclude_prep_slots_even_with_overrides() {
        let stage = json!({
            "rows": ["", "", "##hab"],
            "tiles": {
                "h": {"height":"HIGH","buildable":"RANGED","tileKey":"tile_wall"},
                "a": {"height":"HIGH","buildable":"ALL","tileKey":"tile_achand"},
                "b": {"height":"HIGH","buildable":"ALL","tileKey":"tile_acbag"}
            },
            "devices": [{"pos":[2,3],"role":"platform","active":true}]
        });
        let map = build_deploy_map(Some(&stage), &Value::Null, &json!({"9,4":"melee"}), "bossL");
        assert_eq!(legal_tiles(&map, Position::All), [(9, 2)]);
    }
}
