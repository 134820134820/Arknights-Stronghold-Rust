// Operator skill and module implementation for char_4078_bdhkgt.
use super::*;
use serde_json::json;
use simcore_engine::engine::{AttackPath, Buff, DamageEvent};

pub(super) const SKILLS: &[&str] = &["skchr_bdhkgt_1", S2];
const S2: &str = "skchr_bdhkgt_2";
const TALENT: &str = "bdhkgt:firstDeploy";

#[derive(Clone, Copy, Debug)]
struct FirstDeployment {
    atk: f64,
    cost: f64,
    wheel: Option<Wheel>,
}

#[derive(Debug, Clone, Copy)]
struct Wheel {
    radius: f64,
    duration: f64,
    interval: f64,
    slow: f64,
    slow_duration: f64,
    scale: f64,
}

#[derive(Debug)]
struct PendingCost(Option<f64>);

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let wheel = if skill.id == S2 {
        skill.kind = SkillKind::Duration;
        skill.attack.no_attack = true;
        Some(Wheel {
            radius: n(bb, "projectile_range", 1.1),
            duration: n(bb, "projectile_delay_time", skill.duration),
            slow: n(bb, "move_speed", 0.),
            slow_duration: n(bb, "slow_down_duration", 1.),
            interval: n(bb, "interval", 1.),
            scale: n(bb, "atk_scale", 1.),
        })
    } else {
        attack_bonus(skill, bb);
        push_mod(&mut skill.mods, "aspd", n(bb, "attack_speed", 0.));
        None
    };
    // The normal and S1 projectiles share the speed and circle radius.
    unit.profile.projectile = Projectile::Chakram;
    unit.profile.splash_radius = 1.;
    let penetration = n(&d["traitBb"], "def_penetrate_fixed", 0.);
    if penetration > 0. {
        unit.talents.push(Talent::Permanent {
            key: "bdhkgt:pierce".into(),
            mods: vec![("defIgnoreFlat".into(), penetration)],
        });
    }
    let bb = &d["namedTalents"][0]["bb"];
    unit.kit_config = Some(std::sync::Arc::new(FirstDeployment {
        atk: n(bb, "atk", 0.),
        wheel,
        cost: n(bb, "runtime_cost", 0.),
    }));
    unit.install_owned_hooks = Some(install);
    Ok(())
}

fn install(b: &mut Battle, i: usize) {
    let c = *b.actors()[i].unit_config::<FirstDeployment>().unwrap();
    if c.wheel.is_some() {
        b.hooks_mut()
            .on_skill_spell
            .on_owned(i, 0, false, |b, i, k| {
                if b.hook_owner() == Some(i) && k.id == S2 {
                    let wheel = b.actors()[i]
                        .unit_config::<FirstDeployment>()
                        .unwrap()
                        .wheel
                        .unwrap();
                    wheel.launch(b, i);
                }
            });
    }
    let base_cost = b.actors()[i].base_deployment_cost();
    let actor = b.actor_mut(i);
    actor.set_base_deployment_cost(base_cost + c.cost);
    let discount = base_cost - actor.base_deployment_cost();
    actor.content_mut().insert(PendingCost(Some(discount)));
    b.hooks_mut().on_deploy.on_owned(i, 0, false, |b, i, _| {
        if b.hook_owner() != Some(i) {
            return;
        }
        let actor = b.actor_mut(i);
        if let Some(discount) = actor
            .content_mut()
            .get_mut::<PendingCost>()
            .and_then(|cost| cost.0.take())
        {
            let c = *actor.unit_config::<FirstDeployment>().unwrap();
            actor.set_base_deployment_cost(actor.base_deployment_cost() + discount);
            actor.put(Buff::new(TALENT, json!({"atkPct": c.atk})));
        } else {
            actor.remove(TALENT);
        }
    });
}

impl Wheel {
    fn launch(self, b: &mut Battle, i: usize) {
        let dt = b.dt();
        // The wheel aims at the third tile ahead, clamped to the field.
        let actor = &b.actors()[i];
        let (row, col) = actor.tile();
        let (r, c) = actor.front_tile();
        let (dy, dx) = (r - row, c - col);
        let Some(distance) = (1..=3)
            .rev()
            .find(|&d| b.battlefield().inside((row + d * dy, col + d * dx)))
        else {
            return;
        };
        let distance = f64::from(distance);
        let (x, y) = actor.position();
        let damage = actor.attack() * self.scale;
        // Tiles per second. The wheel does not return.
        const SPEED: f64 = 11.;
        let flight = distance / SPEED;
        let start = b.time();
        // The ability waits for projectile invalidation, then its 0.9 s minimum post-delay.
        b.actor_mut(i)
            .set_skill_time_left(Some(flight + self.duration + 0.9));
        let mut ready = std::collections::BTreeMap::new();
        let deployment = b.actors()[i].deployment();
        b.every_owned_effect(i, dt, false, move |b| {
            let now = b.time();
            let elapsed = now - start;
            if elapsed >= flight + self.duration || b.actors()[i].deployment() != deployment {
                return false;
            }
            let d = (elapsed * SPEED).min(distance);
            let point = (x + f64::from(dx) * d, y + f64::from(dy) * d);
            // The wheel ignores camouflage; the caster's own targeting does not.
            for j in 0..b.actors().len() {
                let target = &b.actors()[j];
                if !target.is_enemy()
                    || !target.alive
                    || target.hidden
                    || target.flag(simcore_engine::engine::Flag::Untargetable)
                    || !target.overlaps_circle(point.0, point.1, self.radius)
                {
                    continue;
                }
                if ready.get(&j).is_some_and(|&time| now + 1e-9 < time) {
                    continue;
                }
                ready.insert(j, now + self.interval);
                let mut hit = DamageEvent::new(Some(i), DamageType::Phys, damage);
                hit.is_skill = true;
                hit.is_attack = true;
                hit.path = Some(AttackPath::Ranged);
                b.deal_damage(j, hit);
                if b.actors()[j].alive {
                    let mut slow = Buff::new("bdhkgt:s2-slow", json!({"moveMul":1.+self.slow}));
                    slow.left = self.slow_duration;
                    b.actor_mut(j).put(slow);
                }
            }
            true
        });
    }
}
