//! What a season pack holds for one field, typed. Nothing here belongs to a single fight: the rows are read once per
//! pack and every fight shares them.
use serde_json::{Map, Value, json};
use simcore_model::{
    battle_spec::{place_on_ranged, resolved_unit_bonds},
    json::list,
    route::RouteRow,
    wave_content::EnemyTable,
};
use std::{
    any::Any,
    sync::{Arc, OnceLock},
};

/// What a unit's kit is loaded from.
#[derive(Clone, Copy)]
pub struct UnitRecord<'a> {
    pub definition: &'a Value,
    /// Attribute multipliers of the account's cultivation level (`atk`, `def`, `hp`).
    pub cultivate: &'a Value,
    pub summons: &'a [(String, Arc<UnitRow>)],
}

/// A unit as one loadout resolves it. The engine keeps the kit it loads from the row on the row (`loaded`).
#[derive(Debug)]
pub struct UnitRow {
    pub definition: Arc<Value>,
    pub cultivate: Value,
    /// The tokens this loadout brings, by id.
    pub summons: Vec<(String, Arc<UnitRow>)>,
    pub name: Value,
    /// None: the definition names no bonds and the effect table's own list holds.
    pub bonds: Option<Vec<String>>,
    pub golden: bool,
    pub position: Option<String>,
    /// A melee operator that may stand on ranged tiles.
    pub place_on_ranged: bool,
    /// Every name a kit may be registered under.
    pub kits: Vec<u64>,
    loaded: [OnceLock<Box<dyn Any + Send + Sync>>; 3],
}

impl UnitRow {
    pub fn new(definition: impl Into<Arc<Value>>) -> Self {
        Self::with_loadout(definition.into(), Value::Null, Vec::new())
    }

    pub fn with_loadout(
        definition: Arc<Value>,
        cultivate: Value,
        summons: Vec<(String, Arc<UnitRow>)>,
    ) -> Self {
        let d = &*definition;
        Self {
            name: d["name"].clone(),
            bonds: resolved_unit_bonds(d).map(|bonds| {
                bonds
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            }),
            golden: d["golden"] == true,
            position: d["position"].as_str().map(str::to_owned),
            place_on_ranged: place_on_ranged(d),
            kits: unit_kits(d).map(kit_id).collect(),
            cultivate,
            summons,
            loaded: Default::default(),
            definition,
        }
    }

    /// A row as `to_value` writes it.
    pub fn from_value(v: &Value) -> Self {
        Self::with_loadout(
            Arc::new(v["definition"].clone()),
            v["cultivate"].clone(),
            v["summons"]
                .as_object()
                .into_iter()
                .flatten()
                .filter(|(_, d)| !d.is_null())
                .map(|(id, d)| (id.clone(), Arc::new(Self::new(d.clone()))))
                .collect(),
        )
    }

    pub fn to_value(&self) -> Value {
        let summons: Map<_, _> = self
            .summons
            .iter()
            .map(|(id, row)| (id.clone(), (*row.definition).clone()))
            .collect();
        json!({"definition": *self.definition, "cultivate": self.cultivate, "summons": summons})
    }

    pub fn record(&self) -> UnitRecord<'_> {
        UnitRecord {
            definition: &self.definition,
            cultivate: &self.cultivate,
            summons: &self.summons,
        }
    }

    pub fn summon(&self, id: &str) -> Option<&Arc<UnitRow>> {
        self.summons.iter().find(|(k, _)| k == id).map(|(_, row)| row)
    }

    /// What `load` makes of this row for one of the uses a unit is put to, made on first use.
    pub fn loaded<T: Send + Sync + 'static>(&self, usage: usize, load: impl FnOnce() -> T) -> &T {
        self.loaded[usage]
            .get_or_init(|| Box::new(load()))
            .downcast_ref()
            .expect("one loader per pack")
    }
}

