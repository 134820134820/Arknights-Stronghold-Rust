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

    /// True HP loss: bypasses attack calculation, elemental injury and SP gained when hit.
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
            DamagePath::NotApplicable,
            AttackType::Buff,
        )
    }

    pub fn zone_damage(&mut self, source: usize, target: usize, amount: f64) {
        // The enemy pollution zone hits airborne allies and cannot be dodged.
        let mut event = pollution_tick(source, amount);
        event.is_skill = true;
        event.ignore_select = true;
        event.can_dodge = false;
        event.no_sp = true;
        event.tags.extend(["enemyAbility", "pollution"]);
        self.deal_damage(target, event);
    }

    pub fn burst_damage(&mut self, source: usize, target: usize, amount: f64) {
        self.resolve_damage(
            DamageOrigin::Environmental(source),
            target,
            DamageType::Arts,
            amount,
            DamagePath::NotApplicable,
            AttackType::Normal,
        )
    }

    pub fn deal_skill_damage(
        &mut self,
        source: usize,
        target: usize,
        kind: DamageType,
        amount: f64,
        path: DamagePath,
        attack_type: AttackType,
    ) {
        let mut hit = DamageEvent::classified(Some(source), kind, amount, path, attack_type);
        hit.is_skill = true;
        self.deal_damage(target, hit);
    }

    pub(super) fn resolve_damage(
        &mut self,
        origin: DamageOrigin,
        j: usize,
        kind: DamageType,
        amount: f64,
        path: DamagePath,
        attack_type: AttackType,
    ) {
        let mut dmg = DamageEvent::classified(origin.source(), kind, amount, path, attack_type);
        dmg.attribute_to(origin.credit());
        dmg.is_skill = matches!(origin, DamageOrigin::Skill(_));
        if origin == DamageOrigin::Terrain {
            dmg.tags.push("terrain");
        }
        self.resolve_event(origin, j, dmg);
    }
}

fn pollution_tick(source: usize, amount: f64) -> DamageEvent {
    DamageEvent::classified(
        Some(source),
        DamageType::True,
        amount,
        DamagePath::NotApplicable,
        AttackType::Buff,
    )
}

#[test]
fn pollution_tick_classification() {
    let hit = pollution_tick(1, 10.);
    assert_eq!(
        (hit.path, hit.attack_type),
        (DamagePath::NotApplicable, AttackType::Buff),
    );
}
