use super::*;
use simcore_engine::engine::{Battle, Buff, DamageEvent};
use simcore_model::combat::DamageType;

#[derive(Debug)]
struct Ursus {
    members: Vec<usize>,
    pending: bool,
    atk: f64,
    atk_per_layer: f64,
    hp: f64,
    hp_per_layer: f64,
    cut: f64,
    cut_per_layer: f64,
    max_cut: f64,
    periodic: Option<(f64, f64)>,
    power: bool,
    /// temp_bond_stack_cnt (or [power]) before the garrison_23 extra.
    temp_per_kill: f64,
    /// The largest ex_bond_cnt of the matching tier among the seat's ursusexbondcnt carriers.
    extra_per_kill: f64,
}

impl Ursus {
    fn mods(&self, layers: f64) -> Map<String, Value> {
        modifiers(
            self.atk + self.atk_per_layer * layers,
            0.,
            self.hp + self.hp_per_layer * layers,
        )
    }
    fn cut(&self, layers: f64) -> f64 {
        (self.cut + self.cut_per_layer * layers)
            .min(self.max_cut)
            .max(0.)
    }
}

pub(super) fn apply(ctx: &Context<'_>, effects: &mut PlayerEffects) -> Result<(), String> {
    let Context {
        definitions,
        bond,
        def,
        p,
        layers,
        ..
    } = *ctx;
    let power = meets_count(bond, def, n(&p["power_bond_char_cnt"]));
    let members: Vec<_> = definitions.iter().map(|unit| ctx.member(unit)).collect();
    let config = Ursus {
        members: members
            .iter()
            .enumerate()
            .filter_map(|(i, &member)| member.then_some(i))
            .collect(),
        pending: false,
        atk: n(&p["atk_base"]),
        atk_per_layer: n(&p["atk_per_stack"]),
        hp: n(&p["hp_base"]),
        hp_per_layer: n(&p["hp_per_stack"]),
        // act3autochess_bond_eff_ursus_power holds the ON_TAKE_DAMAGE split (DamageScale and [bleed]);
        // that buff exists only at power_bond_char_cnt. Below it the split is zero.
        cut: if power {
            n(&p["damage_one_minus_base"])
        } else {
            0.
        },
        cut_per_layer: if power {
            n(&p["damage_one_minus_per_stack"])
        } else {
            0.
        },
        max_cut: number(&p["damage_one_minus_max"]).unwrap_or(1.),
        periodic: power.then(|| (n(&p["atk_scale_base"]), n(&p["atk_scale_per_stack"]))),
        power,
        temp_per_kill: if power {
            number(&p["temp_bond_stack_cnt[power]"]).unwrap_or(4.)
        } else {
            number(&p["temp_bond_stack_cnt"]).unwrap_or(2.)
        },
        extra_per_kill: 0.,
    };
    if !config.members.is_empty() {
        let mods = config.mods(layers);
        for &i in &config.members {
            push(&mut effects.buffs[i], "bond:ursus".into(), mods.clone());
        }
        effects.state.insert(BleedSynergy {
            members,
            temp_per_kill: config.temp_per_kill,
            kill_temp_layers: 0.,
        });
        effects.seat_state.insert(config);
    }
    Ok(())
}

/// act3autochess_gar_effect_ursusexbondcnt (garrison_23) on ON_BUFF_START writes ex_bond_cnt and
/// ex_bond_cnt[power] into the player's global ursus_extra_bond_stack_cnt keys, each only when larger than
/// the stored value. The bond's ON_TARGET_KILLED adds the key of its own tier (bond_char_cnt GE
/// power_bond_char_cnt) to the temporary layers it grants. Nothing lowers the stored value.
pub(super) fn add_kill_extra(effects: &mut PlayerEffects, normal: f64, power: f64) {
    let Some(ursus) = effects.seat_state.get_mut::<Ursus>() else {
        return;
    };
    let extra = if ursus.power { power } else { normal };
    if extra > ursus.extra_per_kill {
        ursus.extra_per_kill = extra;
    }
    let total = ursus.temp_per_kill + ursus.extra_per_kill;
    if let Some(bleed) = effects.state.get_mut::<BleedSynergy>() {
        bleed.temp_per_kill = total;
    }
}

