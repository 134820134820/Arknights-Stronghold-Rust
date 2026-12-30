//! Roll accuracy once at cast start. Every projectile in the attack shares the result.
use super::super::*;

/// What an enemy's hit rate loses to one source for a damage type, 0 where it is not under it.
pub type MissChance = fn(&Battle, usize, DamageType) -> f64;

#[derive(Debug, Default)]
struct Accuracy {
    flat: Vec<MissChance>,
    chances: Vec<MissChance>,
}

#[derive(Clone, Copy, Debug)]
pub struct AttackCast {
    pub(in crate::engine) source: usize,
    pub(in crate::engine) deployment: u32,
    pub(in crate::engine) number: Option<u32>,
    pub(in crate::engine) missed: bool,
}

impl Battle {
    pub(in crate::engine) fn released_attack(&self, i: usize, missed: bool) -> AttackCast {
        let a = &self.actors[i];
        AttackCast { source: i, deployment: a.seq, number: Some(a.attacks), missed }
    }

    pub fn unit_attack(&self, i: usize) -> AttackCast {
        let a = &self.actors[i];
        assert!(!a.is_enemy());
        AttackCast { source: i, deployment: a.seq, number: None, missed: false }
    }
}

fn hit_rate(flat: impl Iterator<Item = f64>, final_losses: impl Iterator<Item = f64>) -> f64 {
    let base = 1. - flat.sum::<f64>();
    (base * final_losses.map(|loss| 1. - loss).product::<f64>()).clamp(0., 1.)
}

#[test]
fn additive_losses_precede_final_scalers() {
    let rate = hit_rate([0.2, 0.3].into_iter(), [0.4, 0.5].into_iter());
    assert!((rate - 0.15).abs() < 1e-9);
}

impl Battle {
    pub fn lower_accuracy(&mut self, chance: MissChance) {
        self.content_mut().get_or_default::<Accuracy>().chances.push(chance);
    }

    pub fn lower_base_accuracy(&mut self, chance: MissChance) {
        self.content_mut().get_or_default::<Accuracy>().flat.push(chance);
    }

    pub(in crate::engine) fn roll_miss(&mut self, i: usize, kind: DamageType) -> bool {
        let Some(accuracy) = self.content().get::<Accuracy>() else {
            return false;
        };
        if !self.actors[i].is_enemy() || !matches!(kind, DamageType::Phys | DamageType::Arts) {
            return false;
        }
        let loss = |chance: &MissChance| chance(self, i, kind);
        let rate = hit_rate(accuracy.flat.iter().map(loss), accuracy.chances.iter().map(loss));
        rate < 1. && self.rng_draw() >= rate
    }

    pub fn begin_enemy_attack(&mut self, i: usize, kind: DamageType) -> AttackCast {
        let missed = self.roll_miss(i, kind);
        self.record_skill_attack(i);
        self.released_attack(i, missed)
    }
}
