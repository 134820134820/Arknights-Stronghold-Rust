pub(super) use super::attack::helpers::DamageOrigin;
use super::*;

#[derive(Debug)]
pub(super) struct LayerDeathTick(pub(super) u32);

impl Actor {
    pub fn enemy_immune(&self, immunity: StatusImmunity) -> bool {
        self.enemy
            .as_ref()
            .is_some_and(|enemy| enemy.immune.contains(&immunity))
    }
}

impl Battle {
    /// Adds bond layers for one player. Extra layers granted by a hook do not consume the source's cap.
    pub fn gain_layers(
        &mut self,
        bond: &str,
        amount: f64,
        require_active: bool,
        source: Option<usize>,
        reason: &str,
        cap: Option<(&str, f64)>,
    ) -> f64 {
        let Some(seat) = source.and_then(|i| self.actors[i].field_owner) else {
            return 0.;
        };
        self.gain_layers_at(
            seat,
            bond,
            amount,
            require_active,
            source,
            reason,
            cap,
            None,
        )
    }

    /// Grant layers to the given seat, with or without a source actor.
    pub fn gain_layers_at(
        &mut self,
        seat: usize,
        bond: &str,
        amount: f64,
        require_active: bool,
        source: Option<usize>,
        reason: &str,
        cap: Option<(&str, f64)>,
        tile: Option<Tile>,
    ) -> f64 {
        let Some(player) = self.field.players.get(seat) else {
            return 0.;
        };
        // The blow that empties the leaders' health ends the battle and adds no layers.
        if self.boss_pool().is_some_and(|pool| pool.hp() <= 0.) {
            return 0.;
        }
        let effects = self.field_effects(seat);
        let requested = effects.layers.request(bond, amount, require_active, cap);
        if requested <= 0. {
            return 0.;
        }
        // Read the bond's current layers before calling hooks, which may add layers themselves.
        let room = effects.layers.room(bond);
        let mut adjusted = requested;
        let tile = tile.or_else(|| {
            source.and_then(|i| {
                let a = &self.actors[i];
                let just_died = !a.alive
                    && a.content
                        .get::<LayerDeathTick>()
                        .is_some_and(|t| t.0 == self.tick);
                ((a.alive && !a.hidden) || just_died)
                    .then(|| if a.enemy.is_some() { a.tile() } else { a.home })
            })
        });
        let player = player.id.clone();
        self.on_bond_layer_gain(&player, bond, source, tile, reason, &mut adjusted);
        self.field_effects_mut(seat)
            .layers
            .settle(bond, requested, adjusted, room, cap)
    }

    /// Temporary layers count in battle and are reported
    /// separately at settlement. Only conversion effects
    /// retain them. Before refreshing bond effects,
    /// apply the source unit's extra gain to every
    /// positive increment, including a temporary one.
    pub fn gain_temp_layers_at(
        &mut self,
        seat: usize,
        bond: &str,
        amount: f64,
        source: Option<usize>,
    ) -> f64 {
        let Some(player) = self.field.players.get(seat).map(|p| p.id.clone()) else {
            return 0.;
        };
        let layers = &self.field_effects(seat).layers;
        if !(amount.floor() > 0. && layers.gains_enabled() && layers.is_active(bond)) {
            return 0.;
        }
        let mut adjusted = amount.floor();
        self.on_bond_layer_gain(&player, bond, source, None, "temp", &mut adjusted);
        self.field_effects_mut(seat)
            .layers
            .add_temp(bond, adjusted)
            .max(0.)
    }

