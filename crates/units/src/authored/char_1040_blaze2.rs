use simcore_engine::engine::Beat;
use simcore_engine::engine::Cadence;
use super::{tier5::*, *};
use serde_json::json;
use simcore_engine::engine::{
    Attr, Actor, Battle, Buff, DamageEvent, Flag, HealOptions, SpGainOptions, SpSource,
    stage::COLS,
};

const S1: &str = "skchr_blaze2_1";
const S2: &str = "skchr_blaze2_2";
const S3: &str = "skchr_blaze2_3";
pub(super) const SKILLS: &[&str] = &[S1, S2, S3];

const NEARBY_RADIUS: f64 = 1.7; // Reach of the burn around her, in tiles.
const SPLASH_RADIUS: f64 = 1.7; // S3's splash radius.
const MELT_ATK: &str = "blaze2:meltAtk"; // 熔点引爆's bonus.
const AID: &str = "blaze2:aid";
const GROUND: &str = "blaze2:ground";
const UNDEAD: f64 = 0.3; // Seconds nothing can hurt her as she falls.
const DOWNED: &str = "blaze2:downed"; // Her fall has been answered.

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
enum SelectedSkill {
    Aid,
    Ground,
    Ammo,
}

#[derive(Debug, Copy, Clone)]
struct Blaze {
    skill: SelectedSkill,
    arts: f64,
    burn: f64,
    radius: f64,
    duration: f64,
    interval: f64,
    move_mul: f64,
    hp_cost: f64,
    burn_bonus: f64,
    refill: usize,
    melt: f64,
    heal: f64,
    regen: f64,
    stun: f64,
    shield: f64,
    burst_scale: f64,
    burst_sp: f64,
    melt_atk: f64,
    melt_duration: f64,
    /// Module Y: the downed counter's ATK scale, its burn
    /// share of the arts damage dealt, and the SP on revival. Zero without that module.
    counter: f64,
    counter_burn: f64,
    revive_sp: f64,
}

#[derive(Debug, Default)]
struct State {
    downed: bool,
    tiles: Option<Vec<u16>>,
    /// Tiles her attack struck since the last look at the ground.
    struck: Vec<u16>,
    elapsed: Beat,
}

pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let raw = &d["skill"];
    let bb = &raw["bb"];
    let melt = &d["namedTalents"][0]["bb"];
    let rebirth = &d["namedTalents"][1]["bb"];
    let skill = match s.id.as_str() {
        S1 => {
            s.kind = if s.charges > 1 {
                SkillKind::Charges
            } else {
                SkillKind::Instant
            };
            SelectedSkill::Aid
        }
        S2 => {
            s.kind = SkillKind::Duration;
            s.max_targets = Some(n(bb, "attack@max_target", 3.).max(1.) as usize);
            SelectedSkill::Ground
        }
        _ => {
            s.kind = SkillKind::Ammo;
            s.ammo = n(bb, "attack@trigger_time", 18.) as usize;
            s.attack.enabled = true;
            s.attack.splash_radius = Some(SPLASH_RADIUS);
            s.attack.cached_atk = true;
            SelectedSkill::Ammo
        }
    };
    if skill != SelectedSkill::Aid {
        attack_bonus(s, bb);
        bat_layered(
            &d["skill"],
            &mut s.mods,
            bat_pct(n(bb, "base_attack_time", 0.), u.stats.bat),
        );
        s.range = grid(&raw["rangeGrid"]);
    }
    u.install_owned_hooks = Some(install_owned);
    u.kit_config = Some(std::sync::Arc::new(Blaze {
        skill,
        arts: n(bb, "atk_scale", 0.),
        burn: n(
            bb,
            if skill == SelectedSkill::Aid {
                "element_multiplier"
            } else {
                "element_damage_scale"
            },
            0.,
        ),
        radius: n(bb, "range_radius", 1.5),
        duration: n(bb, "max_duration", 20.),
        interval: n(bb, "interval", 1.).max(0.1),
        // S2's tile slow adds to other movement-speed percentages.
        move_mul: n(bb, "move_speed", 0.),
        hp_cost: n(
            bb,
            if skill == SelectedSkill::Ground {
                "attack@hp_ratio"
            } else {
                "lose_hp_scale"
            },
            0.,
        ),
        burn_bonus: n(bb, "attack@atk_scale", 0.),
        refill: n(bb, "ammo_recover", 0.) as usize,
        melt: n(melt, "ep_damage_scale", 0.),
        heal: n(melt, "hp_ratio", 0.),
        regen: n(rebirth, "hp_recovery_per_sec_by_max_hp_ratio", 0.),
        stun: n(rebirth, "stun", 0.),
        shield: n(rebirth, "dynamic", 0.),
        burst_scale: n(&d["traitBb"], "damage_scale", 1.),
        burst_sp: n(&d["moduleTalents"], "sp_recovery_per_sec", 0.),
        // The level-three module grants a ten-second
        // ATK bonus at the beginning of a burn burst.
        melt_atk: n(&d["moduleTalents"], "atk", 0.),
        melt_duration: n(&d["moduleTalents"], "duration", 0.),
        counter: n(&d["moduleTalents"], "damage_scale", 0.),
        counter_burn: n(&d["moduleTalents"], "ep_damage_ratio", 0.),
        revive_sp: n(&d["moduleTalents"], "sp", 0.),
    }));
    Ok(())
}

