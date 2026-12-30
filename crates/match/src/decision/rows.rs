//! In-process form of the same visible rows used in a solo preparation.
//! No reference to a Match, PlayerState or unfiltered Piece escapes here.

use serde_json::{Map, Value, json};

pub struct Unit<'a> {
    pub id: &'a str,
    pub uid: u64,
    pub kind: Kind<'a>,
    pub items: Vec<Value>,
    pub tier: Option<i32>,
    pub golden: bool,
    pub tile: Option<(i32, i32, &'a str)>,
}

pub enum Kind<'a> {
    Chess {
        bonds: Vec<&'a str>,
        sell_price: f64,
    },
    Token {
        owner: Option<u64>,
        count: i32,
    },
    Item {
        on_equip: &'static str,
    },
}

impl Kind<'_> {
    pub fn as_str(&self) -> &'static str {
        match self {
            Kind::Chess { .. } => "chess",
            Kind::Token { .. } => "token",
            Kind::Item { .. } => "item",
        }
    }
}

pub struct Slot<'a> {
    pub id: &'a str,
    pub kind: &'a Value,
    pub price: f64,
    pub sold: bool,
    pub frozen: bool,
    pub tier: &'a Value,
    pub bonds: &'a [Value],
    pub on_equip: Option<&'static str>,
    pub diy: Option<Value>,
}

pub(super) fn write_slots(shop: &mut Value, slots: Vec<Option<Slot<'_>>>) {
    let page = if shop["offer"].is_null() {
        shop
    } else {
        &mut shop["offer"]
    };
    // A covered shop has no slots to fill.
    if page["slots"].is_null() {
        return;
    }
    page["slots"] = slots
        .into_iter()
        .map(|slot| {
            let Some(s) = slot else { return Value::Null };
            let mut out = json!({"kind":s.kind,"id":s.id,"price":s.price,"sold":s.sold,
            "frozen":s.frozen,"tier":s.tier});
            out["bonds"] = Value::Array(s.bonds.to_vec());
            if let Some(effect) = s.on_equip {
                out["onEquip"] = Value::from(effect);
            } else if let Some(pick) = s.diy {
                out["diy"] = pick;
            }
            out
        })
        .collect();
}

pub struct Bond<'a> {
    pub id: &'a str,
    pub count: i32,
    pub layers: f64,
    pub no_stack: bool,
    pub tier: usize,
    pub active: bool,
    pub off: bool,
}

impl Unit<'_> {
    // Full observations also add placement before the kind-specific fields.
    pub(super) fn into_json(self, placement: impl FnOnce(&mut Value)) -> Value {
        let mut out = Value::Object(Map::with_capacity(18));
        out["kind"] = Value::from(self.kind.as_str());
        out["id"] = Value::from(self.id);
        out["uid"] = Value::from(self.uid);
        out["items"] = Value::Array(self.items);
        out["tier"] = json!(self.tier);
        out["golden"] = Value::Bool(self.golden);
        if let Some((row, col, dir)) = self.tile {
            out["row"] = row.into();
            out["col"] = col.into();
            out["dir"] = dir.into();
        }
        placement(&mut out);
        match self.kind {
            Kind::Chess { bonds, sell_price } => {
                out["bonds"] = bonds.into_iter().map(Value::from).collect();
                out["sellPrice"] = sell_price.into();
            }
            Kind::Item { on_equip } => out["onEquip"] = on_equip.into(),
            Kind::Token { owner, count } => {
                out["owner"] = json!(owner);
                out["count"] = count.into();
            }
        }
        out
    }
}

impl Bond<'_> {
    pub(super) fn into_json(self) -> Value {
        let Self {
            id,
            count,
            layers,
            no_stack,
            tier,
            active,
            off,
        } = self;
        if off {
            json!({"bondId":id,"count":count,"layers":layers,"tier":tier,
                   "active":active,"off":off,"noStack":no_stack})
        } else {
            json!({"bondId":id,"count":count,"layers":layers,"noStack":no_stack,
                   "tier":tier,"active":active,"off":off})
        }
    }
}
