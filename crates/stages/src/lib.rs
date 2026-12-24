use serde_json::{Value, json};
use simcore_engine::engine::hooks::ON_CHANGE;
use simcore_engine::engine::{
    Actor, Attr, Buff,
    stage::{COLS, ROWS, StageRules},
};
use simcore_model::{
    battle_spec::{DeviceOwners, device_override, device_switch_on as truthy},
    grid::{Grid, Tile},
    json::{list, number},
    math::floor_to_i32,
};
use std::collections::BTreeMap;

const TILES: usize = (ROWS * COLS) as usize;

trait Rule {
    fn accepts(&self, _actor: &Actor) -> bool {
        true
    }
    fn enter(&self, _actor: &mut Actor, _now: f64) {}
    fn leave(&self, _actor: &mut Actor) {}
    /// Runs while `actor` is under the rule. Returns when it has to run again if nobody moves and no buff changes.
    fn refresh(&self, _actor: &mut Actor, _tile: Option<usize>, _now: f64) -> f64 {
        ON_CHANGE
    }
    /// Gives an actor on the tile its time back, every frame. False if the rule has no such time.
    fn sustain(&self, _actor: &mut Actor) -> bool {
        false
    }
    fn reset(&self, _actor: &mut Actor) {}
    fn pulse(&self) -> Option<Pulse> {
        None
    }
}

struct Pulse {
    key: &'static str,
    damage: f64,
    deepsea: bool,
}

#[derive(Debug, Default)]
struct PulseState(BTreeMap<&'static str, (u64, f64)>);

#[derive(Debug, Default)]
struct ActiveTile(Option<usize>);

type TileBuilder = fn(&Value) -> Box<dyn Rule>;
type FieldBuilder = fn(DeviceOwners, &Value, &Grid) -> Option<Box<dyn Rule>>;

macro_rules! register {
    (tiles { $($key:literal => $tile:ident,)* } fields { $($field:ident,)* }) => {
        $(mod $tile;)*
        $(mod $field;)*
        const TILE_RULES: &[(&str, TileBuilder)] = &[$(($key, $tile::build)),*];
        const FIELD_RULES: &[FieldBuilder] = &[$($field::build),*];
    };
}

register! {
    tiles {
        "mire" => mire,
        "smog" => smog,
        "deepsea" => deepsea,
        "infection" => infection,
        "speedup" => speedup,
        "duelGrass" => duel_grass,
    }
    fields {
        blower,
    }
}

struct StageContent {
    terrain: [Option<usize>; TILES],
    has_terrain: bool,
    rules: Vec<Box<dyn Rule>>,
    pulses: Vec<Pulse>,
}

fn index((r, c): Tile) -> Option<usize> {
    ((0..ROWS).contains(&r) && (0..COLS).contains(&c)).then(|| (r * COLS + c) as usize)
}

fn rounded_tile(x: f64, y: f64) -> Tile {
    fn round(v: f64) -> i32 {
        let lo = floor_to_i32(v);
        lo + i32::from(v - f64::from(lo) >= 0.5)
    }
    (round(y), round(x))
}

fn aspd(value: f64) -> f64 {
    if value.abs() < 1.0 {
        value * 100.
    } else {
        value
    }
}

fn device_active(owners: DeviceOwners, device: &Value) -> bool {
    device_override(owners, device).unwrap_or(device["active"] == true)
}

fn controller<'a>(data: &'a Value, role: &str) -> &'a Value {
    list(&data["devices"])
        .iter()
        .find(|d| d["role"] == role)
        .map_or(&Value::Null, |d| &d["raw"]["skill"]["bb"])
}

fn stealth(actor: &mut Actor, key: &str) {
    let mut buff = Buff::new(key, Value::Null);
    buff.flags = json!({"stealth":true});
    actor.put(buff);
}

pub fn build(
    owners: DeviceOwners,
    data: &Value,
    grid: &Grid,
) -> Result<Box<dyn StageRules>, String> {
    Ok(Box::new(StageContent::new(owners, data, grid)?))
}

