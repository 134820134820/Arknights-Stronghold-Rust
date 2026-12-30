use super::*;
use serde_json::json;
use simcore_engine::engine::{SpGainOptions, SpSource};
use simcore_engine::{
    engine::{AttackType, Battle, Buff, DamageEvent, Flag, StatusEvent, TileCoverage},
    grid::Tile,
};
use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
    rc::Rc,
};

pub(super) const SKILLS: &[&str] = &["skchr_headb2_1", "skchr_headb2_2", "skchr_headb2_3"];
const TIDE: &str = "talent:headb2:tide";
const S2: &str = "skill:headb2:s2";
const STEP: &str = "skill:headb2:step";
const CROSS: [Tile; 5] = [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)];
#[derive(Debug, Clone, Copy)]
struct Headb2 {
    splash: f64,
    high: f64,
    slow: f64,
    tide_atk: f64,
    tide_def: f64,
    student: f64,
    sp: f64,
    atk: [f64; 2],
    def: [f64; 2],
    hammer: f64,
    share: f64,
    step: f64,
    bonus: f64,
    bind: f64,
    hamx_count: usize,
    hamx_scale: f64,
}
#[derive(Debug, Default)]
struct Casts(usize);

#[derive(Debug)]
struct HamxAttack {
    attack: u32,
    scale: f64,
}

