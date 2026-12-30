//! Spawn routes: the season's and the level's records read once into typed rows, compiled against the field's grid by the
//! engine.
use crate::{
    grid::Tile,
    json::{list, number},
};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Step {
    #[default]
    Move,
    Wait,
    Disappear,
    Appear,
}

/// A place as the record writes it: row, then column. Only a route that never moves may end between tiles.
pub type Place = (f64, f64);

pub fn whole_tile(place: Option<Place>) -> Result<Tile, String> {
    let (row, col) = place.ok_or("expected tile")?;
    if row.fract() != 0. {
        return Err("bad row".into());
    }
    if col.fract() != 0. {
        return Err("bad column".into());
    }
    Ok((row as i32, col as i32))
}

#[derive(Clone, Debug, Default)]
pub struct Checkpoint {
    pub step: Step,
    pub place: Option<Place>,
    pub time: f64,
    /// Columns, then rows.
    pub reach_offset: (f64, f64),
    pub reach_distance: f64,
    pub always_check: bool,
}

#[derive(Clone, Debug, Default)]
pub struct RouteRow {
    pub fly: bool,
    pub start: Option<Place>,
    pub end: Option<Place>,
    pub checkpoints: Vec<Checkpoint>,
    pub end_offset: (f64, f64),
    pub cursor_offset: (f64, f64),
    /// How far to either side, in x and y, an enemy may enter.
    pub spawn_random: (f64, f64),
    pub visit_every_checkpoint: bool,
    pub always_check: bool,
    pub patrol: bool,
}

fn field<'a>(v: &'a Value, keys: &[&str]) -> &'a Value {
    keys.iter()
        .map(|k| &v[k])
        .find(|x| !x.is_null())
        .unwrap_or(&Value::Null)
}
fn offset(v: &Value) -> (f64, f64) {
    if v.is_null() {
        return (0., 0.);
    }
    (v["x"].as_f64().unwrap_or(0.), v["y"].as_f64().unwrap_or(0.))
}
fn any_number(v: &Value) -> f64 {
    number(v).unwrap_or(0.)
}
fn place(v: &Value) -> Option<Place> {
    match v {
        Value::Array(_) => Some((any_number(&v[0]), any_number(&v[1]))),
        Value::Object(_) => Some((
            any_number(field(v, &["row", "r"])),
            any_number(field(v, &["col", "c"])),
        )),
        _ => None,
    }
}
fn plain_place(v: &Value) -> Option<Place> {
    let [row, col] = list(v) else { return None };
    Some((row.as_f64()?, col.as_f64()?))
}

/// The tiles a straight line between two tile centres enters after the first. Through a corner it goes from tile to tile
/// without touching the two beside it.
fn tiles_between(from: Tile, to: Tile) -> Vec<Tile> {
    let (rows, cols) = ((to.0 - from.0).abs(), (to.1 - from.1).abs());
    let (down, right) = ((to.0 - from.0).signum(), (to.1 - from.1).signum());
    let (mut row, mut col) = (0, 0);
    let mut tiles = Vec::with_capacity((rows + cols) as usize);
    while (row, col) != (rows, cols) {
        // The next row border lies (2 row + 1) / (2 rows) along the line, the next column border likewise.
        let order = ((2 * row + 1) * cols).cmp(&((2 * col + 1) * rows));
        row += i32::from(order.is_le());
        col += i32::from(order.is_ge());
        tiles.push((from.0 + row * down, from.1 + col * right));
    }
    tiles
}