fn state(b: &mut Battle, i: usize) -> &mut State {
    b.actor_mut(i).content_mut().get_or_default::<State>()
}

#[derive(Debug, Default)]
struct BurnReceipts(Vec<f64>);

/// Deals `hit` to `j`, then burn buildup from the same source for `ratio` of the Arts damage that got through.
fn burning_hit(b: &mut Battle, j: usize, mut hit: DamageEvent, ratio: f64) {
    let (source, credit, killer, tags) = (hit.source, hit.credit, hit.killer, hit.tags.clone());
    hit.mark::<BurnReceipts>(j);
    b.actor_mut(j)
        .content_mut()
        .get_or_default::<BurnReceipts>()
        .0
        .push(0.);
    b.deal_damage(j, hit);
    let dealt = b
        .actor_mut(j)
        .content_mut()
        .get_or_default::<BurnReceipts>()
        .0
        .pop()
        .unwrap_or_default();
    if dealt > 0. && ratio > 0. && b.actors()[j].alive {
        let mut burn = DamageEvent::classified(
            source, DamageType::Element, dealt * ratio,
            DamagePath::NotApplicable,
            AttackType::Normal,
        );
        burn.credit = credit;
        burn.killer = killer;
        burn.element = Some("burn");
        burn.tags = tags;
        b.deal_damage(j, burn);
    }
}

fn element_hit(b: &mut Battle, i: usize, j: usize, scale: f64, tag: &'static str) {
    let amount = b.actors()[i].attack() * scale;
    if amount > 0. && b.actors()[j].alive {
        let mut hit = DamageEvent::classified(
            Some(i), DamageType::Elemental, amount,
            DamagePath::NotApplicable,
            AttackType::None,
        );
        hit.element = Some("burn");
        hit.can_dodge = false;
        hit.tags = vec!["element", tag];
        b.deal_damage(j, hit);
    }
}

/// S1 on its ally: it burns the enemies around with the attack 烛煌 had when it started.
fn aid_pulse(b: &mut Battle, bearer: usize, buff: &Buff) {
    let (Some(i), Some(clock)) = (buff.source, buff.ticker) else { return };
    let c = *b.actors()[i].unit_config::<Blaze>().unwrap();
    for j in b.centre_foes_in_radius(b.actors()[bearer].position(), c.radius) {
        let mut hit = DamageEvent::classified_sourceless(
            DamageType::Arts, clock.data * c.arts, None, Some(i),
            DamagePath::NotApplicable,
            AttackType::Normal,
        );
        hit.is_skill = true;
        hit.tags = vec!["skill", "blazeAid"];
        burning_hit(b, j, hit, c.burn);
    }
}