impl Headb2 {
    fn hamx(self, count: usize) -> f64 {
        if count >= self.hamx_count {
            self.hamx_scale
        } else {
            1.
        }
    }
}
pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    k: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let trait_bb = &d["traitBb"];
    let t0 = &d["namedTalents"][0]["bb"];
    let t1 = &d["namedTalents"][1]["bb"];
    match k.id.as_str() {
        "skchr_headb2_1" => {
            attack_bonus(k, bb);
            push_mod(&mut k.mods, "aspd", n(bb, "attack_speed", 0.));
        }
        "skchr_headb2_2" => {
            k.kind = SkillKind::Toggle;
            k.rule = SkillTrigger::SpFull;
            k.range = grid(&d["skill"]["rangeGrid"]);
        }
        _ => {
            k.duration = 277. / 30.;
            k.attack.enabled = true;
            k.attack.no_attack = true;
            push_mod(&mut k.mods, "atkPct", n(bb, "atk_base", 0.));
        }
    }
    u.kit_config = Some(std::sync::Arc::new(Headb2 {
        splash: n(t0, "damage_scale", 1.),
        high: n(t0, "attack@splash_atk_scale", 0.),
        slow: n(t0, "attack@sluggish", 0.),
        tide_atk: n(t1, "atk", 0.),
        tide_def: n(t1, "def", 0.),
        student: n(t1, "scale_bonus", 1.),
        sp: n(bb, "sp_per_highland", 0.),
        atk: [n(bb, "atk", 0.), n(bb, "headb2_s_2[second].atk", 0.)],
        def: [n(bb, "def", 0.), n(bb, "headb2_s_2[second].def", 0.)],
        hammer: n(bb, "atk_scale", 1.),
        share: n(trait_bb, "attack@atk_scale_2", 0.5),
        step: n(bb, "atk_step", 0.),
        bonus: n(bb, "splash_atk_scale_bonus", 1.),
        bind: n(bb, "unmovable", 1.),
        hamx_count: n(trait_bb, "cnt", f64::INFINITY) as usize,
        hamx_scale: n(trait_bb, "atk_scale_e", 1.),
    }));
    Ok(())
}
fn tide(b: &mut Battle, i: usize, c: Headb2) {
    let a = &b.actors()[i];
    let on = a.active && a.alive && !a.hidden;
    let share = |a: &Actor| {
        let student = matches!(
            a.character_id(),
            Some(
                "char_196_sunbr"
                    | "char_115_headbr"
                    | "char_194_leto"
                    | "char_405_absin"
                    | "char_195_glassb"
                    | "char_197_poca"
                    | "char_1051_headb2"
            )
        );
        if student { c.student } else { 1. }
    };
    let all = 0..b.actors().len();
    b.lease_strongest_by(
        all,
        TIDE,
        i,
        |b, j| {
            let a = &b.actors()[j];
            (on && a.is_operator() && a.alive && !a.hidden)
                .then(|| (c.tide_atk + c.tide_def) * share(a))
        },
        |b, j, _| {
            let m = share(&b.actors()[j]);
            json!({"atkPct":c.tide_atk*m,"defPct":c.tide_def*m})
        },
    );
}
#[derive(Clone)]
struct Round {
    unit: usize,
    seq: u32,
    atk: f64,
    c: Headb2,
    /// Use the number of targets selected by the triggering attack.
    scale: f64,
    s3: bool,
    seen: Rc<RefCell<HashSet<Tile>>>,
}
impl Round {
    fn schedule(&self, b: &mut Battle, p: Tile, depth: usize, delay: f64) {
        let s = self.clone();
        if s.c.sp > 0. {
            b.gain_skill_points(s.unit, s.c.sp, SpSource::Talent, SpGainOptions::default());
        }
        b.after_effect(delay, false, move |b| {
            let a = &b.actors()[s.unit];
            if !a.alive || a.hidden || a.deployment() != s.seq {
                return;
            }
            let cross = CROSS.map(|(r, c)| (p.0 + r, p.1 + c));
            let targets = b.enemies_on_tiles(&cross, TileCoverage::Occupied, false);
            for j in targets {
                if !b.actors()[j].alive {
                    continue;
                }
                let mut d = DamageEvent::classified_sourceless(
                    DamageType::Phys,
                    s.atk * s.c.high * (if s.s3 { s.c.bonus } else { 1. }) * s.scale,
                    Some(s.unit),
                    None,
                    DamagePath::Ranged,
                    AttackType::Splash,
                );
                d.off_target = true;
                d.tags = vec!["headb2Highland"];
                b.deal_damage(j, d);
                if b.actors()[j].alive && (s.s3 || s.c.slow > 0.) {
                    let (status, t) = if s.s3 {
                        (Status::Bind, s.c.bind)
                    } else {
                        (Status::Sluggish, s.c.slow)
                    };
                    b.apply_status(Some(s.unit), j, StatusEvent::new(status, t));
                }
            }
            if depth > 0 {
                for &next in &cross[1..] {
                    if b.battlefield().terrain_high(next)
                        && s.seen.borrow_mut().insert(next)
                    {
                        s.schedule(b, next, depth - 1, 0.125);
                    }
                }
            }
        });
    }
}
fn round(b: &mut Battle, i: usize, (x, y): (f64, f64), depth: usize, s3: bool, scale: f64) {
    let a = &b.actors()[i];
    let Some(c) = a.unit_config::<Headb2>().copied() else {
        return;
    };
    if !a.alive || a.hidden {
        return;
    }
    let state = Round {
        unit: i,
        seq: a.deployment(),
        atk: a.attack(),
        c,
        scale,
        s3,
        seen: Rc::default(),
    };
    let mut tiles = Vec::new();
    for row in (y - 1.).floor() as i32..=(y + 1.).ceil() as i32 {
        for col in (x - 1.).floor() as i32..=(x + 1.).ceil() as i32 {
            let dx = ((col as f64 - x).abs() - 0.5).max(0.);
            let dy = ((row as f64 - y).abs() - 0.5).max(0.);
            // Tiles come from the whole map, so the highlands beside a field count too.
            if dx * dx + dy * dy <= 1. + 1e-9 && b.battlefield().terrain_high((row, col))
            {
                tiles.push((row, col));
            }
        }
    }
    state.seen.borrow_mut().extend(&tiles);
    for p in tiles {
        state.schedule(b, p, depth, 0.1);
    }
}
fn hammer(b: &mut Battle, i: usize, depth: usize, c: Headb2) {
    let a = &b.actors()[i];
    let (fr, fc) = match a.dir.as_str() {
        "UP" => (1, 0),
        "DOWN" => (-1, 0),
        "LEFT" => (0, -1),
        _ => (0, 1),
    };
    let (r, col) = a.tile();
    let (x, y) = (a.x + fc as f64, a.y + fr as f64);
    let atk = a.attack();
    // Hammer: every enemy whose body touches the tile, in her usual target priority.
    let mut main_targets = b.enemies_on_tiles(&[(r + fr, col + fc)], TileCoverage::Collider, false);
    b.sort_enemy_targets(
        i,
        &mut main_targets,
        a.unit_content()
            .and_then(|content| content.profile.priority),
    );
    let main = main_targets.first().copied();
    let others: Vec<_> = b
        .foes_overlapping_circle((x, y), 1.5)
        .into_iter()
        .filter(|&j| Some(j) != main && !b.actors()[j].is_flying())
        .collect();
    let hamx = c.hamx(usize::from(main.is_some()) + others.len());
    let scale = c.hammer * hamx;
    for j in main.into_iter().chain(others) {
        if !b.actors()[j].alive {
            continue;
        }
        let mut d = DamageEvent::classified(
            Some(i), DamageType::Phys, atk * scale,
            DamagePath::Melee,
            if Some(j) == main { AttackType::Normal } else { AttackType::Splash },
        );
        d.is_skill = true;
        d.tags = vec!["skill", "headb2Hammer"];
        if Some(j) != main {
            d.amount *= c.share;
            d.multiplier = c.splash;
            d.off_target = true;
        }
        b.deal_damage(j, d);
    }
    round(b, i, (x, y), depth, true, hamx);
}
fn s3_strike(b: &mut Battle, i: usize, seq: u32, n: usize, done: &Cell<usize>, c: Headb2) {
    let a = &b.actors()[i];
    if !a.alive
        || a.hidden
        || !a.active
        || a.deployment() != seq
        || a.content.get::<Casts>().is_none_or(|s| s.0 != n)
        || a.flag(Flag::Stun)
    {
        return;
    }
    let depth = done.get();
    hammer(b, i, depth, c);
    done.set(depth + 1);
    if c.step != 0. {
        b.actor_mut(i)
            .put(Buff::new(STEP, json!({"atkPct":c.step*(depth+1) as f64})));
    }
}

pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, i| {
        let Some(c) = b.actors()[i].unit_config::<Headb2>().copied() else {
            return;
        };
        if c.tide_atk != 0. || c.tide_def != 0. {
            b.hold_aura_on(i, Watch::ANYONE, move |b| tide(b, i, c));
            b.hooks_mut()
                .on_skill_start
                .on_owned(i, 1, false, |b, unit, _| {
                    if let Some(c) = b.actors()[unit].unit_config::<Headb2>().copied()
                        && b.hook_owner() == Some(unit)
                    {
                        tide(b, unit, c);
                    }
                });
        }
    });
    h.on_deploy.on(0, false, |b, i, _| {
        if b.actors()[i].unit_config::<Headb2>().is_some() {
            b.actor_mut(i).content_mut().insert(Casts::default());
        }
    });
    h.on_skill_open.on(0, false, |b, i, k| {
        let Some(c) = b.actors()[i].unit_config::<Headb2>().copied() else {
            return;
        };
        let a = b.actor_mut(i);
        let cast = a.content_mut().get_or_default::<Casts>();
        cast.0 += 1;
        let n = cast.0;
        if k.id == SKILLS[1] {
            let index = usize::from(n > 1);
            a.put(Buff::new(
                S2,
                json!({"atkPct":c.atk[index],"defPct":c.def[index]}),
            ));
            if n == 1 {
                a.set_skill_time_left(Some(k.duration));
            }
        }
    });
    // The first S3 strike is the spell, at frame 33 of the clip. The others follow at frames
    // 84, 133, 182 and 233.
    h.on_skill_spell.on(0, false, |b, i, k| {
        let Some(c) = b.actors()[i].unit_config::<Headb2>().copied() else {
            return;
        };
        if k.id == SKILLS[2] {
            let a = &b.actors()[i];
            let seq = a.deployment();
            let n = a.content.get::<Casts>().map_or(0, |s| s.0);
            let done = Rc::new(Cell::new(0));
            s3_strike(b, i, seq, n, &done, c);
            for frame in [84, 133, 182, 233] {
                let done = done.clone();
                b.after_effect((frame - 33) as f64 / 30., false, move |b| {
                    s3_strike(b, i, seq, n, &done, c);
                });
            }
        }
    });
    h.on_skill_tick.when(|_, k| k.id == SKILLS[1], |b, i, _| {
        if b.actor_mut(i).advance_skill_time() {
            b.end_skill(i);
        }
    });
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        if b.actors()[i].unit_config::<Headb2>().is_some() {
            b.actor_mut(i).remove(S2);
            b.actor_mut(i).remove(STEP);
        }
    });
    h.on_skill_end.on(0, false, |b, i, _| {
        if b.actors()[i].unit_config::<Headb2>().is_none() {
            return;
        }
        for j in 0..b.actors().len() {
            let a = b.actor_mut(j);
            if a.buffs.iter().any(|f| f.key == TIDE && f.source == Some(i)) {
                a.remove(TIDE);
            }
        }
    });
    h.on_damage_hit.from_kit::<Headb2>(5, false, |b, j, d| {
        let Some(i) = d.source.filter(|_| d.is_attack() && d.normal_or_splash()) else {
            return;
        };
        let a = &b.actors()[i];
        let Some(c) = a
            .unit_config::<Headb2>()
            .copied()
            .filter(|c| c.hamx_scale != 1.)
        else {
            return;
        };
        let attack = a.attack_count();
        let scale =
            if let Some(cache) = a.content.get::<HamxAttack>().filter(|v| v.attack == attack) {
                cache.scale
            } else {
                // One melee attack shares the primary target's count across every splash hit.
                let (x, y) = b.actors()[j].position();
                let count = b
                    .foes_overlapping_circle((x, y), 1.)
                    .into_iter()
                    .filter(|&t| t != j && !b.actors()[t].is_flying())
                    .count();
                let scale = c.hamx(1 + count);
                b.actor_mut(i).content_mut().insert(HamxAttack { attack, scale });
                scale
            };
        d.amount *= scale;
    });
    h.on_damage_hit.from_kit::<Headb2>(0, false, |b, _, d| {
        if d.is_attack() && d.attack_type == AttackType::Splash && !d.tags.contains(&"headb2Hammer") {
            if let Some(c) = d.source.and_then(|i| b.actors()[i].unit_config::<Headb2>()) {
                d.multiplier *= c.splash;
            }
        }
    });
    h.on_live_attack_landed
        .on(0, false, |b, i, p, _| {
            let a = &b.actors()[i];
            let scale = a
                .content
                .get::<HamxAttack>()
                .filter(|v| v.attack == a.attack_count())
                .map_or(1., |v| v.scale);
            round(b, i, p, 0, false, scale);
        });
}
