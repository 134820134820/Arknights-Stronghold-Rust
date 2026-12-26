use crate::final_assault::SharedBossPool;
use serde_json::{Value, json};
use simcore::{engine::Battle, field::FieldInput, pack::Pack};

pub use simcore::result::{BattleResult, FieldSettlement, count_leaks};

// A battle is cut off after 3700 s, counted in frames of an ordinary fight.
const HARD_CAP_TICKS: u32 = 3700 * 30;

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

    pub fn run_instant(mut self) -> Result<Vec<FieldSettlement>, String> {
        while !self.done() && self.ticks < HARD_CAP_TICKS {
            self.tick(None, |_, _| {})?;
        }
        self.force_all("timeout");
        Ok(self.results())
    }

    pub(crate) fn run_boss(
        mut self,
        pool: &mut SharedBossPool,
        mut on_event: impl FnMut(&mut SharedBossPool, Option<&Value>, f64) -> bool,
    ) -> Result<Vec<FieldSettlement>, String> {
        let dt = self.fields[0].battle.as_ref().unwrap().frame().seconds;
        while !self.done() && self.ticks < HARD_CAP_TICKS {
            let time = f64::from(self.ticks + 1) * dt;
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
        mut pool: Option<&mut SharedBossPool>,
        mut event: impl FnMut(&mut SharedBossPool, &Value),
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

    fn results(self) -> Vec<FieldSettlement> {
        self.fields
            .into_iter()
            .map(|field| field.result.expect("finished field"))
            .collect()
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
