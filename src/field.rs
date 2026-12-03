use crate::{engine::Battle, pack::Pack};
use serde_json::Value;
use std::{
    borrow::{Borrow, Cow},
    sync::{Arc, OnceLock},
};

#[derive(Clone, Debug)]
pub struct FieldInput {
    field: Arc<Value>,
    parts: Option<FieldParts>,
}

#[derive(Clone, Debug)]
struct FieldParts {
    players: Arc<Vec<Value>>,
    spawns: Arc<Vec<Value>>,
    seed: u32,
}

impl From<Value> for FieldInput {
    fn from(field: Value) -> Self {
        Self {
            field: Arc::new(field),
            parts: None,
        }
    }
}

impl FieldInput {
    pub fn native(
        field: Arc<Value>,
        seed: u32,
        players: Arc<Vec<Value>>,
        spawns: Arc<Vec<Value>>,
    ) -> Self {
        Self {
            field,
            parts: Some(FieldParts {
                players,
                spawns,
                seed,
            }),
        }
    }

    pub fn players(&self) -> &[Value] {
        self.parts.as_ref().map_or_else(
            || {
                self.field["players"]
                    .as_array()
                    .map_or(&[][..], Vec::as_slice)
            },
            |p| p.players.as_slice(),
        )
    }

    fn decode(&self) -> Result<crate::engine::BattleInput<'_>, String> {
        match &self.parts {
            Some(p) => crate::spec_check::decode_native(&self.field, p.seed, &p.players, &p.spawns),
            None => crate::spec_check::decode(&self.field),
        }
    }

    pub fn prepare<'a>(
        &'a self,
        pack: &'a Pack,
    ) -> Result<crate::engine::PreparedBattle<'a>, String> {
        let input = self.decode()?;
        Battle::prepare_input(input, pack)
    }

    /// Static metadata only. Read the effective roster and seed with players() and seed().
    pub fn header(&self) -> &Value {
        &self.field
    }

    pub fn seed(&self) -> Option<u64> {
        self.parts
            .as_ref()
            .map_or_else(|| self.field["seed"].as_u64(), |s| Some(s.seed.into()))
    }

    pub fn set_seed(&mut self, seed: u32) {
        let seed = seed.max(1);
        match &mut self.parts {
            Some(parts) => parts.seed = seed,
            None => Arc::make_mut(&mut self.field)["seed"] = seed.into(),
        }
    }

    /// Only recorders and JS comparisons need the complete wire format.
    pub fn recording(&self) -> Cow<'_, Value> {
        let Some(parts) = &self.parts else {
            return Cow::Borrowed(&self.field);
        };
        let mut field = (*self.field).clone();
        field["seed"] = parts.seed.into();
        field["players"] = Value::Array((*parts.players).clone());
        field["spawns"] = Value::Array((*parts.spawns).clone());
        Cow::Owned(field)
    }
}

type Rows = Arc<OnceLock<Result<Value, String>>>;

#[derive(Default)]
struct RowSlot<T>(Option<(Arc<T>, Rows)>);
impl<T> RowSlot<T> {
    fn for_input(&mut self, input: &Arc<T>) -> Rows {
        if let Some((previous, rows)) = &self.0
            && Arc::ptr_eq(previous, input)
        {
            return rows.clone();
        }
        let rows = Rows::default();
        self.0 = Some((input.clone(), rows.clone()));
        rows
    }
}

pub struct DecisionFields<P> {
    pack: P,
    stage: RowSlot<Value>,
    roster: RowSlot<Vec<Value>>,
    wave: RowSlot<Vec<Value>>,
}

struct TrialRows {
    stage: Rows,
    roster: Rows,
    wave: Rows,
}

impl<P: Borrow<Pack> + Clone> DecisionFields<P> {
    pub fn new(pack: P) -> Self {
        Self {
            pack,
            stage: RowSlot::default(),
            roster: RowSlot::default(),
            wave: RowSlot::default(),
        }
    }