impl RouteRow {
    /// A route as the level or the wave table writes it: `steps`, or `checkpoints` in one of their three notations.
    pub fn from_record(v: &Value) -> Self {
        let fly = field(v, &["motion", "m"])
            .as_str()
            .is_some_and(|m| m.starts_with(['F', 'f']));
        let steps = list(&v["steps"]);
        let records = if steps.is_empty() {
            list(field(v, &["checkpoints", "cp"]))
        } else {
            steps
        };
        let mut checkpoints = Vec::with_capacity(records.len());
        let mut hidden = false;
        for cp in records {
            let (kind, pos, time) = if !steps.is_empty() {
                (
                    field(cp, &["t", "type"]),
                    place(field(cp, &["p", "pos"])),
                    any_number(field(cp, &["s", "time"])),
                )
            } else if cp.is_array() && cp[0].is_number() {
                (&Value::Null, place(cp), 0.)
            } else if cp.is_array() {
                (
                    &cp[0],
                    Some((any_number(&cp[1]), any_number(&cp[2]))),
                    any_number(&cp[3]),
                )
            } else if cp.is_object() {
                let pos = field(cp, &["pos", "position"]);
                (
                    &cp["type"],
                    place(if pos.is_null() { cp } else { pos }),
                    any_number(field(cp, &["time", "t"])),
                )
            } else {
                continue;
            };
            let name = kind.as_str().unwrap_or("MOVE").to_ascii_uppercase();
            let step = [
                ("DISAPPEAR", Step::Disappear),
                ("APPEAR", Step::Appear),
                ("WAIT", Step::Wait),
            ]
            .into_iter()
            .find(|(k, _)| name.contains(k))
            .map_or(Step::Move, |(_, step)| step);
            let mut checkpoint = Checkpoint {
                step,
                place: Some(pos.unwrap_or((0., 0.))),
                time,
                reach_offset: (0., 0.),
                reach_distance: 0.,
                always_check: false,
            };
            if hidden && step == Step::Move {
                checkpoints.push(Checkpoint {
                    step: Step::Appear,
                    time: 0.,
                    ..checkpoint.clone()
                });
            }
            if step != Step::Wait {
                hidden = step == Step::Disappear;
            }
            if step == Step::Move && cp.is_object() {
                checkpoint.reach_offset = offset(&cp["reachOffset"]);
                checkpoint.reach_distance = cp["reachDistance"].as_f64().unwrap_or(0.);
                checkpoint.always_check = cp["alwaysCheckCurrentPoint"] == true;
            }
            checkpoints.push(checkpoint);
        }
        Self {
            fly,
            start: place(field(v, &["start", "s", "startPosition"])),
            end: place(field(v, &["end", "e", "endPosition"])),
            checkpoints,
            end_offset: offset(&v["endOffset"]),
            cursor_offset: offset(&v["cursorOffset"]),
            spawn_random: place(&v["spawnRandom"]).unwrap_or_default(),
            visit_every_checkpoint: v["visitEveryCheckPoint"] == true,
            always_check: v["alwaysCheckCurrentPoint"] == true,
            patrol: false,
        }
    }

    /// The one notation `to_value` writes and content uses for the enemies it spawns itself: checkpoints
    /// `{type, pos, time}`, or `["MOVE", [row, col]]` and `["WAIT", seconds]`.
    pub fn from_value(v: &Value) -> Result<Self, String> {
        let checkpoints = list(&v["checkpoints"])
            .iter()
            .map(|cp| {
                let (kind, pos, time) = if cp.is_array() {
                    (&cp[0], &cp[1], &cp[1])
                } else {
                    (&cp["type"], &cp["pos"], &cp["time"])
                };
                let step = match kind.as_str() {
                    Some("MOVE") => Step::Move,
                    Some("WAIT") => Step::Wait,
                    Some("DISAPPEAR") => Step::Disappear,
                    Some("APPEAR") => Step::Appear,
                    _ => return Err(format!("route checkpoint {cp}")),
                };
                Ok(Checkpoint {
                    step,
                    place: plain_place(pos),
                    time: time.as_f64().unwrap_or(0.),
                    reach_offset: offset(&cp["reachOffset"]),
                    reach_distance: cp["reachDistance"].as_f64().unwrap_or(0.),
                    always_check: cp["alwaysCheckCurrentPoint"] == true,
                })
            })
            .collect::<Result<_, _>>()?;
        Ok(Self {
            fly: v["motion"] == "FLY",
            start: plain_place(&v["start"]),
            end: plain_place(&v["end"]),
            checkpoints,
            end_offset: offset(&v["endOffset"]),
            cursor_offset: offset(&v["cursorOffset"]),
            spawn_random: place(&v["spawnRandom"]).unwrap_or_default(),
            visit_every_checkpoint: v["visitEveryCheckPoint"] == true,
            always_check: v["alwaysCheckCurrentPoint"] == true,
            patrol: v["patrol"] == true,
        })
    }

