use super::*;

const BEGIN: f64 = 1.;
const COLLIDE: f64 = 0.45;
const ALLY_COLLIDER: f64 = 0.25;
const MARK: &str = "reg:mncturMark";
const RUN: &str = "reg:mncturRun";

#[derive(Debug)]
pub(super) struct Params {
    cooldown: f64,
    initial: f64,
    scale: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    let rush = input.skill("rush");
    Params {
        cooldown: num(rush, "cooldown", 10.),
        initial: num(rush, "initCooldown", 5.),
        scale: input.talent_or("CollideChar.atk_scale_collide", 2.),
    }
}

#[derive(Debug, Default)]
enum Mode {
    #[default]
    Idle,
    Mark {
        at: f64,
        to: (f64, f64),
    },
    Run {
        to: (f64, f64),
    },
}

#[derive(Debug, Default)]
struct Rush(Mode);

fn round(v: f64) -> i32 {
    (v + 0.5).floor() as i32
}

fn heading(actor: &Actor) -> Option<(f64, f64)> {
    let (x, y) = actor.position();
    let here = (round(y), round(x));
    let next = actor.route_tiles_ahead().into_iter().find(|&t| t != here)?;
    let (dx, dy) = (f64::from(next.1) - x, f64::from(next.0) - y);
    Some(if dx.abs() >= dy.abs() {
        (if dx < 0. { -1. } else { 1. }, 0.)
    } else {
        (0., if dy < 0. { -1. } else { 1. })
    })
}

fn clear_line(battle: &Battle, from: (f64, f64), to: (f64, f64), horizontal: bool) -> bool {
    let (fixed, start, end) = if horizontal {
        (round(from.1), round(from.0), round(to.0))
    } else {
        (round(from.0), round(from.1), round(to.1))
    };
    let step = if end >= start { 1 } else { -1 };
    let mut i = start;
    for _ in 0..40 {
        let ok = if horizontal {
            battle.ground_at(f64::from(i), f64::from(fixed))
        } else {
            battle.ground_at(f64::from(fixed), f64::from(i))
        };
        if !ok {
            return false;
        }
        if i == end {
            return true;
        }
        i += step;
    }
    false
}

fn ahead(battle: &Battle, enemy: usize) -> Option<usize> {
    let actor = &battle.actors()[enemy];
    let (dx, dy) = heading(actor)?;
    let (x, y) = actor.position();
    let mut best: Option<(usize, f64)> = None;
    for (j, ally) in battle.actors().iter().enumerate() {
        if ally.is_flying() || !battle.enemy_can_target(enemy, j, true) {
            continue;
        }
        let (ux, uy) = ally.position();
        let along = if dx != 0. {
            (ux - x) * dx
        } else {
            (uy - y) * dy
        };
        let off = if dx != 0. {
            (uy - y).abs()
        } else {
            (ux - x).abs()
        };
        if off >= 0.5 || along < -ALLY_COLLIDER || along <= 0. {
            continue;
        }
        if !clear_line(battle, (x, y), (ux, uy), dx != 0.) {
            continue;
        }
        if best.is_none_or(|(_, d)| along < d - 1e-9) {
            best = Some((j, along));
        }
    }
    best.map(|(j, _)| j)
}

fn finish(battle: &mut Battle, enemy: usize) {
    let actor = battle.actor_mut(enemy);
    actor.content_mut().get_or_default::<Rush>().0 = Mode::Idle;
    actor.remove(RUN);
    actor.clear_route();
}