    pub fn prepare(&mut self, spec: &FieldInput) -> FieldBuild<P> {
        FieldBuild {
            pack: self.pack.clone(),
            spec: spec.clone(),
            rows: self.select(spec),
        }
    }

    // A wave can depend on enemy overrides and waveId from the shared header.
    fn select(&mut self, spec: &FieldInput) -> Option<TrialRows> {
        let input = spec.parts.as_ref()?;
        if self
            .stage
            .0
            .as_ref()
            .is_none_or(|(field, _)| !Arc::ptr_eq(field, &spec.field))
        {
            self.wave = RowSlot::default();
        }
        Some(TrialRows {
            stage: self.stage.for_input(&spec.field),
            roster: self.roster.for_input(&input.players),
            wave: self.wave.for_input(&input.spawns),
        })
    }
}

pub struct FieldBuild<P> {
    pack: P,
    spec: FieldInput,
    rows: Option<TrialRows>,
}

impl<P: Borrow<Pack>> FieldBuild<P> {
    pub fn header(&self) -> &Value {
        self.spec.header()
    }

    pub fn build(&self) -> Result<Battle, String> {
        let pack = self.pack.borrow();
        let Some(rows) = &self.rows else {
            return self.spec.prepare(pack)?.build();
        };
        let input = self.spec.decode()?;
        let stage = rows
            .stage
            .get_or_init(|| pack.stage_rows(&input))
            .as_ref()
            .map_err(Clone::clone)?;
        let roster = rows
            .roster
            .get_or_init(|| pack.roster_rows(&input))
            .as_ref()
            .map_err(Clone::clone)?;
        let wave = rows
            .wave
            .get_or_init(|| Ok(pack.wave_rows(&input)))
            .as_ref()
            .map_err(Clone::clone)?;
        Battle::from_input(
            &input,
            crate::engine::FieldData {
                stage,
                roster,
                wave,
            },
            pack.effects(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn shared_rows_follow_the_header_and_seat_and_expire_after_the_decision() {
        let pack = Pack::parse(br#"{"format":2,"version":"v","defs":[],"stages":{},"effect":{}}"#)
            .unwrap();
        let mut fields = DecisionFields::new(&pack);
        let header = Arc::new(json!({"rect":{"c0":0,"c1":10}}));
        let seat = Arc::new(vec![json!({"playerId":"p"})]);
        let spawns = Arc::new(vec![json!({"enemyKey":"e"})]);
        let first = fields
            .prepare(&FieldInput::native(
                header.clone(),
                1,
                seat.clone(),
                spawns.clone(),
            ))
            .rows
            .unwrap();
        let next = fields
            .prepare(&FieldInput::native(
                header.clone(),
                2,
                seat.clone(),
                spawns.clone(),
            ))
            .rows
            .unwrap();
        assert!(
            Arc::ptr_eq(&first.stage, &next.stage)
                && Arc::ptr_eq(&first.roster, &next.roster)
                && Arc::ptr_eq(&first.wave, &next.wave)
        );
        let changed = fields
            .prepare(&FieldInput::native(
                header,
                2,
                Arc::new(vec![json!({"playerId":"q"})]),
                Arc::new(vec![]),
            ))
            .rows
            .unwrap();
        assert!(Arc::ptr_eq(&first.stage, &changed.stage));
        assert!(
            !Arc::ptr_eq(&first.roster, &changed.roster)
                && !Arc::ptr_eq(&first.wave, &changed.wave)
        );
        let other = fields
            .prepare(&FieldInput::native(
                Arc::new(json!({"rect":{"c0":10,"c1":20}})),
                1,
                seat,
                spawns,
            ))
            .rows
            .unwrap();
        assert!(!Arc::ptr_eq(&first.stage, &other.stage) && !Arc::ptr_eq(&first.wave, &other.wave));
        let weak = Arc::downgrade(&other.stage);
        drop(other);
        drop(fields);
        assert!(weak.upgrade().is_none());
    }
}
