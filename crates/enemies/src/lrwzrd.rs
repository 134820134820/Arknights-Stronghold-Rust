use super::*;

const SOUL: &str = "enemy_1428_lrsoul";
const SOUL_CAP: u32 = 3; // template [captureSoul]: fewer than 3 stacks.
const PICKUP: f64 = 0.25; // prefab Talent/CaptureSoul collider.
const BEAM_LIFE: f64 = 8.; // projectile lifeTime.
const PRE_DELAY: f64 = 0.2; // Skill/Laser _preDelay.
const BEAM_WIDTH: f64 = 0.65; // LaserHitBehaviour _laserWidth.
const BEAM_LENGTH: f64 = 15.; // HarpoonMovement _extendLenth.
const REHIT: f64 = 1.; // SimpleProjectile _keepAlreadyHitTime.
const BOOST_STEP: f64 = 1.; // [atk_boost] triggerInterval.
const CAST: &str = "reg:lrwzrdLaser";
const BOOST: &str = "enemy_lrwzrd[atk_boost]";

#[derive(Debug)]
pub(super) struct Params {
    cooldown: f64,
    initial: f64,
    ladder: f64,
    scale: f64,
    step: f64,
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    let laser = input.skill("Laser");
    Params {
        cooldown: num(laser, "cooldown", 15.),
        initial: num(laser, "initCooldown", 0.),
        ladder: num(&laser["bb"], "atk_ladder", 0.25),
        scale: num(&laser["bb"], "atk_scale", 0.4),
        step: num(&laser["bb"], "atk_step", 0.4),
    }
}

#[derive(Debug)]
struct Beam {
    elapsed: f64,
    cap: f64,
    origin: (f64, f64),
    dir: (f64, f64),
    hit: Vec<(usize, f64)>,
}

#[derive(Debug, Default)]
struct Souls {
    stacks: u32,
    beam: Option<Beam>,
}

// CROSS_ONLY_WITH_HATRED_DES over a global range, blocker first: the engine's enemy target order
// (blocker, taunt, latest deployed) among the allies on its tile row or column.
fn laser_target(battle: &Battle, enemy: usize) -> Option<usize> {
    let (r, c) = battle.actors()[enemy].tile();
    let mut list: Vec<usize> = (0..battle.actors().len())
        .filter(|&j| {
            let (tr, tc) = battle.actors()[j].tile();
            (tr == r || tc == c) && battle.enemy_can_target(enemy, j, true)
        })
        .collect();
    if let Some(blocker) = battle.actors()[enemy].blocker() {
        if battle.actors()[blocker].is_alive() {
            return Some(blocker);
        }
    }
    battle.sort_enemy_attack_targets(enemy, &mut list);
    list.first().copied()
}

fn in_beam(battle: &Battle, enemy: usize, j: usize, beam: &Beam) -> bool {
    let (x, y) = beam.origin;
    let (ux, uy) = battle.actors()[j].position();
    let (dx, dy) = beam.dir;
    let along = (ux - x) * dx + (uy - y) * dy;
    let off = ((ux - x) * dy - (uy - y) * dx).abs();
    along >= 0.
        && along <= BEAM_LENGTH
        && off <= BEAM_WIDTH / 2.
        && battle.enemy_area_selectable(enemy, j)
}

