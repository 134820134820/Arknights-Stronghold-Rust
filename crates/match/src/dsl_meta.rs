use crate::{array, entries, int, number, truthy};
use serde_json::Value;
use simcore_model::rng::Rng;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hook {
    RoundStart,
    Income,
    Buy,
    Sold,
    Refresh,
    Merge,
    LevelUp,
    BattleResult,
}

impl Hook {
    pub fn from_trigger(name: &str) -> Option<Self> {
        Some(match name {
            "roundStart" => Self::RoundStart,
            "income" => Self::Income,
            "buy" => Self::Buy,
            "sell" => Self::Sold,
            "refresh" => Self::Refresh,
            "merge" => Self::Merge,
            "levelUp" => Self::LevelUp,
            "battleResult" => Self::BattleResult,
            _ => return None,
        })
    }
}
#[derive(Debug, PartialEq, Eq)]
pub struct DslError {
    pub code: &'static str,
    pub path: String,
}

fn fail(code: &'static str, path: impl Into<String>) -> DslError {
    DslError {
        code,
        path: path.into(),
    }
}
fn plugin_id(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}
fn effect_key(s: &str) -> bool {
    let Some((host, local)) = s.strip_prefix("effect:").and_then(|s| s.split_once(':')) else {
        return false;
    };
    plugin_id(host)
        && !local.is_empty()
        && local
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.:#".contains(&b))
}
fn check_fields(
    v: &Value,
    allowed: &[&str],
    code: &'static str,
    path: &str,
) -> Result<(), DslError> {
    let o = v.as_object().ok_or_else(|| fail(code, path))?;
    for key in o.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(fail(code, format!("{path}.{key}")));
        }
    }
    Ok(())
}

fn as_num(v: &Value, default: f64) -> f64 {
    let n = number(v);
    if n.is_finite() { n } else { default }
}

// The prep environment has no battle unit, blackboard or stats. Resolve those references to their JS fallback.
fn resolve_value(v: &Value, path: &str, depth: usize, nodes: &mut usize) -> Result<f64, DslError> {
    *nodes += 1;
    if depth > 64 {
        return Err(fail("PLUGIN_DSL_LOOP", path));
    }
    if *nodes > 64 || v.is_array() {
        return Err(fail("PLUGIN_DSL_VALUE", path));
    }
    if !v.is_object() {
        return Ok(as_num(v, 0.));
    }
    let mut ops = entries(v).filter(|(key, _)| !matches!(key.as_str(), "default" | "of"));
    let Some((op, body)) = ops.next().filter(|_| ops.next().is_none()) else {
        return Err(fail("PLUGIN_DSL_VALUE", path));
    };
    let subpath = format!("{path}.{op}");
    let val = match op.as_str() {
        "bb" | "trait" if body.is_string() => as_num(&v["default"], 0.),
        "talent"
            if body.as_array().is_some_and(|pair| {
                pair.len() >= 2 && int(&pair[0]).is_some_and(|n| n >= 0) && pair[1].is_string()
            }) =>
        {
            as_num(&v["default"], 0.)
        }
        "stat"
            if matches!(body.as_str(), Some("atk" | "maxHp" | "hp" | "def" | "res"))
                && (v["of"].is_null()
                    || matches!(
                        v["of"].as_str(),
                        Some("self" | "target" | "source" | "lastSpawn")
                    )) =>
        {
            0.
        }
        "batMod" => resolve_value(body, &subpath, depth + 1, nodes)?.max(-0.9),
        "mul" | "add" | "sub" | "div" | "min" | "max" => {
            let operands = body
                .as_array()
                .filter(|a| !a.is_empty())
                .ok_or_else(|| fail("PLUGIN_DSL_VALUE", &subpath))?;
            let mut values = operands
                .iter()
                .enumerate()
                .map(|(i, v)| resolve_value(v, &format!("{subpath}[{i}]"), depth + 1, nodes))
                .collect::<Result<Vec<_>, _>>()?
                .into_iter();
            if op == "div" && operands.iter().skip(1).any(|x| x.as_f64() == Some(0.)) {
                return Err(fail("PLUGIN_DSL_DIV0", &subpath));
            }
            match op.as_str() {
                "mul" => values.product(),
                "add" => values.sum(),
                "min" => values.reduce(f64::min).unwrap_or(0.),
                "max" => values.reduce(f64::max).unwrap_or(0.),
                "sub" => {
                    let first = values.next().unwrap_or(0.);
                    values.fold(first, |a, b| a - b)
                }
                _ => {
                    let first = values.next().unwrap_or(0.);
                    values
                        .try_fold(first, |a, b| (b != 0.).then(|| a / b))
                        .unwrap_or(0.)
                }
            }
        }
        _ if [
            "loop", "while", "for", "code", "js", "eval", "external", "script", "import",
        ]
        .contains(&op.as_str()) =>
        {
            return Err(fail("PLUGIN_DSL_LOOP", subpath));
        }
        _ => return Err(fail("PLUGIN_DSL_VALUE", subpath)),
    };
    Ok(if val.is_finite() { val } else { 0. })
}