impl StageContent {
    fn new(owners: DeviceOwners, data: &Value, grid: &Grid) -> Result<Self, String> {
        for device in list(&data["devices"]) {
            let active = device["active"] == true;
            let role = device["role"].as_str().unwrap_or_default();
            if (device["inRect"] == true || role == "turret")
                && matches!(role, "crate" | "platform" | "mound" | "turret")
                && device_override(owners, device).is_some_and(|enabled| enabled != active)
            {
                return Err(format!("unsupported device override {}", device["alias"]));
            }
        }
        let tiles = list(&data["tileTerrain"]);
        if tiles.len() != TILES && !(tiles.is_empty() && list(&data["terrain"]).is_empty()) {
            return Err("missing tile terrain".into());
        }
        let mut terrain = [None; TILES];
        for (i, value) in tiles.iter().enumerate() {
            if !grid.inside(((i as i32) / COLS, (i as i32) % COLS))
                || value.is_null()
                || value == ""
            {
                continue;
            }
            terrain[i] = Some(
                TILE_RULES
                    .iter()
                    .position(|(key, _)| value.as_str() == Some(*key))
                    .ok_or_else(|| format!("unsupported terrain {value}"))?,
            );
        }
        let rules: Vec<_> = TILE_RULES
            .iter()
            .map(|(_, builder)| builder(data))
            .chain(
                FIELD_RULES
                    .iter()
                    .filter_map(|builder| builder(owners, data, grid)),
            )
            .collect();
        let pulses = rules.iter().filter_map(|rule| rule.pulse()).collect();
        Ok(Self {
            has_terrain: terrain.iter().any(Option::is_some),
            terrain,
            rules,
            pulses,
        })
    }
}

impl StageContent {
    fn refresh_live(&self, actor: &mut Actor, now: f64) -> f64 {
        let mut next = ON_CHANGE;
        let key = index(if actor.is_enemy() {
            rounded_tile(actor.x, actor.y)
        } else {
            actor.tile()
        });
        if self.has_terrain {
            let grounded = !actor.hidden && !actor.is_flying();
            let terrain = key
                .filter(|_| grounded)
                .and_then(|i| self.terrain[i])
                .filter(|&i| self.rules[i].accepts(actor));
            let last = actor.content.get::<ActiveTile>().and_then(|s| s.0);
            if terrain != last {
                if let Some(i) = last {
                    self.rules[i].leave(actor);
                }
                actor.content_mut().get_or_default::<ActiveTile>().0 = terrain;
                if let Some(i) = terrain {
                    self.rules[i].enter(actor, now);
                }
            }
            if let Some(i) = terrain {
                next = self.rules[i].refresh(actor, key, now);
            }
        }
        for rule in &self.rules[TILE_RULES.len()..] {
            next = next.min(rule.refresh(actor, key, now));
        }
        next
    }
}