// S1 picks its ally at the cast's start; the buff is given when the spell lands.
fn start_aid(b: &mut Battle, i: usize) {
    let mut best = None;
    for (j, a) in b.actors().iter().enumerate() {
        if a.is_operator()
            && a.alive
            && !a.hidden
            && (i == j || !a.flag(Flag::Isolated))
            && b.in_current_range(i, j)
            && best.is_none_or(|k: usize| a.max_hp() > b.actors()[k].max_hp())
        {
            best = Some(j);
        }
    }
    b.set_spell_targets(i, best.into_iter().collect());
}

fn spell_aid(b: &mut Battle, i: usize, c: Blaze) {
    if let Some(j) = b.spell_targets(i).first().copied().filter(|&j| b.actors()[j].alive) {
        // One for every 烛煌: a later cast only fills up the running burn's time
        let mut buff = Buff::new(AID, Value::Null);
        buff.source = Some(i);
        buff.left = c.duration;
        buff.ticker = Some(Cadence::delayed(c.interval).ticker(b.actors()[i].attack(), aid_pulse));
        b.actor_mut(j).put_or_extend(buff);
    }
}

/// S2's effect on `enemy` standing on the burning `tile` of `source`.
#[derive(Clone, Copy, Debug)]
struct OnTile {
    source: usize,
    enemy: usize,
    tile: u16,
    burning: bool,
    /// Its next hit, once it is the enabled one.
    next: Option<f64>,
}

/// Every such effect, oldest first.
#[derive(Debug, Default)]
struct BurningGround(Vec<OnTile>);

/// The oldest burn slows and hits on entry, then once per second until the enemy leaves or the skill ends.
fn quench(b: &mut Battle) {
    let Some(ground) = b.content_mut().get_mut::<BurningGround>() else {
        return;
    };
    ground.0.iter_mut().for_each(|x| x.burning = false);
    let mut enemies: Vec<_> = ground.0.iter().map(|x| x.enemy).collect();
    enemies.dedup();
    for enemy in enemies {
        b.actor_mut(enemy).remove(GROUND);
    }
}

fn burning_ground(b: &mut Battle, now: f64, slots: &[usize]) {
    let mut lit: Vec<(usize, Vec<u16>)> = Vec::new();
    for &i in slots {
        if let Some(tiles) = b.actors()[i].content().get::<State>().and_then(|s| s.tiles.clone())
            && !tiles.is_empty()
        {
            lit.push((i, tiles));
        }
    }
    if lit.is_empty() && b.content().get::<BurningGround>().is_none_or(|g| g.0.is_empty()) {
        return;
    }
    let mut struck: Vec<(usize, Vec<u16>)> = Vec::new();
    for &(i, _) in &lit {
        let tiles = std::mem::take(&mut b.actor_mut(i).content_mut().get_or_default::<State>().struck);
        struck.push((i, tiles));
    }
    let mut held = std::mem::take(&mut b.content_mut().get_or_default::<BurningGround>().0);
    let mut stood: Vec<usize> = held.iter().map(|x| x.enemy).collect();
    // Burning ground checks occupied tiles, without the extra attack-range collider.
    let on = |a: &Actor, key: u16| {
        let key = i32::from(key);
        a.alive && !a.hidden && !a.is_flying() && a.body_tile_reach((key / COLS, key % COLS)) == 0
    };
    held.retain(|x| {
        lit.iter().any(|(i, tiles)| *i == x.source && tiles.contains(&x.tile)) && on(&b.actors()[x.enemy], x.tile)
    });
    for (source, tiles) in lit {
        for tile in tiles {
            for (enemy, a) in b.actors().iter().enumerate() {
                if a.is_enemy()
                    && on(a, tile)
                    && !held.iter().any(|x| (x.source, x.enemy, x.tile) == (source, enemy, tile))
                {
                    held.push(OnTile { source, enemy, tile, burning: true, next: None });
                    stood.push(enemy);
                }
            }
        }
    }
    let (mut relit, others): (Vec<_>, Vec<_>) = held.into_iter().partition(|x: &OnTile| {
        !x.burning && struck.iter().any(|(i, tiles)| *i == x.source && tiles.contains(&x.tile))
    });
    held = others;
    relit.iter_mut().for_each(|x| (x.burning, x.next) = (true, None));
    held.append(&mut relit);
    stood.sort_unstable();
    stood.dedup();
    let mut due = Vec::new();
    for enemy in stood {
        let enabled = held.iter_mut().find(|x| x.enemy == enemy && x.burning);
        let slowed = b.actors()[enemy].buffs().iter().find(|f| f.key == GROUND).map(|f| f.source);
        let Some(x) = enabled else {
            b.actor_mut(enemy).remove(GROUND);
            continue;
        };
        if slowed != Some(Some(x.source)) {
            let c = b.actors()[x.source].unit_config::<Blaze>().unwrap();
            let mut slow = Buff::new(GROUND, json!({"movePct": c.move_mul}));
            slow.source = Some(x.source);
            b.actor_mut(enemy).put(slow);
        }
        if now + 1e-9 >= x.next.unwrap_or(now) {
            x.next = Some(x.next.unwrap_or(now) + 1.);
            due.push((x.source, enemy));
        }
    }
    b.content_mut().get_or_default::<BurningGround>().0 = held;
    for (i, j) in due {
        if b.actors()[j].alive {
            let c = *b.actors()[i].unit_config::<Blaze>().unwrap();
            let mut hit = DamageEvent::classified(
                Some(i), DamageType::Arts, b.actors()[i].attack() * c.arts,
                DamagePath::NotApplicable,
                AttackType::Normal,
            );
            hit.is_skill = true;
            hit.tags = vec!["skill", "blazeGround"];
            burning_hit(b, j, hit, c.burn);
        }
    }
}

