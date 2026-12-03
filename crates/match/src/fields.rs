use crate::final_assault::SharedBossPool;
use serde_json::{Value, json};
use simcore::field::FieldInput;
use simcore::{engine::Battle, pack::Pack};

pub(crate) type FieldOutput = Vec<FieldSettlement>;

pub use simcore::result::{BattleResult, FieldSettlement, count_leaks};

pub(crate) const HARD_CAP_TICKS: u32 = 3700 * 30;
pub(crate) const TICK: f64 = 1. / 30.;

pub fn empty_per_player() -> Value {
    json!({"killed":0,"total":0,"resolved":0,"leaked":[],"perfect":true,"layerGains":{},
        "coins":0,"damageDealt":0,"bossDamage":0,"healingDone":0,"deaths":0,"unitsEnd":[],"unitStats":[]})
}

pub struct FieldRunner {
    pub(crate) ticks: u32,
    fields: Vec<Field>,
}

struct Field {
    battle: Option<Battle>,
    result: Option<FieldSettlement>,
}

impl FieldRunner {
    pub fn new(pack: &Pack, specs: &[FieldInput], boss: bool) -> Result<Self, String> {
        let mut fields = Vec::with_capacity(specs.len());
        for spec in specs {
            let prepared = spec.prepare(pack)?;
            let mut battle = prepared
                .build()
                .map_err(|e| format!("{}: {e}", spec.header()["fieldId"]))?;
            if boss {
                battle.enable_match_events();
            }
            fields.push(Field {
                battle: Some(battle),
                result: None,
            });
        }
        Ok(Self { ticks: 0, fields })
    }

    pub fn run_instant(self) -> Result<Vec<FieldSettlement>, String> {
        self.run_fields()
    }

    pub(crate) fn run_fields(mut self) -> Result<FieldOutput, String> {
        while !self.done() && self.ticks < HARD_CAP_TICKS {
            self.tick(None, |_, _| {})?;
        }
        self.force_all("timeout");
        Ok(self.results())
    }

    pub(crate) fn run_boss(
        mut self,
        pool: &mut SharedBossPool<'_>,
        mut on_event: impl FnMut(&mut SharedBossPool<'_>, Option<&Value>, f64) -> bool,
    ) -> Result<FieldOutput, String> {
        while !self.done() && self.ticks < HARD_CAP_TICKS {
            let time = f64::from(self.ticks + 1) * TICK;
            self.tick(Some(pool), |pool, event| {
                on_event(pool, Some(event), time);
            })?;
            if on_event(pool, None, time) {
                self.force_all("forced");
            }
        }
        self.force_all("timeout");
        Ok(self.results())
    }

    fn tick(
        &mut self,
        mut pool: Option<&mut SharedBossPool<'_>>,
        mut event: impl FnMut(&mut SharedBossPool<'_>, &Value),
    ) -> Result<(), String> {
        self.ticks += 1;
        for field in &mut self.fields {
            let Some(battle) = &mut field.battle else {
                continue;
            };
            if let Some(hp) = pool.as_deref() {
                battle.set_match_pool_hp(hp.hp)?;
            }
            battle.step()?;
            if let Some(hp) = pool.as_deref_mut() {
                for ev in battle.take_match_events() {
                    event(hp, &ev);
                }
            }
            field.collect();
        }
        Ok(())
    }

    fn done(&self) -> bool {
        self.fields.iter().all(|f| f.battle.is_none())
    }

    fn force_all(&mut self, reason: &str) {
        for field in &mut self.fields {
            if let Some(battle) = &mut field.battle {
                battle.force_end(reason);
                field.collect();
            }
        }
    }

    fn results(self) -> FieldOutput {
        let mut results = Vec::with_capacity(self.fields.len());
        for field in self.fields {
            results.push(field.result.expect("finished field"));
        }
        results
    }
}

impl Field {
    fn collect(&mut self) {
        let Some(battle) = self.battle.as_mut().filter(|b| b.result().is_some()) else {
            return;
        };
        self.result = battle.take_settlement();
        self.battle = None;
    }
}