impl StageRules for StageContent {
    fn terrain_at(&self, x: f64, y: f64) -> Option<&'static str> {
        self.terrain[index(rounded_tile(x, y))?].map(|rule| TILE_RULES[rule].0)
    }

    fn enabled(&self) -> bool {
        self.has_terrain || self.rules.len() > TILE_RULES.len()
    }

    fn reset(&self, actor: &mut Actor) {
        if let Some(tile) = actor.content_mut().get_mut::<ActiveTile>() {
            tile.0 = None;
        }
        if let Some(pulses) = actor.content_mut().get_mut::<PulseState>() {
            pulses.0.clear();
        }
        for rule in &self.rules {
            rule.reset(actor);
        }
    }

    fn refresh(&self, actor: &mut Actor, now: f64) -> f64 {
        if !actor.alive
            || actor.device
            || actor.unit_content().is_some_and(|unit| unit.terrain_immune)
        {
            return ON_CHANGE;
        }
        self.refresh_live(actor, now)
    }

    fn sustain(&self, actor: &mut Actor) -> bool {
        let tile = actor.content.get::<ActiveTile>().and_then(|tile| tile.0);
        actor.alive && tile.is_some_and(|i| self.rules[i].sustain(actor))
    }

    fn has_pulses(&self) -> bool {
        !self.pulses.is_empty()
    }

    fn has_buff_pulse(&self, key: &str) -> bool {
        self.pulses.iter().any(|effect| effect.key == key)
    }

    /// A pulsing buff pulses before its own expiration is handled.
    fn pulse(&self, actor: &mut Actor, at: usize, dt: f64) -> Option<(f64, bool)> {
        let (buffs, content) = actor.buffs_and_content_mut();
        let buff = &buffs[at];
        let effect = self.pulses.iter().find(|effect| effect.key == buff.key)?;
        let pulse = content
            .get_or_default::<PulseState>()
            .0
            .entry(effect.key)
            .or_default();
        if pulse.0 != buff.seq {
            *pulse = (buff.seq, 0.);
        }
        pulse.1 += dt;
        if pulse.1 < 1. - 1e-9 {
            return None;
        }
        pulse.1 -= 1.;
        (effect.damage > 0.).then_some((effect.damage, effect.deepsea))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use simcore_engine::engine::Stats;

    pub(super) fn owners(spec: &Value) -> DeviceOwners<'_> {
        DeviceOwners {
            players: list(&spec["players"]),
            final_field: matches!(spec["kind"].as_str(), Some("boss" | "hidden")),
            global: &spec["deviceOverrides"],
        }
    }

    #[test]
    fn stage_tiles_keep_flow_while_paused_and_infection_after_exit() {
        let grid = Grid::new(
            &json!({"r0":0,"r1":2,"c0":0,"c1":2}),
            &json!(vec![7; TILES]),
        )
        .unwrap();
        let mut tiles = vec![Value::Null; TILES];
        tiles[1] = json!("infection");
        let stage = StageContent::new(
            owners(&Value::Null),
            &json!({
                "tileTerrain": tiles,
                "devices": [{
                    "role":"blower", "active":true, "dir":"RIGHT",
                    "raw": {
                        "rangeTiles":[[0,1]],
                        "skill":{"bb":{"blower_s_character[equal].atk":0.5,"blower_s_enemy[equal].move_speed":0.25}}
                    }
                }]
            }),
            &grid,
        )
        .unwrap();
        let mut stats = Stats::default();
        stats.atk = 100.;
        let mut actor = Actor::new("unit".into(), (0, 1), stats);
        stage.refresh_live(&mut actor, 0.);
        assert_eq!(actor.s.atk, (1. + (0.2 + 0.5)) * 100.);
        assert_eq!(actor.buffs[0].key, "terrain:infection");
        assert_eq!(actor.buffs[1].key, "terrain:airflow");
        actor.set_position((2., 0.));
        stage.refresh_live(&mut actor, 1. / 30.);
        assert_eq!(actor.s.atk, 120.);
        assert_eq!(actor.buffs[0].key, "terrain:infection");
        assert_eq!(actor.buffs[0].left, 300.);
    }

    #[test]
    fn terrain_pulses_advance_independently_and_reset_on_replacement() {
        let grid = Grid::new(
            &json!({"r0":0,"r1":0,"c0":0,"c1":0}),
            &json!(vec![7; TILES]),
        )
        .unwrap();
        let stage = StageContent::new(owners(&Value::Null), &Value::Null, &grid).unwrap();
        let mut actor = Actor::new("unit".into(), (0, 0), Stats::default());
        actor.put(Buff::new("terrain:infection", Value::Null));
        actor.put(Buff::new("terrain:deepsea", Value::Null));
        assert_eq!(stage.pulse(&mut actor, 0, 0.5), None);
        assert_eq!(stage.pulse(&mut actor, 1, 0.25), None);
        assert_eq!(stage.pulse(&mut actor, 0, 0.5), Some((70., false)));
        assert_eq!(stage.pulse(&mut actor, 1, 0.75), Some((40., true)));

        assert_eq!(stage.pulse(&mut actor, 1, 0.75), None);
        actor.remove("terrain:deepsea");
        actor.put(Buff::new("terrain:deepsea", Value::Null));
        assert_eq!(stage.pulse(&mut actor, 1, 0.25), None);
        stage.reset(&mut actor);
        assert_eq!(stage.pulse(&mut actor, 1, 0.75), None);
        assert_eq!(stage.pulse(&mut actor, 1, 0.25), Some((40., true)));
    }

    #[test]
    fn nearest_tile_uses_javascript_ties() {
        assert_eq!(rounded_tile(0.5, -0.5), (0, 1));
        assert_eq!(
            rounded_tile(f64::from_bits(0.5f64.to_bits() - 1), 1.5),
            (2, 0)
        );
    }

    #[test]
    fn owner_effect_params_override_local_and_global_device_switches() {
        let spec = json!({
            "deviceOverrides":{"d#1":true},
            "players":[
                {"colOffset":0,"deviceOverrides":{"d#1":true}},
                {"colOffset":8,"deviceOverrides":{"d#1":true},"playerEffects":[{"params":{"d#1":"false"}}]}
            ]
        });
        let device = |col| json!({"col":col,"raw":{"alias":"d#1"}});
        assert!(device_active(owners(&spec), &device(0)));
        assert!(!device_active(owners(&spec), &device(12)));
    }
}
