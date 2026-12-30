use simcore_engine::engine::Cadence;
use super::*;
use simcore_engine::engine::{DamagePath, AttackType, Battle, Buff, DamageEvent};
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
    /// Temporary layers per kill, before any bonus from traits.
    temp_per_kill: f64,
    /// The largest ex_bond_cnt of the matching tier among the seat's ursusexbondcnt carriers.
    extra_per_kill: f64,
}

/// Per-member state of the long-lived Ursus power buff.
#[derive(Debug, Default)]
struct UrsusPower {
    damage_delta: f64,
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

pub(super) fn members(effects: &mut PlayerEffects) -> Option<&mut Vec<usize>> {
    Some(&mut effects.seat_state.get_mut::<Ursus>()?.members)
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
        // Splitting incoming damage into immediate damage
        // and bleed requires the powered Ursus tier.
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

/// Each kill grants the extra temporary layers for the
/// current Ursus tier. Track the largest garrison bonus
/// seen separately for each tier. A smaller subsequent
/// grant leaves the previous maximum in effect.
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
                // Reapply the buffs after the live layers settle.
                ursus.pending = true;
                b.after_effect(0., false, move |b| refresh(b, seat));
            }
        });
    // The power buff runs after ordinary shields and dodge.
    h.on_deploy.on(0, false, |b, unit, _| {
        let Some((effects, local)) = b.owner_effects(unit) else {
            return;
        };
        if effects
            .seat_state
            .get::<Ursus>()
            .is_some_and(|u| u.power && u.members.contains(&local))
        {
            let mut buff = Buff::new("bond:ursus:power", Value::Null);
            buff.injury.priority = -1000;
            buff.injury.reaction = Some(simcore_engine::engine::InjuryReaction {
                ready: |b, _, hit| {
                    hit.kind != DamageType::True
                        && !hit.tags.contains(&"bond:ursus")
                        && hit.source.is_some_and(|s| b.actors()[s].alive)
                },
                apply: defer_damage,
            });
            let member = b.actor_mut(unit);
            member.content_mut().insert(UrsusPower::default());
            member.put(buff);
        }
    });
    h.on_effect_setup.on(0, true, |b| {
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
            b.schedule_periodic(Cadence::delayed(1.), None, move |b| strike_blocked(b, seat, start));
        }
    });
}

fn defer_damage(
    b: &mut Battle,
    target: usize,
    _: Option<usize>,
    hit: &DamageEvent,
    damage: &mut f64,
) -> Option<simcore_engine::engine::InjurySettled> {
    // Cancelled damage is not split. A late dodge can enter here with zero.
    if *damage < 1e-5 {
        return None;
    }
    let source = hit.source?;
    let (effects, _) = b.owner_effects(target)?;
    let ursus = effects.seat_state.get::<Ursus>()?;
    let cut = ursus.cut(effects.layers.live("ursusShip"));
    // The bonus adds this post-mitigation change to the existing signed
    // delta. Each bleed copies the value once, with its own source and timer.
    let power = b.actor_mut(target).content_mut().get_mut::<UrsusPower>()?;
    let before = *damage;
    *damage *= 1. - cut;
    power.damage_delta += *damage - before;
    let pulse = -power.damage_delta / 10.;
    if pulse > 0. {
        b.schedule_deferred_bleed(source, target, pulse);
    }
    None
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
                let mut hit = DamageEvent::classified(
                    Some(source), DamageType::Arts, amount,
                    DamagePath::NotApplicable,
                    AttackType::Buff,
                );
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
        crate::prepare_player(&player, &data, &[json!({})], true).unwrap()
    }

    // 受伤转为生命流失 belongs to the power tier, so 3-5 members split nothing.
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