struct Cond {
    round: Option<i32>,
    never: bool,
    bond: Option<(String, Option<f64>)>,
    chance: Option<f64>,
}
enum Action {
    Funds(f64),
    SetIncome(f64),
    Layers { bond: String, count: f64 },
    GainItem(String),
}
struct Entry {
    hook: Hook,
    cond: Cond,
    actions: Vec<Action>,
}

pub struct Handler {
    entries: Vec<Entry>,
    source: String,
}

pub trait PrepContext {
    fn round(&self) -> i32;
    fn rng(&mut self) -> Option<&mut Rng>;
    fn bond(&self, id: &str) -> Option<&Value>;
    fn bond_active(&self, id: &str) -> bool;
    fn add_funds(&mut self, amount: f64);
    fn add_layers(&mut self, bond: &str, amount: f64, reason: &str);
    fn grant_item(&mut self, id: &str, source: &str);
}

fn prep_bond_active(value: &(String, Option<f64>), ctx: &impl PrepContext) -> bool {
    let (id, tier) = value;
    let rec = ctx.bond(id).unwrap_or(&Value::Null);
    let active = rec
        .get("active")
        .map_or_else(|| ctx.bond_active(id), truthy);
    active && tier.is_none_or(|tier| as_num(&rec["tier"], 0.) >= tier)
}

fn prep_cond(cond: &Cond, ctx: &mut impl PrepContext) -> bool {
    if cond.never
        || cond.round.is_some_and(|r| r != ctx.round())
        || cond
            .bond
            .as_ref()
            .is_some_and(|b| !prep_bond_active(b, ctx))
    {
        return false;
    }
    cond.chance
        .is_none_or(|p| ctx.rng().is_some_and(|rng| rng.draw() < p))
}

fn run_prep(node: &Action, ctx: &mut impl PrepContext, income: Option<&mut f64>, source: &str) {
    match node {
        Action::Funds(n) => ctx.add_funds(*n),
        Action::SetIncome(n) => {
            if let Some(income) = income {
                *income = n.max(0.);
            }
        }
        Action::Layers { bond, count } if *count != 0. => ctx.add_layers(bond, *count, source),
        Action::GainItem(id) if !id.is_empty() => ctx.grant_item(id, source),
        _ => {}
    }
}

impl Handler {
    pub fn dispatch(&self, hook: Hook, ctx: &mut impl PrepContext, mut income: Option<&mut f64>) {
        for entry in self.entries.iter().filter(|e| e.hook == hook) {
            if prep_cond(&entry.cond, ctx) {
                for action in &entry.actions {
                    run_prep(action, ctx, income.as_deref_mut(), &self.source);
                }
            }
        }
    }
}

