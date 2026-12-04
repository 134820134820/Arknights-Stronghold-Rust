use super::*;
use simcore_engine::engine::{
    Actor,
    stage::{COLS, ROWS},
};
use simcore_model::grid::Tile;

struct Context<'a> {
    id: &'a str,
    player: &'a Value,
    versioned: bool,
    season: &'a Value,
    equipment: &'a Value,
    effect_id: &'a str,
    buffs: &'a Value,
    bond: &'a Value,
    bonds: &'a Value,
    tier: i64,
    def: &'a Value,
    p: &'a Value,
    layers: f64,
    positions: &'a [&'a str],
    elite: &'a [bool],
    definitions: &'a [&'a Value],
}

impl Context<'_> {
    fn member(&self, unit: &Value) -> bool {
        self.own_member(unit)
            || (enabled(&self.def["core"])
                && positive_tier(&self.bonds["maniShip"]) > 0
                && list(&unit["synergies"]).iter().any(|b| b == "maniShip"))
    }

    fn own_member(&self, unit: &Value) -> bool {
        list(&unit["synergies"]).iter().any(|b| b == self.id)
    }

    fn buff(
        &self,
        effects: &mut PlayerEffects,
        mods: Map<String, Value>,
        eligible: impl Fn(usize, &Value) -> bool,
    ) {
        let key = format!("bond:{}", self.id);
        for (i, unit) in self.definitions.iter().enumerate() {
            if !unit.is_null() && eligible(i, unit) {
                push(&mut effects.buffs[i], key.clone(), mods.clone());
            }
        }
    }
}

fn hand_slots(player: &Value, bond: &str, melee_only: bool) -> Vec<usize> {
    let mut slots: Vec<_> = list(&player["contentInfo"]["handPieces"])
        .iter()
        .filter(|piece| {
            list(&piece["bonds"]).iter().any(|id| id == bond)
                && (!melee_only || s(&piece["position"]).eq_ignore_ascii_case("MELEE"))
        })
        .filter_map(|piece| usize::try_from(piece["slot"].as_u64()?).ok())
        .collect();
    slots.sort_unstable_by_key(|&slot| std::cmp::Reverse(slot));
    slots.dedup();
    slots
}

#[derive(Debug)]
struct LayerScale {
    base: f64,
    increment: f64,
    cap: Option<f64>,
}

impl LayerScale {
    fn read(bb: &Value, base: &str, increment: &str, cap: &str) -> Self {
        Self {
            base: n(&bb[base]),
            increment: n(&bb[increment]),
            cap: number(&bb[cap]).filter(|v| *v != 0.),
        }
    }

    fn value(&self, layers: f64) -> f64 {
        let raw = self.base + self.increment * layers;
        self.cap.map_or(raw, |cap| raw.min(cap))
    }
}

fn center_tile(actor: &Actor) -> Option<Tile> {
    let (x, y) = actor.position();
    let tile = (y.round_ties_even() as i32, x.round_ties_even() as i32);
    ((0..ROWS).contains(&tile.0) && (0..COLS).contains(&tile.1)).then_some(tile)
}