    /// The tiles a flying enemy passes on this route, in order, one list for each stretch between leaving the field and
    /// coming back elsewhere. It flies straight from one point to the next and ignores the ground.
    pub fn flight(&self) -> Result<Vec<Vec<Tile>>, String> {
        let mut at = whole_tile(self.start)?;
        let mut stretches = vec![vec![at]];
        let end = Checkpoint { step: Step::Move, place: self.end, ..Default::default() };
        for point in self.checkpoints.iter().chain([&end]) {
            match point.step {
                Step::Move => {
                    let to = whole_tile(point.place)?;
                    stretches.last_mut().expect("the first stretch").extend(tiles_between(at, to));
                    at = to;
                }
                Step::Appear => {
                    at = whole_tile(point.place)?;
                    stretches.push(vec![at]);
                }
                Step::Wait | Step::Disappear => {}
            }
        }
        Ok(stretches)
    }

    pub fn to_value(&self) -> Value {
        let number = |n: f64| {
            if n.fract() == 0. {
                json!(n as i64)
            } else {
                json!(n)
            }
        };
        let pair = |p: Option<Place>| p.map_or(Value::Null, |(r, c)| json!([number(r), number(c)]));
        let offset = |(x, y): (f64, f64)| json!({"x": x, "y": y});
        let checkpoints: Vec<_> = self
            .checkpoints
            .iter()
            .map(|cp| {
                let name = match cp.step {
                    Step::Move => "MOVE",
                    Step::Wait => "WAIT",
                    Step::Disappear => "DISAPPEAR",
                    Step::Appear => "APPEAR",
                };
                let mut v = json!({"type": name, "pos": pair(cp.place), "time": number(cp.time)});
                if cp.step == Step::Move {
                    v["reachOffset"] = offset(cp.reach_offset);
                    v["reachDistance"] = json!(cp.reach_distance);
                    v["alwaysCheckCurrentPoint"] = json!(cp.always_check);
                }
                v
            })
            .collect();
        json!({
            "motion": if self.fly { "FLY" } else { "WALK" },
            "start": pair(self.start), "end": pair(self.end), "checkpoints": checkpoints,
            "endOffset": offset(self.end_offset), "cursorOffset": offset(self.cursor_offset),
            "spawnRandom": [self.spawn_random.0, self.spawn_random.1],
            "visitEveryCheckPoint": self.visit_every_checkpoint, "alwaysCheckCurrentPoint": self.always_check,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flight_enters_every_tile_its_line_crosses_and_restarts_where_it_reappears() {
        assert_eq!(tiles_between((2, 10), (5, 10)), [(3, 10), (4, 10), (5, 10)]);
        assert_eq!(tiles_between((5, 8), (2, 7)), [(4, 8), (3, 7), (2, 7)]);
        assert_eq!(tiles_between((2, 10), (5, 12)), [(3, 10), (3, 11), (4, 11), (4, 12), (5, 12)]);
        assert_eq!(tiles_between((3, 3), (3, 3)), []);
        let route = RouteRow::from_record(&json!({"motion": "FLY", "start": [2, 10], "end": [1, 9], "steps": [
            {"t": "move", "p": [2, 11]}, {"t": "disappear"}, {"t": "wait", "s": 3}, {"t": "appear", "p": [3, 9]}
        ]}));
        assert_eq!(route.flight().unwrap(), [vec![(2, 10), (2, 11)], vec![(3, 9), (2, 9), (1, 9)]]);
    }
}