pub fn compile_dsl_meta(spec: &Value, host: &str) -> Result<Handler, DslError> {
    check_fields(
        spec,
        &["dsl", "pluginId", "budget", "meta"],
        "PLUGIN_DSL_SHAPE",
        "",
    )?;
    if int(&spec["dsl"]) != Some(1) {
        return Err(fail("PLUGIN_DSL_VERSION", "dsl"));
    }
    if !plugin_id(host) || (!spec["pluginId"].is_null() && spec["pluginId"] != host) {
        return Err(fail("PLUGIN_DSL_PLUGIN_ID", "pluginId"));
    }
    if !spec["budget"].is_null()
        && !int(&spec["budget"]).is_some_and(|n| (1..=10_000_000).contains(&n))
    {
        return Err(fail("PLUGIN_DSL_BUDGET", "budget"));
    }
    let meta = &spec["meta"];
    check_fields(meta, &["key", "on"], "PLUGIN_DSL_META", "meta")?;
    if !meta["key"].is_null() && !meta["key"].as_str().is_some_and(effect_key) {
        return Err(fail("PLUGIN_DSL_META", "meta.key"));
    }
    let rows = meta["on"]
        .as_array()
        .ok_or_else(|| fail("PLUGIN_DSL_META", "meta.on"))?;
    let mut compiled = Vec::new();
    for (i, e) in rows.iter().enumerate() {
        let at = format!("meta.on[{i}]");
        check_fields(e, &["when", "if", "do"], "PLUGIN_DSL_META", &at)?;
        let hook = e["when"]
            .as_str()
            .and_then(Hook::from_trigger)
            .ok_or_else(|| fail("PLUGIN_DSL_TRIGGER", format!("{at}.when")))?;
        let mut cond = Cond {
            round: None,
            never: false,
            bond: None,
            chance: None,
        };
        if let Some(c) = e.get("if").filter(|c| !c.is_null()) {
            let path = format!("{at}.if");
            check_fields(
                c,
                &["round", "bondActive", "chance"],
                "PLUGIN_DSL_CONDITION",
                &path,
            )?;
            if let Some(round) = c.get("round") {
                if round.is_null() {
                    cond.never = true;
                } else {
                    cond.round = Some(
                        int(round)
                            .ok_or_else(|| fail("PLUGIN_DSL_NUMBER", format!("{path}.round")))?,
                    );
                }
            }
            if let Some(b) = c.get("bondActive") {
                if b.is_null() {
                    cond.never = true;
                } else {
                    let id = b
                        .as_str()
                        .or_else(|| b["id"].as_str())
                        .filter(|id| !id.is_empty())
                        .ok_or_else(|| {
                            fail("PLUGIN_DSL_CONDITION", format!("{path}.bondActive"))
                        })?;
                    let tier = b
                        .get("tier")
                        .filter(|tier| !tier.is_null())
                        .map(|tier| {
                            resolve_value(tier, &format!("{path}.bondActive.tier"), 1, &mut 0)
                        })
                        .transpose()?;
                    cond.bond = Some((id.to_owned(), tier));
                }
            }
            cond.chance = c
                .get("chance")
                .map(|chance| resolve_value(chance, &format!("{path}.chance"), 1, &mut 0))
                .transpose()?;
        }
        if !e["do"].is_null() && !e["do"].is_array() {
            return Err(fail("PLUGIN_DSL_ACTION", format!("{at}.do")));
        }
        let mut actions = Vec::new();
        for (j, a) in array(&e["do"]).iter().enumerate() {
            let path = format!("{at}.do[{j}]");
            let o = a
                .as_object()
                .filter(|o| o.len() == 1)
                .ok_or_else(|| fail("PLUGIN_DSL_ACTION", &path))?;
            let (verb, body) = o.iter().next().unwrap();
            let code = "PLUGIN_DSL_ACTION";
            let action = match verb.as_str() {
                "funds" => {
                    check_fields(body, &["amount", "setIncome"], code, &path)?;
                    if !body["setIncome"].is_null() && !body["setIncome"].is_boolean() {
                        return Err(fail(code, format!("{path}.setIncome")));
                    }
                    let n = resolve_value(&body["amount"], &format!("{path}.amount"), 1, &mut 0)?
                        .trunc();
                    if truthy(&body["setIncome"]) {
                        Action::SetIncome(n)
                    } else {
                        Action::Funds(n)
                    }
                }
                "layers" => {
                    check_fields(body, &["amount", "bond"], code, &path)?;
                    let bond = body["bond"]
                        .as_str()
                        .ok_or_else(|| fail(code, format!("{path}.bond")))?;
                    let count =
                        resolve_value(&body["amount"], &format!("{path}.amount"), 1, &mut 0)?
                            .trunc();
                    Action::Layers {
                        bond: bond.to_owned(),
                        count,
                    }
                }
                "gainItem" => {
                    check_fields(body, &["item"], code, &path)?;
                    Action::GainItem(
                        body["item"]
                            .as_str()
                            .ok_or_else(|| fail(code, format!("{path}.item")))?
                            .to_owned(),
                    )
                }
                _ => return Err(fail(code, path)),
            };
            actions.push(action);
        }
        compiled.push(Entry {
            hook,
            cond,
            actions,
        });
    }
    Ok(Handler {
        entries: compiled,
        source: format!("plugin:{host}"),
    })
}

pub fn register_dsl_meta<'a>(
    registry: &'a mut BTreeMap<String, Handler>,
    spec: &Value,
    host: &str,
) -> Result<&'a Handler, DslError> {
    let handler = compile_dsl_meta(spec, host)?;
    let key = spec["meta"]["key"]
        .as_str()
        .filter(|key| {
            key.strip_prefix("effect:")
                .and_then(|s| s.split_once(':'))
                .is_some_and(|(id, _)| id == host)
        })
        .ok_or_else(|| fail("PLUGIN_DSL_META", "meta.key"))?;
    registry.insert(key.to_owned(), handler);
    Ok(&registry[key])
}