type Handler = fn(&Context<'_>, &mut PlayerEffects) -> Result<(), String>;

// The installer applies layered passives first, then independent passives.
include!(concat!(env!("OUT_DIR"), "/synergies.rs"));

#[derive(Debug, Default)]
struct PendingAddonRefresh(bool);

/// garrison_23 (act3autochess_gar_effect_ursusexbondcnt): see ursus::add_kill_extra.
pub(crate) fn ursus_kill_extra(effects: &mut PlayerEffects, normal: f64, power: f64) {
    ursus::add_kill_extra(effects, normal, power);
}

pub(super) fn install_core_timers(hooks: &mut Hooks) {
    hooks.on_effect_setup.on(0, true, |b| {
        for seat in 0..b.player_effect_rosters().count() {
            yan::install_timer(b, seat);
            kjerag::install_timer(b, seat);
            siracusaship_2::install_timer(b, seat);
            kazimierzship_2::install_timer(b, seat);
        }
    });
}

pub(super) fn install_layer_refresh(hooks: &mut Hooks) {
    hooks
        .on_bond_layer_gain
        .on(0, false, |battle, player, bond, _, _, _, _| {
            let Some(seat) = battle.player_slot(player) else {
                return;
            };
            if !matches!(
                bond,
                "preciShip"
                    | "swiftShip"
                    | "skillfulShip"
                    | "arcaneShip"
                    | "steadShip"
                    | "deputShip"
                    | "raidShip"
                    | "indomShip"
            ) || !battle.field_effects(seat).layers.is_active(bond)
            {
                return;
            }
            let pending = battle
                .field_effects_mut(seat)
                .seat_state
                .get_or_default::<PendingAddonRefresh>();
            if pending.0 {
                return;
            }
            pending.0 = true;
            battle.after_effect(0., false, move |battle| {
                battle
                    .field_effects_mut(seat)
                    .seat_state
                    .get_or_default::<PendingAddonRefresh>()
                    .0 = false;
                precision::refresh(battle, seat);
                steadfast::refresh(battle, seat);
                deputy::refresh(battle, seat);
                skillfulship_1::apply_layers(battle, seat);
            });
        });
}

pub(super) fn install(
    player: &Value,
    data: &Value,
    positions: &[&str],
    elite: &[bool],
    definitions: &[&Value],
    effects: &mut PlayerEffects,
) -> Result<(), String> {
    if definitions.iter().all(|unit| unit.is_null()) {
        return Ok(());
    }
    let bonds = &player["bonds"];
    let effective_definitions: Vec<_> = list(&player["units"])
        .iter()
        .zip(definitions)
        .map(|(input, &def)| {
            let mut effective = Cow::Borrowed(def);
            if !def.is_null() {
                for id in equipment_bond_grants(input, data) {
                    let bonds = list(&effective["synergies"]);
                    if bonds.iter().any(|bond| bond == id) {
                        continue;
                    }
                    let mut bonds = bonds.to_vec();
                    bonds.push(json!(id));
                    effective.to_mut()["synergies"] = Value::Array(bonds);
                }
            }
            effective
        })
        .collect();
    let definitions: Vec<_> = effective_definitions.iter().map(Cow::as_ref).collect();
    let harmony = positive_tier(&bonds["maniShip"]) > 0;
    for (id, bond) in fields(bonds) {
        if positive_tier(bond) == 0 {
            continue;
        }
        if lookup(id).is_none()
            && !matches!(
                id.as_str(),
                "maniShip" | "miraShip" | "visiShip" | "investShip"
            )
        {
            let core = enabled(&data["synergies"][id]["core"]);
            let any = definitions.iter().any(|unit| {
                list(&unit["synergies"])
                    .iter()
                    .any(|v| v == id || (core && harmony && v == "maniShip"))
            });
            if any || !core {
                return Err(unsupported("synergy", id));
            }
        }
    }
    for &(id, handler) in HANDLERS {
        let bond = &bonds[id];
        let tier = positive_tier(bond);
        if tier == 0 {
            continue;
        }
        let def = &data["synergies"][id];
        if def.is_null() {
            return Err(unsupported("synergy record", id));
        }
        let original = s(&def["effect_id"]);
        let replacement = player["bondEffectOverrides"][original]
            .as_str()
            .filter(|id| !id.is_empty())
            .and_then(|id| data["effects"].get(id).map(|buffs| (id, buffs)));
        let (effect_id, buffs) = replacement.unwrap_or((original, &def["buffs"]));
        if replacement.is_some()
            && effect_id != original
            && !matches!(
                (id, original, effect_id),
                ("yanShip", _, _)
                    | ("sargonShip", _, "bondeffect_sargon")
                    | ("kjeragShip", _, "bondeffect_kjerag")
                    // V3_1_1 makes the wind and stealth effects the defaults and reverses the two strategies.
                    | ("kjeragShip", "bondeffect_kjerag", "bondeffect_kjerag_2")
                    | ("victoriaShip", _, "bondeffect_victoria_2")
                    | ("kazimierzShip", _, "bondeffect_kazimierz")
                    | ("siracusaShip", _, "bondeffect_siracusa")
                    | ("siracusaShip", "bondeffect_siracusa", "bondeffect_siracusa_2")
                    | ("egirShip", _, "bondeffect_egir_2")
            )
        {
            return Err(unsupported("synergy effect override", effect_id));
        }
        let bb = list(buffs)
            .iter()
            .find(|b| b["key"] == "env_gbuff_new")
            .ok_or_else(|| unsupported("synergy definition", id))?;
        let p = &bb["p"];
        // Bond effects use the sum of fixed and temporary layers.
        let layers = effects.layers.live(id);

        handler(
            &Context {
                id,
                player,
                versioned: !data["family"].is_null(),
                season: &data["season"],
                equipment: &data["equipment"],
                effect_id,
                buffs,
                bond,
                bonds,
                tier,
                def,
                p,
                layers,
                positions,
                elite,
                definitions: &definitions,
            },
            effects,
        )?;
    }
    Ok(())
}