pub(super) fn install_hooks(h: &mut Hooks) {
    h.on_bond_layer_gain
        .on(-100, false, |b, player, bond, _, _, _, _| {
            if bond != "ursusShip" {
                return;
            }
            // Each player on a shared (leader) field reads its own layers.
            let Some(seat) = b.player_slot(player) else {
                return;
            };
            let Some(ursus) = b.field_effects_mut(seat).seat_state.get_mut::<Ursus>() else {
                return;
            };
            if !ursus.pending {
                // The reference reapplies its buffs after the live layers settle.
                ursus.pending = true;
                b.after_effect(0., false, move |b| refresh(b, seat));
            }
        });
    h.on_effect_setup.on(0, true, |b| {
        b.hooks_mut().on_damage_hit.on(0, false, defer_damage);
        let seats: Vec<_> = b
            .player_effect_rosters()
            .enumerate()
            .filter(|(_, (effects, _))| {
                effects
                    .seat_state
                    .get::<Ursus>()
                    .is_some_and(|u| u.periodic.is_some())
            })
            .map(|(seat, (_, roster))| (seat, roster.start))
            .collect();
        for (seat, start) in seats {
            // installUrsus uses the first one-second tick, not an immediate pulse.
            b.every_effect(1., false, move |b| strike_blocked(b, seat, start));
        }
    });
}

fn defer_damage(b: &mut Battle, target: usize, hit: &mut DamageEvent) {
    // act3autochess_bond_eff_ursus_power ON_TAKE_DAMAGE: FilterDamageModifer (cancelled) -> CheckUnitAlive
    // MODIFIER_SOURCE -> not PURE: damage with no source, or from a source no longer alive, is not split.
    let Some(source) = hit.source.filter(|&s| b.actors()[s].alive) else {
        return;
    };
    if hit.kind == DamageType::True || hit.tags.contains(&"bond:ursus") {
        return;
    }
    let Some((effects, local)) = b.owner_effects(target) else {
        return;
    };
    let Some(ursus) = effects.seat_state.get::<Ursus>() else {
        return;
    };
    if !ursus.members.contains(&local) {
        return;
    }
    let cut = ursus.cut(effects.layers.live("ursusShip"));
    if cut <= 0. {
        return;
    }
    // Record the split before later hit listeners change the multiplier.
    let before = hit.multiplier;
    hit.multiplier = before * (1. - cut);
    let deferred = (hit.amount * before * cut).abs() / 10.;
    if deferred > 0. {
        b.schedule_deferred_bleed(source, target, deferred);
    }
}

fn strike_blocked(b: &mut Battle, seat: usize, start: usize) -> bool {
    let effects = b.field_effects(seat);
    let Some(ursus) = effects.seat_state.get::<Ursus>() else {
        return false;
    };
    let Some((base, per_layer)) = ursus.periodic else {
        return false;
    };
    let scale = base + per_layer * effects.layers.live("ursusShip");
    if scale <= 0. {
        return true;
    }
    for source in ursus.members.iter().map(|&i| start + i).collect::<Vec<_>>() {
        let member = &b.actors()[source];
        if !member.alive || member.is_hidden() {
            continue;
        }
        let amount = scale * member.attack();
        b.for_each_blocked(source, |b, target| {
            if b.actors()[target].alive {
                let mut hit = DamageEvent::new(Some(source), DamageType::Arts, amount);
                hit.tags = vec!["bond:ursus", "periodic"];
                b.deal_damage(target, hit);
            }
        });
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ursus(count: u32) -> PlayerEffects {
        let player = json!({
            "units": [{"chessId": "member"}],
            "bonds": {"ursusShip": {"active": true, "tier": if count >= 6 { 2 } else { 1 },
                "count": count, "layers": 100}}
        });
        let data = json!({
            "units": {"member": {"synergies": ["ursusShip"]}},
            "synergies": {"ursusShip": {"thresholds": [3, 6], "buffs": [{
                "key": "env_gbuff_new", "p": {"atk_base":0.35,"atk_per_stack":0.0075,
                    "power_bond_char_cnt": 6, "temp_bond_stack_cnt": 2, "temp_bond_stack_cnt[power]": 4,
                    "damage_one_minus_base":0.15,"damage_one_minus_per_stack":0.0005,"damage_one_minus_max":1}
            }]}}
        });
        crate::prepare_player(&player, &data, &[json!({})], &Value::Null, true).unwrap()
    }

    #[test]
    fn damage_to_bleed_split_needs_the_power_tier() {
        let low = ursus(3);
        assert_eq!(low.seat_state.get::<Ursus>().unwrap().cut(100.), 0.);
        let six = ursus(6);
        let cut = six.seat_state.get::<Ursus>().unwrap().cut(100.);
        assert!((cut - (0.15 + 0.0005 * 100.)).abs() < 1e-12);
    }
}

fn refresh(b: &mut Battle, seat: usize) {
    let start = b.player_effect_roster(seat).1.start;
    let effects = b.field_effects_mut(seat);
    let layers = effects.layers.live("ursusShip");
    let Some(ursus) = effects.seat_state.get_mut::<Ursus>() else {
        return;
    };
    ursus.pending = false;
    let mods = Value::Object(ursus.mods(layers));
    let members = ursus.members.clone();
    for i in members {
        let mut buff = Buff::new("bond:ursus", mods.clone());
        buff.persist = true;
        b.actor_mut(start + i).put(buff);
    }
}
