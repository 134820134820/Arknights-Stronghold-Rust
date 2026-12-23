use super::*;
use simcore_engine::engine::{
    Actor,
    stage::{COLS, ROWS},
};
use simcore_model::grid::Tile;

struct Context<'a> {
    id: &'a str,
    player: &'a Value,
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

// The tile under the entity's centre, including for large enemies.
fn center_tile(actor: &Actor) -> Option<Tile> {
    let (x, y) = actor.position();
    let tile = (y.round_ties_even() as i32, x.round_ties_even() as i32);
    ((0..ROWS).contains(&tile.0) && (0..COLS).contains(&tile.1)).then_some(tile)
}

type Handler = fn(&Context<'_>, &mut PlayerEffects) -> Result<(), String>;

/// Bond controllers are installed when player effects are built. A bench
/// arrival joins the member lists of the controllers already there.
fn installed<T: 'static>(battle: &simcore_engine::engine::Battle) -> bool {
    battle
        .player_effect_rosters()
        .any(|(effects, _)| effects.seat_state.get::<T>().is_some())
}

// The installer applies layered passives first, then independent passives.
include!(concat!(env!("OUT_DIR"), "/synergies.rs"));

#[derive(Debug, Default)]
struct PendingAddonRefresh(bool);

/// Extra Ursus layers per kill, see ursus::add_kill_extra.
pub(crate) fn ursus_kill_extra(effects: &mut PlayerEffects, normal: f64, power: f64) {
    ursus::add_kill_extra(effects, normal, power);
}

pub(super) fn install_core_timers(hooks: &mut Hooks) {
    // Install all base bonds of one player before moving to the next.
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
    // One deferred update per player for all of its layered add-on bonds.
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
    // Bonds granted by equipment join a unit's own bonds before members are counted.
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
                    // The wind and stealth effects are the defaults; the two strategies switch to the other variants.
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

/// The seat's operators on or off the field, including those that joined from the hand.
fn seat_operators(b: &simcore_engine::engine::Battle, seat: usize) -> Vec<usize> {
    b.ally_indices()
        .filter(|&i| b.actors()[i].is_operator() && b.field_slot(i) == seat)
        .collect()
}

/// Bond effects are global buffs that every character takes when it deploys and filters by its own bonds, so an
/// operator that joins from the hand gets them like the opening roster. Which bonds are active stays as it was.
/// Resolve the arrival as a roster of one, then move its membership and buffs into the running seat state.
pub(super) fn install_late(
    battle: &mut simcore_engine::engine::Battle,
    unit: usize,
    player: &Value,
    input: &Value,
    data: &Value,
) -> Result<(), String> {
    use simcore_model::unit_content::DeploymentPosition;
    let id = s(&input["chessId"]);
    let mut definition = data["units"][id].clone();
    let actor = &battle.actors()[unit];
    definition["synergies"] = json!(actor.bonds);
    let content = actor.unit_content().expect("bench actor has a kit");
    if content.place_on_ranged {
        definition["placeOnRanged"] = json!(true);
    }
    let position = match content.deployment_position {
        Some(DeploymentPosition::Melee) => "MELEE",
        Some(DeploymentPosition::Ranged) => "RANGED",
        _ => "",
    };
    let roster = json!({
        "units": [input],
        "side": player["side"],
        "bonds": player["bonds"],
        "bondEffectOverrides": player["bondEffectOverrides"],
    });
    let seat = battle.field_slot(unit);
    let (live, local) = battle
        .owner_effects_mut(unit)
        .expect("bench actor has a seat");
    live.buffs.resize_with(local + 1, Vec::new);
    let mut arrival = PlayerEffects {
        layers: std::mem::take(&mut live.layers),
        buffs: vec![Vec::new()],
        ..PlayerEffects::default()
    };
    let installed = install(
        &roster,
        data,
        &[position],
        &[id.ends_with("_b")],
        &[&definition],
        &mut arrival,
    );
    live.layers = std::mem::take(&mut arrival.layers);
    installed?;
    join(live, &mut arrival, local);
    for record in arrival.buffs.remove(0) {
        let mut buff = simcore_engine::engine::Buff::new(&record.key, record.mods);
        buff.flags = record.flags;
        buff.persist = true;
        battle.actor_mut(unit).put(buff);
    }
    egirship_1::install_late(battle, seat, local);
    lethania::aura(battle, seat, None);
    Ok(())
}

fn join(live: &mut PlayerEffects, arrival: &mut PlayerEffects, local: usize) {
    for members in [
        arcane::members,
        doc::members,
        egirship_1::members,
        iberiaship_1::members,
        kazimierzship_2::members,
        kjerag::members,
        lethania::members,
        precision::members,
        sargon::members,
        siracusaship_2::members,
        skillfulship_1::members,
        ursus::members,
        yan::members,
    ] {
        if members(arrival).is_some_and(|joining| !joining.is_empty())
            && let Some(current) = members(live)
        {
            current.push(local);
        }
    }
    raid::join(live, arrival, local);
    victoria::join(live, arrival, local);
    let member = |members: &[bool]| members.first() == Some(&true);
    if arrival
        .state
        .get::<DamageShare>()
        .is_some_and(|share| member(&share.members))
        && let Some(share) = live.state.get_mut::<DamageShare>()
    {
        share.join(local);
    }
    if arrival
        .state
        .get::<BleedSynergy>()
        .is_some_and(|bleed| member(&bleed.members))
        && let Some(bleed) = live.state.get_mut::<BleedSynergy>()
    {
        bleed.members.resize(local + 1, false);
        bleed.members[local] = true;
    }
    if arrival
        .seat_state
        .get::<SkillEndSp>()
        .is_some_and(|swift| swift.is_member(0))
        && let Some(swift) = live.seat_state.get_mut::<SkillEndSp>()
    {
        swift.join(local);
    }
    let sp = arrival.deployment_sp(0);
    if sp > 0. {
        live.grant_deployment_sp(local, sp);
    }
}

#[cfg(test)]
#[test]
fn regulation_strategies_replace_the_default_effect_in_both_directions() {
    let fixture: Value =
        serde_json::from_str(include_str!("regulation_strategy_fixture.json")).unwrap();
    for bond in ["kjeragShip", "siracusaShip"] {
        let row = &fixture["strategies"][bond];
        let original = row["original"].as_str().unwrap();
        let replacement = row["updated"].as_str().unwrap();
        let member = row["member"].as_str().unwrap();
        let player = json!({
            "units": [{"chessId": member}],
            "bonds": {bond: {"active": true, "count": 6, "tier": 2}},
            "bondEffectOverrides": {original: replacement},
        });
        let data = json!({
            "family": "regulation",
            "synergies": {bond: {"effect_id": original, "core": true, "buffs": row["baseBuffs"]}},
            "effects": {replacement: row["replacedBuffs"]},
            "units": {member: {"synergies": [bond]}},
        });
        crate::prepare_player(&player, &data, &[json!({})], true)
            .unwrap_or_else(|error| panic!("{bond}: {error}"));
    }
}