// Tick of the buff that revives her after a fatal hit.
fn revive(b: &mut Battle, i: usize, buff: &Buff) {
    let a = &b.actors()[i];
    let Some(c) = a.unit_config::<Blaze>().copied() else {
        return;
    };
    if buff
        .ticker
        .is_some_and(|t| t.data != f64::from(a.deployment()))
        || a.hp() < a.max_hp() - 1e-6
    {
        return;
    }
    let at = a.position();
    b.actor_mut(i).remove_by_seq(buff.seq);
    state(b, i).downed = false;
    b.renew_global_buffs(i);
    for j in b.foes_overlapping_circle(at, NEARBY_RADIUS) {
        b.status(i, j, Status::Stun, c.stun);
    }
    // On reviving at full HP, restore eight SP.
    if c.revive_sp > 0. {
        b.gain_skill_points(i, c.revive_sp, SpSource::Talent, SpGainOptions::default());
    }
}

// While downed, counter an enemy hit with Arts damage
// scaled from ATK, even if the barrier absorbs the hit.
// Apply burn buildup based on the actual Arts damage dealt.
fn downed_counter(b: &mut Battle, i: usize, hit: &DamageEvent) {
    let Some(c) = b.actors()[i].unit_config::<Blaze>().copied() else {
        return;
    };
    let Some(j) = hit.source else { return };
    if c.counter <= 0.
        || !state(b, i).downed
        || hit.tags.contains(&"hpLoss")
        || matches!(
            hit.kind,
            DamageType::Element | DamageType::Heal | DamageType::None
        )
        || !b.actors()[j].alive
        || b.actors()[j].is_enemy() == b.actors()[i].is_enemy()
    {
        return;
    }
    let mut counter = DamageEvent::classified(
        Some(i),
        DamageType::Arts,
        b.actors()[i].attack() * c.counter,
        DamagePath::NotApplicable,
        AttackType::Normal,
    );
    counter.tags = vec!["talent", "counter"];
    burning_hit(b, j, counter, c.counter_burn);
}