    /// When an Ursus member knocks out another unit, grant
    /// temporary layers, plus any bonus from traits.
    pub(crate) fn gain_kill_temp_layers(&mut self, killer: usize, victim: usize) {
        let unit = self.actors[killer].summon_owner().unwrap_or(killer);
        if unit == victim || self.actors[unit].is_enemy() {
            return;
        }
        let slot = self.field_slot(unit);
        let Some(local) = unit.checked_sub(self.field.players[slot].roster_start) else {
            return;
        };
        let mut gain = 0.;
        if let Some(bleed) = self.field_effects_mut(slot).state.get_mut::<BleedSynergy>() {
            if bleed.members.get(local) == Some(&true) {
                gain = bleed.temp_per_kill.max(0.0);
                bleed.kill_temp_layers += gain;
            }
        }
        if gain > 0. {
            self.gain_temp_layers_at(slot, "ursusShip", gain, Some(killer));
        }
    }
}

pub(super) fn install(h: &mut hooks::Hooks) {
    h.on_bond_layer_gain
        .on(0, false, |b, _, bond, src, _, reason, n| {
            b.on_layer_gain(bond, src, reason, n)
        });
    // An enemy's own hit effect can change the damage type. These reductions use the resulting type.
    h.on_damage_hit.on(199, false, |b, target, event| {
        let actor = &b.actors[target];
        if let Some(unit) = &actor.op {
            for talent in &unit.talents {
                match talent {
                    Talent::ReduceDamageFromBlocked { scale }
                        if event
                            .source
                            .is_some_and(|i| b.actors[i].blocker == Some(target)) =>
                    {
                        event.multiplier *= scale;
                    }
                    Talent::ReducePhysicalAboveHp { .. } => {
                        event.multiplier *= talent.incoming_hit(event.kind, actor.hp_ratio());
                    }
                    _ => {}
                }
            }
        }
    });
    // Older content subscribes to the compact arguments at the default priority.
    h.on_damage_hit.on(0, false, |b, j, d| {
        b.on_hit(
            d.source,
            j,
            d.kind,
            d.amount,
            d.path.filter(|_| d.is_attack),
            d.normal_or_splash(),
        )
    });
    h.on_damage_taken.on(0, false, |b, j, d, n| {
        b.on_damaged(
            d.source,
            j,
            d.kind,
            n,
            d.path.filter(|_| d.is_attack),
            d.normal_or_splash(),
        )
    });
    h.on_hp_damage.on(-2000, false, Battle::apply_damage_share);
    // Weakness retyping runs after the source's ordinary damage modifiers.
    h.on_damage_calculate.on(-10, false, |b, target, hit| {
        if b.actors[target].is_enemy()
            && hit
                .source
                .is_some_and(|source| b.unit_hit_modifiers(source).weak_enemy_calculation)
        {
            b.retype_weakness(target, hit, true);
        }
    });
    h.on_effect_setup.on(0, true, |b| {
        // The strategy and equipment see hit before the default-priority damage listeners.
        b.hooks_mut().on_damage_hit.on(5, false, |b, target, hit| {
            let Some(source) = hit.source else { return };
            let mods = b.unit_hit_modifiers(source);
            if (mods.weak_enemy_hit && b.actors[target].is_enemy())
                || (mods.weak_hit && hit.calculation == Calculation::Base)
            {
                b.retype_weakness_hit(target, hit);
            }
        });
    });
    h.after_injury.on(0, false, |b, origin, target, _| {
        if !matches!(origin, DamageOrigin::Share | DamageOrigin::Thorn(_)) {
            b.apply_thorns(origin.source(), target);
        }
    });
    h.after_injury.on(0, false, |b, origin, j, damage| {
        b.defensive_status(origin.source(), origin.credit(), j, damage, false);
    });
    // The high-priority guaranteed revives precede priority 11 content; rolls follow it.
    h.on_death_context.on(12, false, |b, unit, reason, _, _| {
        b.revive_after_death(unit, reason, true);
    });
    h.on_death_context.on(10, false, |b, unit, reason, _, _| {
        b.revive_after_death(unit, reason, false);
    });
    h.on_death_context.on(0, false, |b, j, _, _, _| {
        b.death_in_range(j);
    });
}
