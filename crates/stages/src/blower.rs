use super::*;
use simcore_model::{json::tile, math::hypot};

const AIRFLOW: &str = "terrain:airflow";

#[derive(Clone, Copy)]
struct Flow {
    /// x and y component of the direction in world coordinates.
    direction: (f64, f64),
    /// Equal, opposite, and perpendicular.
    atk: [f64; 3],
    movement: [f64; 2],
}

struct Blower([Option<Flow>; TILES]);

#[derive(Debug, Default)]
struct BlowerState {
    air_atk: f64,
    air_mul: Option<f64>,
    /// The held multiplier comes from the equal-direction branch (MOVE_SPEED MULTIPLIER, not FINAL_SCALER).
    air_equal: bool,
    air_xy: Option<(f64, f64)>,
}

fn direction(value: &str) -> Option<(f64, f64)> {
    Some(match value {
        "UP" => (0., 1.),
        "RIGHT" => (1., 0.),
        "DOWN" => (0., -1.),
        "LEFT" => (-1., 0.),
        _ => return None,
    })
}

fn cells(owners: DeviceOwners, data: &Value, grid: &Grid) -> [Option<Flow>; TILES] {
    let devices = list(&data["devices"]);
    let special = &data["stageSpecial"];
    let mut flow = [None; TILES];
    for dev in devices {
        if dev["role"] != "blower" || !device_active(owners, dev) {
            continue;
        }
        let raw = &dev["raw"];
        let dir = dev["dir"]
            .as_str()
            .or_else(|| raw["dir"].as_str())
            .unwrap_or("UP");
        let Some(direction) = direction(&dir.to_ascii_uppercase()) else {
            continue;
        };
        let b = &raw["skill"]["bb"];
        let bb = if b.is_null() {
            &special["blower"]["bb"]
        } else {
            b
        };
        let f = Flow {
            direction,
            atk: [
                "blower_s_character[equal].atk",
                "blower_s_character[opposite].atk",
                "blower_s_character[vertical].atk",
            ]
            .map(|k| number(&bb[k]).unwrap_or(0.)),
            movement: [
                "blower_s_enemy[equal].move_speed",
                "blower_s_enemy[opposite].move_speed",
            ]
            .map(|k| 1. + number(&bb[k]).unwrap_or(0.)),
        };
        for p in list(&raw["rangeTiles"]) {
            if let Ok(p) = tile(p) {
                if grid.inside(p) {
                    flow[index(p).unwrap()] = Some(f);
                }
            }
        }
    }
    flow
}

pub(super) fn build(owners: DeviceOwners, data: &Value, grid: &Grid) -> Option<Box<dyn Rule>> {
    let flow = cells(owners, data, grid);
    flow.iter()
        .any(Option::is_some)
        .then(|| Box::new(Blower(flow)) as Box<dyn Rule>)
}

fn atk_layer(flow: Option<Flow>, actor: &Actor, atk: f64) -> Value {
    let equal = flow.is_some_and(|f| {
        let dir = direction(&actor.dir.trim().to_ascii_uppercase()).unwrap_or((1., 0.));
        dir.0 * f.direction.0 + dir.1 * f.direction.1 > 0.
    });
    if equal {
        json!({"atkPct": atk})
    } else {
        json!({"atkMul": if atk < 0. { 1. + atk } else { atk }})
    }
}

impl Rule for Blower {
    fn reset(&self, actor: &mut Actor) {
        if let Some(state) = actor.content_mut().get_mut::<BlowerState>() {
            *state = BlowerState::default();
        }
    }

    fn refresh(&self, actor: &mut Actor, tile: Option<usize>, _now: f64) {
        let flow = tile.and_then(|i| self.0[i]);
        if !actor.is_enemy() {
            let atk = flow.filter(|_| !actor.is_flying()).map_or(0., |f| {
                let dir = direction(&actor.dir.trim().to_ascii_uppercase()).unwrap_or((1., 0.));
                let dot = dir.0 * f.direction.0 + dir.1 * f.direction.1;
                if dot > 0. {
                    f.atk[0]
                } else if dot < 0. {
                    f.atk[1]
                } else {
                    f.atk[2].min(0.)
                }
            });
            if atk
                != actor
                    .content
                    .get::<BlowerState>()
                    .map_or(0., |state| state.air_atk)
            {
                actor.content_mut().get_or_default::<BlowerState>().air_atk = atk;
                if atk != 0. {
                    actor.put(Buff::new(AIRFLOW, atk_layer(flow, actor, atk)));
                } else {
                    actor.remove(AIRFLOW);
                }
            }
            return;
        }
        let (cx, cy) = actor.position();
        let hidden = actor.hidden;
        let state = actor.content_mut().get_or_default::<BlowerState>();
        let previous = state.air_xy.replace((cx, cy));
        let current = (state.air_mul.unwrap_or(1.), state.air_equal);
        let (movement, equal) = flow
            .zip(previous)
            .filter(|_| !hidden)
            .map_or((1., false), |(f, (x, y))| {
                let (vx, vy) = (cx - x, cy - y);
                let distance = hypot(vx, vy);
                if distance <= 1e-6 {
                    return current;
                }
                let dot = (vx * f.direction.0 + vy * f.direction.1) / distance;
                if dot > 0.7 {
                    (f.movement[0], true)
                } else if dot < -0.7 {
                    (f.movement[1], false)
                } else {
                    (1., false)
                }
            });
        let movement = movement.max(0.);
        if (movement, equal) != current {
            state.air_mul = Some(movement);
            state.air_equal = equal;
            if movement != 1. {
                // blower_s_enemy[equal]: MOVE_SPEED MULTIPLIER (the template value, summed with the other percentages);
                // [opposite]: MOVE_SPEED FINAL_SCALER (a negative value scales by 1 + value).
                let mods = if equal {
                    json!({"movePct": movement - 1.})
                } else {
                    json!({"moveMul": movement})
                };
                actor.put(Buff::new(AIRFLOW, mods));
            } else {
                actor.remove(AIRFLOW);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blower_loads_world_direction_and_enemy_movement() {
        let grid = Grid::new(
            &json!({"r0":0,"r1":2,"c0":0,"c1":2}),
            &json!(vec![7; TILES]),
        )
        .unwrap();
        let flow = cells(
            crate::tests::owners(&Value::Null),
            &json!({"devices": [{
                "role":"blower", "active":true, "dir":"RIGHT",
                "raw": {"rangeTiles":[[0,1]], "skill":{"bb":{"blower_s_enemy[equal].move_speed":0.25}}}
            }]}),
            &grid,
        );
        let flow = flow[1].unwrap();
        assert_eq!(flow.movement, [1.25, 1.0]);
        assert_eq!(flow.direction, (1.0, 0.0));
    }
}