pub(super) fn install(h: &mut Hooks) {
    // One periodic check serves both the SP gain from element bursts and S2's burning tiles.
    h.install_unit.on(0, false, |b, i| {
        let Some(c) = b.actors()[i].unit_config::<Blaze>().copied() else {
            return;
        };
        if c.burst_sp > 0. {
            b.hold_aura_on(i, Watch::ANYONE, move |b| {
                let a = &b.actors()[i];
                let on = a.alive
                    && !a.hidden
                    && b.range_targets_in_index_order(i, false)
                        .iter()
                        .any(|&j| b.actors()[j].flag(Flag::BurstLock));
                b.hold_stats(i, "blaze2:module", on.then(|| [(Attr::SpRecoveryFlat, c.burst_sp)]));
            });
        }
    });
    on_kit_tick::<Blaze>(h, burning_ground);
    h.on_skill_open.on(0, false, |b, i, _| {
        let Some(c) = b.actors()[i].unit_config::<Blaze>().copied() else {
            return;
        };
        if c.skill == SelectedSkill::Aid {
            start_aid(b, i);
        } else {
            let s = state(b, i);
            s.elapsed.reset();
            if c.skill == SelectedSkill::Ground {
                s.tiles = Some(Vec::new());
            }
        }
    });
    h.on_skill_spell.on(0, false, |b, i, _| {
        if let Some(c) = b.actors()[i].unit_config::<Blaze>().copied()
            && c.skill == SelectedSkill::Aid
        {
            spell_aid(b, i, c);
        }
    });
    // The burning tiles go out when S2 ends.
    h.on_before_skill_cleanup.on(0, false, |b, i| {
        let on_field = b.actors()[i].alive;
        if let Some(s) = b.actor_mut(i).content_mut().get_mut::<State>()
            && s.tiles.take().is_some()
        {
            s.struck.clear();
            // One who leaves the field takes only her own ground with her.
            if on_field {
                quench(b);
            }
        }
    });
    // S2 sets fire to the tile under each enemy it hits.
    h.on_attack_hit.on(0, false, |b, i, j, impact| {
        if impact.is_skill()
            && b.actors()[j].is_enemy()
            && let (x, y) = b.actors()[j].position()
            && let Some(s) = b.actor_mut(i).content_mut().get_mut::<State>()
            && let Some(tiles) = &mut s.tiles
        {
            // Round to the nearest tile, halves up.
            let key = ((y + 0.5).floor() * f64::from(COLS) + (x + 0.5).floor()) as u16;
            if !tiles.contains(&key) {
                tiles.push(key);
            }
            s.struck.push(key);
        }
    });
    // Each S2 attack costs her HP.
    h.on_skill_attack_performed.on(0, false, |b, i, _| {
        if let Some(c) = b.actors()[i]
            .unit_config::<Blaze>()
            .filter(|c| c.skill == SelectedSkill::Ground)
        {
            b.apply_skipped_loss(i, b.actors()[i].max_hp() * c.hp_cost, Some(i), &[]);
        }
    });
    // The ammo skill costs her HP while it runs.
    h.on_skill_tick.on_kit::<Blaze>(|b, i, _| {
        let dt = b.dt();
        let Some(c) = b.actors()[i]
            .unit_config::<Blaze>()
            .copied()
            .filter(|c| c.skill == SelectedSkill::Ammo && c.hp_cost > 0.)
        else {
            return;
        };
        if b.actors()[i].alive && state(b, i).elapsed.advance(dt, Cadence::delayed(1.)) {
            b.apply_skipped_loss(i, b.actors()[i].max_hp() * c.hp_cost, Some(i), &[]);
        }
    });
    // The burning tiles and S1 need the damage their hits actually dealt.
    h.on_damage_applied.on(0, false, |b, j, hit, _, removed| {
        // Capture this hit's HP drop before other callbacks can change the target's HP.
        if hit.marked_by::<BurnReceipts>(j)
            && let Some(receipt) = b
                .actor_mut(j)
                .content_mut()
                .get_or_default::<BurnReceipts>()
                .0
                .last_mut()
        {
            *receipt = removed;
        }
    });
}