fn tick(battle: &mut Battle, enemy: usize, ability: &EnemyAbility) {
    let Some(p) = ability.config::<Params>() else {
        return;
    };
    let now = battle.time();
    let actor = battle.actor_mut(enemy);
    let ready = tick_cooldown(actor, p.initial);
    let mode = std::mem::take(&mut actor.content_mut().get_or_default::<Rush>().0);
    match mode {
        Mode::Idle => {
            let actor = &battle.actors()[enemy];
            if !ready
                || actor.is_hidden()
                || actor.blocker().is_some()
                || !actor.can_cast_enemy_skill(now, true)
            {
                return;
            }
            let Some(target) = ahead(battle, enemy) else {
                return;
            };
            let (tx, ty) = battle.actors()[target].tile();
            let to = (f64::from(ty), f64::from(tx));
            let actor = battle.actor_mut(enemy);
            // EnemySkill.Tick: no count while the ability casts (the mark); _OnCastFinish sets the full cooldown.
            actor.content_mut().insert(SkillCooldown(f64::INFINITY));
            let mut mark = Buff::new(MARK, Value::Null);
            mark.left = BEGIN;
            mark.flags = json!({"noMove": true});
            actor.put(mark);
            actor.content_mut().get_or_default::<Rush>().0 = Mode::Mark { at: now, to };
        }
        Mode::Mark { at, to } => {
            if now + 1e-9 < at + BEGIN {
                actor.content_mut().get_or_default::<Rush>().0 = Mode::Mark { at, to };
                return;
            }
            if !actor.is_alive() || actor.is_hidden() || actor.flag(Flag::Stun) {
                actor
                    .content_mut()
                    .insert(SkillCooldown(p.cooldown.max(DT)));
                return;
            }
            actor
                .content_mut()
                .insert(SkillCooldown(p.cooldown.max(DT)));
            let mut run = Buff::new(RUN, Value::Null);
            run.persist = true;
            run.flags = json!({"unblockable": true, "disarm": true, "noMove": true});
            actor.put(run);
            actor.content_mut().get_or_default::<Rush>().0 = Mode::Run { to };
        }
        Mode::Run { to } => {
            let still = actor.flag(Flag::Stun)
                || actor.flag(Flag::Bind)
                || actor.flag(Flag::Groundbind)
                || actor.displacement_active(now);
            let mut arrived = false;
            if !still {
                let from = actor.position();
                let speed = actor.movement_speed() * 0.5 * DT;
                arrived = actor.step_toward(to, speed);
                let (x, y) = actor.position();
                if !battle.ground_at(x, y) {
                    battle.actor_mut(enemy).set_position(from);
                    arrived = true;
                }
            }
            battle
                .actor_mut(enemy)
                .content_mut()
                .get_or_default::<Rush>()
                .0 = Mode::Run { to };
            let (x, y) = battle.actors()[enemy].position();
            let mut hit: Option<(usize, f64)> = None;
            for j in helpers::area_allies(battle, enemy, x, y, COLLIDE) {
                let ally = &battle.actors()[j];
                if ally.is_flying() {
                    continue;
                }
                let (ux, uy) = ally.position();
                let d = simcore_model::math::hypot(ux - x, uy - y);
                if hit.is_none_or(|(_, hd)| d < hd - 1e-9) {
                    hit = Some((j, d));
                }
            }
            if let Some((j, _)) = hit {
                let amount = battle.actors()[enemy].attack() * p.scale;
                let mut damage = DamageEvent::new(Some(enemy), DamageType::Phys, amount);
                damage.can_dodge = false;
                damage.is_skill = true;
                damage.tags.extend(["enemyAbility", "mncturRush"]);
                battle.deal_damage(j, damage);
                finish(battle, enemy);
            } else if arrived {
                finish(battle, enemy);
            }
        }
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    tick: Some(tick),
    tick_hidden: true,
    ..Hooks::EMPTY
};

#[cfg(test)]
mod tests {
    #[test]
    fn issue_05_b_01_rush_reads_the_real_skill_and_talent() {
        let record = serde_json::json!({
            "kind": "mnctur",
            "skills": [{"prefabKey": "rush", "cooldown": 10, "initCooldown": 5}],
            "talent": {"CollideChar.atk_scale_collide": 2},
        });
        let p = super::read(super::AbilityInput {
            key: "enemy_10163_mnctur_2",
            record: &record,
            overrides: &serde_json::Value::Null,
        });
        assert_eq!((p.cooldown, p.initial, p.scale), (10., 5., 2.));
    }
}
