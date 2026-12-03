use super::super::*;
use super::helpers::DamageOrigin;

impl Battle {
    /// Apply a heal through the normal modifiers, heal event, HP and statistics.
    pub fn heal(&mut self, i: usize, j: usize, amt: f64, regen: bool) -> f64 {
        self.heal_with_options(
            i,
            j,
            amt,
            HealOptions {
                regen,
                self_heal: false,
                ignore_heal_free: false,
                tags: None,
            },
        )
    }

    pub fn lose_hp(
        &mut self,
        target: usize,
        amount: f64,
        source: Option<usize>,
        tags: &[&'static str],
    ) -> f64 {
        self.lose_hp_credited(target, amount, DamageType::True, source, source, tags)
    }

    pub(in crate::engine) fn terrain_damage(&mut self, j: usize, amount: f64, deepsea: bool) {
        self.resolve_damage(
            if deepsea {
                DamageOrigin::Deepsea
            } else {
                DamageOrigin::Terrain
            },
            j,
            DamageType::True,
            amount,
        )
    }

    pub fn zone_damage(&mut self, source: usize, target: usize, amount: f64) {
        // The enemy pollution zone hits airborne allies and cannot be dodged.
        let mut event = DamageEvent::new(Some(source), DamageType::True, amount);
        event.is_skill = true;
        event.ignore_select = true;
        event.can_dodge = false;
        event.tags.extend(["enemyAbility", "pollution"]);
        self.deal_damage(target, event);
    }

    pub fn burst_damage(&mut self, source: usize, target: usize, amount: f64) {
        self.resolve_damage(
            DamageOrigin::Environmental(source),
            target,
            DamageType::Arts,
            amount,
        )
    }

    pub fn damage_non_attack(
        &mut self,
        source: usize,
        target: usize,
        kind: DamageType,
        amount: f64,
    ) {
        self.resolve_damage(DamageOrigin::Skill(source), target, kind, amount)
    }

    pub fn damage_secondary(
        &mut self,
        source: usize,
        target: usize,
        kind: DamageType,
        amount: f64,
    ) {
        self.resolve_damage(DamageOrigin::Additional(source), target, kind, amount)
    }

    pub(super) fn resolve_damage(
        &mut self,
        origin: DamageOrigin,
        j: usize,
        kind: DamageType,
        amount: f64,
    ) {
        let mut dmg = DamageEvent::new(origin.source(), kind, amount);
        dmg.credit = origin.credit();
        match origin {
            DamageOrigin::Direct(_, path) => {
                dmg.path = Some(path);
                dmg.is_attack = true;
            }
            DamageOrigin::Additional(_) => dmg.attack_type = AttackType::Addition,
            DamageOrigin::Skill(_) => dmg.is_skill = true,
            DamageOrigin::Thorn(_) => dmg.can_dodge = false,
            DamageOrigin::Terrain | DamageOrigin::Deepsea => dmg.attack_type = AttackType::Buff,
            _ => {}
        }
        if origin == DamageOrigin::Terrain {
            dmg.tags.push("terrain");
        }
        self.resolve_event(origin, j, dmg);
    }
}