fn install_owned(b: &mut Battle, owner: usize) {
    let c = *b.actors()[owner].unit_config::<Blaze>().unwrap();
    let h = b.hooks_mut();
    h.on_element_burst
        .on_owned(owner, 0, false, |b, _, _, j, element| {
            let i = b.hook_owner().unwrap();
            let a = &b.actors()[i];
            if element != "burn" || !a.alive || a.hidden || !b.actors()[j].is_enemy() {
                return;
            }
            let c = *a.unit_config::<Blaze>().unwrap();
            // Heal and apply the module's ATK bonus before resolving
            // the burst damage. The hit therefore benefits from
            // the 10% ATK increase granted by that same burst.
            let options = HealOptions {
                ignore_heal_free: true,
                ..HealOptions::SELF
            };
            b.heal_with_options(i, i, b.actors()[i].max_hp() * c.heal, options);
            if c.melt_atk > 0.
                && c.melt_duration > 0.
                && b.actors()[i].alive
                && !b.actors()[i].hidden
            {
                // A new burst restarts the ten-second duration.
                let mut buff = Buff::new(MELT_ATK, json!({"atkPct": c.melt_atk}));
                buff.left = c.melt_duration;
                b.actor_mut(i).put(buff);
            }
            element_hit(b, i, j, c.melt, "blazeMelt");
        });
    h.on_deploy.on_owned(owner, 0, false, |b, i, _| {
        if b.hook_owner() == Some(i) {
            *state(b, i) = State::default();
        }
    });
    if c.counter > 0. {
        h.on_damage_landing.to_unit(owner, 0, false, |b, j, hit, _| {
            if b.hook_owner() == Some(j) {
                downed_counter(b, j, hit);
            }
        });
    }
    // The rebirth talent answers a fatal hit.
    h.on_fatal
        .on_owned(owner, fatal_order::TALENT, false, |b, i, _, _, outcome| {
            if b.hook_owner() != Some(i) {
                return;
            }
            let Some(c) = b.actors()[i].unit_config::<Blaze>().copied() else {
                return;
            };
            if *outcome == Fatal::Averted || state(b, i).downed {
                return;
            }
            *outcome = Fatal::Averted;
            state(b, i).downed = true;
            if b.actors()[i].active {
                b.end_skill(i);
            }
            b.release_held(i);
            b.shed_effects(i, &[]);
            let mut buff = Buff::new(
                DOWNED,
                mods(&[("hpRegenRatio", c.regen), ("blockCnt", -99.)]),
            );
            buff.set_absorption(c.shield);
            buff.flags = json!({"disarm":true,"noHeal":true,"silence":true,"sleepImmune":true});
            buff.ticker = Some(Cadence::delayed(0.2).ticker(f64::from(b.actors()[i].deployment()), revive));
            b.actor_mut(i).put(buff);
            // nothing can hurt her while she falls
            let mut undead = Buff::new("blaze2:undead", Value::Null);
            undead.left = UNDEAD;
            undead.flags = json!({"invulnerable":true,"undeadable":true});
            undead.on_expire = Some(|b, i, _| b.renew_global_buffs(i));
            b.actor_mut(i).put(undead);
        });
    h.on_before_status.on_owned(owner, 0, false, |b, _, j, event| {
        event.cancel |= b.hook_owner() == Some(j)
            && matches!(event.status, Status::Stun | Status::Freeze)
            && state(b, j).downed;
    });
    if c.burst_scale > 1. {
        h.on_damage_hit.from_unit(owner, 0, false, |b, i, j, hit| {
            let c = b.actors()[i].unit_config::<Blaze>().unwrap();
            burst_damage_up(b, j, hit, c.burst_scale);
        });
    }
    if c.skill == SelectedSkill::Ammo {
        h.on_damage_hit.from_unit(owner, 0, false, |b, i, j, hit| {
            // The last round can land after the skill ends.
            if hit.is_attack()
                && hit.is_skill
                && !hit.cancel
                && b.actors()[j].is_enemy()
                && b.actors()[j].in_burn_burst()
            {
                let scale = b.actors()[i].unit_config::<Blaze>().unwrap().burn_bonus;
                element_hit(b, i, j, scale, "blazeBurn");
            }
        });
        h.on_element_burst
            .on_owned(owner, 0, false, |b, _, _, _, element| {
                let i = b.hook_owner().unwrap();
                let a = b.actor_mut(i);
                if element == "burn" && a.alive && !a.hidden && a.ammo_skill_running() {
                    let c = *a.unit_config::<Blaze>().unwrap();
                    a.recover_ammo(c.refill);
                }
            });
    }
}