/// A full loadout is registered under its kitKey, a map unit under its id, and some listeners follow a character or
/// a skill, which several loadouts may share.
pub fn unit_kits(definition: &Value) -> impl Iterator<Item = &str> {
    [
        &definition["kitKey"],
        &definition["id"],
        &definition["charId"],
        &definition["skill"]["id"],
    ]
    .into_iter()
    .filter_map(Value::as_str)
}

/// A kit's name as the listeners look it up: FNV-1a, so that a name in the code and one in a record agree without a
/// table. Two names that met would only install a listener that never finds its unit.
pub fn kit_id(name: &str) -> u64 {
    name.bytes().fold(0xcbf29ce484222325, |hash, b| (hash ^ u64::from(b)).wrapping_mul(0x100000001b3))
}

/// The kits a season's effects can put on any field: the map's own units and the bonds' summons.
pub fn effect_kits(effects: &Value) -> Vec<u64> {
    let rows = |table: &str| effects[table].as_object().into_iter().flatten().map(|(_, row)| row);
    rows("mapUnits")
        .chain(rows("synergies").map(|bond| &bond["summon"]))
        .flat_map(unit_kits)
        .map(kit_id)
        .collect()
}

/// The pack's rows for one field.
#[derive(Debug)]
pub struct FieldRows {
    pub stage: Arc<Value>,
    pub routes: Vec<RouteRow>,
    /// Per player, the pieces on the board and then the command reserves.
    pub units: Vec<Vec<Arc<UnitRow>>>,
    pub bench: Vec<Vec<Arc<UnitRow>>>,
    /// Every enemy of the pack, by key.
    pub enemies: Arc<EnemyTable>,
    /// The leader's template branches in this wave.
    pub boss_branches: Arc<Value>,
    /// The routes of the spawns that carry their own, by spawn row.
    pub explicit_routes: Vec<Option<RouteRow>>,
    /// `effect_kits` of the pack.
    pub effect_kits: Arc<Vec<u64>>,
}

impl FieldRows {
    /// Rows recorded with `to_value`.
    pub fn from_value(data: &Value) -> Result<Self, String> {
        let seats = |area: &str| {
            list(&data["unit"][area])
                .iter()
                .map(|seat| list(seat).iter().map(|row| Arc::new(UnitRow::from_value(row))).collect())
                .collect()
        };
        Ok(Self {
            stage: Arc::new(data.clone()),
            routes: list(&data["routes"]).iter().map(RouteRow::from_value).collect::<Result<_, _>>()?,
            units: seats("units"),
            bench: seats("bench"),
            enemies: Arc::new(EnemyTable::new(data["wave"].clone())),
            boss_branches: Arc::new(data["bossBranches"].clone()),
            explicit_routes: list(&data["explicitRoutes"])
                .iter()
                .map(|v| v.is_object().then(|| RouteRow::from_value(v)).transpose())
                .collect::<Result<_, _>>()?,
            effect_kits: Arc::new(effect_kits(&data["effect"])),
        })
    }

    /// One object with every row, to record or edit. `enemies` names the ones to include.
    pub fn to_value(&self, enemies: Map<String, Value>) -> Value {
        let seats = |area: &[Vec<Arc<UnitRow>>]| {
            area.iter()
                .map(|seat| seat.iter().map(|row| row.to_value()).collect())
                .collect::<Vec<Value>>()
        };
        let mut data = json!({
            "unit": {"units": seats(&self.units), "bench": seats(&self.bench)},
            "wave": enemies,
            "bossBranches": *self.boss_branches,
            "routes": self.routes.iter().map(RouteRow::to_value).collect::<Vec<_>>(),
            "explicitRoutes": self.explicit_routes.iter()
                .map(|r| r.as_ref().map_or(Value::Null, RouteRow::to_value)).collect::<Vec<_>>(),
        });
        data.as_object_mut()
            .unwrap()
            .extend(self.stage.as_object().into_iter().flatten().map(|(k, v)| (k.clone(), v.clone())));
        data
    }
}