fn beam_step(battle: &mut Battle, enemy: usize, p: &Params) {
    let now = battle.time();
    let actor = battle.actor_mut(enemy);
    let state = actor.content_mut().get_or_default::<Souls>();
    let Some(mut beam) = state.beam.take() else {
        return;
    };
    beam.elapsed += DT;
    if beam.elapsed >= BEAM_LIFE - 1e-9 {
        // [clear_buff] at the cast end drops the held vortices; EnemySkill._OnCastFinish starts the 15 s cooldown
        // here (the 8 s cast: _preDelay 0.2 + _escapeTime 7.8; the timer does not run while casting).
        state.stacks = 0;
        actor
            .content_mut()
            .insert(SkillCooldown(p.cooldown.max(DT)));
        actor.remove(CAST);
        actor.remove(BOOST);
        return;
    }
    if beam.elapsed < PRE_DELAY - 1e-9 {
        actor.content_mut().get_or_default::<Souls>().beam = Some(beam);
        return;
    }
    let boost = beam
        .cap
        .min(p.step * ((beam.elapsed + 1e-9) / BOOST_STEP).floor());
    // [atk_boost] is an ATK MULTIPLIER (formulaItem 1): it joins the other ATK percentages in one sum
    // (Attributes._CalculateAttributeValue), so it is a buff on the atkPct slot, not a factor on attack().
    let mut atk_boost = Buff::new(BOOST, json!({"atkPct": boost}));
    atk_boost.persist = true;
    battle.actor_mut(enemy).put(atk_boost);
    let amount = battle.actors()[enemy].attack() * p.scale;
    let targets: Vec<usize> = (0..battle.actors().len())
        .filter(|&j| in_beam(battle, enemy, j, &beam))
        .collect();
    for j in targets {
        if beam
            .hit
            .iter()
            .any(|&(k, at)| k == j && now - at < REHIT - 1e-9)
        {
            continue;
        }
        beam.hit.retain(|&(k, _)| k != j);
        beam.hit.push((j, now));
        helpers::enemy_hit(battle, Some(enemy), j, amount, DamageType::Arts, &["laser"]);
    }
    battle
        .actor_mut(enemy)
        .content_mut()
        .get_or_default::<Souls>()
        .beam = Some(beam);
}

fn tick(battle: &mut Battle, enemy: usize, ability: &EnemyAbility) {
    let Some(p) = ability.config::<Params>() else {
        return;
    };
    let now = battle.time();
    let ready = tick_cooldown(battle.actor_mut(enemy), p.initial);
    // Talent/CaptureSoul: vortices touching the 0.25 aura (a passive aura, also while casting; the stacks taken
    // during a cast are dropped with the others at its end).
    let (x, y) = battle.actors()[enemy].position();
    let hidden = battle.actors()[enemy].is_hidden();
    for j in 0..battle.actors().len() {
        let stacks = battle.actors()[enemy]
            .content()
            .get::<Souls>()
            .map_or(0, |s| s.stacks);
        if hidden || stacks >= SOUL_CAP {
            break;
        }
        let other = &battle.actors()[j];
        // CaptureSoul's selector has targetMotion 1 (ground): a vortex in the air is not taken.
        if j != enemy
            && other.key() == SOUL
            && other.is_alive()
            && !other.is_flying()
            && other.body_near(x, y, PICKUP)
        {
            battle
                .actor_mut(enemy)
                .content_mut()
                .get_or_default::<Souls>()
                .stacks += 1;
            battle.kill_wave_actor(j, None);
        }
    }
    if battle.actors()[enemy]
        .content()
        .get::<Souls>()
        .is_some_and(|s| s.beam.is_some())
    {
        beam_step(battle, enemy, p);
        return;
    }
    let stacks = battle.actors()[enemy]
        .content()
        .get::<Souls>()
        .map_or(0, |s| s.stacks);
    if !ready || stacks == 0 || !battle.actors()[enemy].can_cast_enemy_skill(now, true) {
        return;
    }
    let Some(target) = laser_target(battle, enemy) else {
        return;
    };
    let (tx, ty) = battle.actors()[target].position();
    let (dx, dy) = (tx - x, ty - y);
    let dir = if dx.abs() >= dy.abs() {
        (if dx < 0. { -1. } else { 1. }, 0.)
    } else {
        (0., if dy < 0. { -1. } else { 1. })
    };
    let actor = battle.actor_mut(enemy);
    // Paused while casting (EnemySkill.Tick), set at the cast end in beam_step.
    actor.content_mut().insert(SkillCooldown(f64::INFINITY));
    let mut cast = Buff::new(CAST, Value::Null);
    cast.persist = true;
    cast.flags = json!({"noMove": true, "disarm": true});
    actor.put(cast);
    actor.content_mut().get_or_default::<Souls>().beam = Some(Beam {
        elapsed: -DT,
        cap: (p.ladder * f64::from(stacks)).abs(),
        origin: (x, y),
        dir,
        hit: Vec::new(),
    });
    // The laser appears after the 0.2 s pre-delay.
    beam_step(battle, enemy, p);
}

pub(super) const HOOKS: Hooks = Hooks {
    tick: Some(tick),
    ..Hooks::EMPTY
};
