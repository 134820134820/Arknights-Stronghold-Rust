use super::*;
use simcore_engine::engine::{Buff, BuffTicker, hooks::Hooks};
use std::rc::Rc;
pub(super) const SKILLS: &[&str] = &["skchr_rosesa_1", "skchr_rosesa_2"];
#[derive(Debug, Copy, Clone)]
struct Salt {
    heal: f64,
    // Only S2 delays allies' damage; S1 is a next-heal charge.
    delay: bool,
    scale: f64,
    duration: f64,
    interval: f64,
}
pub(super) fn configure(
    u: &mut UnitContent,
    d: &Value,
    s: &mut SkillContent,
) -> Result<(), String> {
    let bb = &d["skill"]["bb"];
    let t = &d["namedTalents"][0]["bb"];
    let delay = s.id == SKILLS[1];
    if s.id == SKILLS[0] {
        // S1 is the common skill that strengthens the next heal.
        *s = generic_skill(d)?.ok_or("Rosesa S1 skill missing")?;
    } else {
        bat_layered(
            &d["skill"],
            &mut s.mods,
            bat_mod(n(bb, "base_attack_time", 0.), u.stats.bat, false),
        );
    }
    // The module adds the tile [0, 3] to the base range.
    if yes(d, "moduleActive") && !u.range.contains(&[0, 3]) {
        u.range.push([0, 3]);
    }
    u.talents.push(Talent::Permanent {
        key: "rosesa:t1".into(),
        mods: vec![("atkPct".into(), n(t, "atk", -0.05))],
    });
    u.kit_config = Some(Rc::new(Salt {
        heal: n(t, "heal_scale", 1.15),
        delay,
        scale: n(bb, "attack@damage_scale", 0.8),
        duration: n(bb, "attack@final_duration", 5.),
        interval: n(bb, "attack@interval", 1.).max(0.1),
    }));
    Ok(())
}
pub(super) fn install(h: &mut Hooks) {
    h.install_unit.on(0, false, |b, i| {
        let Some(c) = b.actors()[i].unit_config::<Salt>().copied() else {
            return;
        };
        // Talent (`heal_scale`): it holds on the operators in her range while she is deployed and ends as soon as
        // they leave. The bonus of each Rosesa counts separately.
        b.hooks_mut().on_tick.on_owned(i, 0, false, move |b, _| {
            let on = b.actors()[i].is_alive() && !b.actors()[i].is_hidden();
            let key = format!("rosesa:heal:{}", i + 1);
            let allies: Vec<usize> = b.ally_indices().collect();
            b.lease_aura(
                allies,
                &key,
                None,
                Some(i),
                |b, j| {
                    let a = &b.actors()[j];
                    on && a.is_alive()
                        && !a.is_hidden()
                        && !a.is_device()
                        && b.in_current_range(i, j)
                        && (i == j || !a.is_isolated())
                        && a.is_operator()
                },
                || {
                    let mut v = Buff::new(&key, serde_json::json!({"healingTakenMul":c.heal}));
                    v.source = Some(i);
                    v
                },
            );
        });
        if !c.delay {
            return;
        }
        // hit records the converted instance before damaged converts its settled amount.
        b.hooks_mut()
            .on_damage_hit
            .on_owned(i, -5, false, |b, j, d| {
                let i = b.hook_owner().unwrap();
                let a = &b.actors()[i];
                if b.actors()[j].is_operator()
                    && matches!(d.kind, DamageType::Phys | DamageType::Arts)
                    && a.active
                    && a.alive
                    && b.in_current_range(i, j)
                {
                    d.multiplier *= a.unit_config::<Salt>().unwrap().scale;
                    d.mark::<Salt>(i);
                }
            });
        b.hooks_mut()
            .on_damage_taken
            .on_owned(i, 0, false, |b, j, d, amount| {
                let i = b.hook_owner().unwrap();
                if !b.actors()[j].alive || amount <= 0. || !d.marked_by::<Salt>(i) {
                    return;
                }
                let c = *b.actors()[i].unit_config::<Salt>().unwrap();
                let per = amount * (1. - c.scale)
                / c.scale.max(1e-6)
                / (c.duration / c.interval).round().max(1.);
                let mut v = Buff::new("rosesa:dot", Value::Null);
                v.left = c.duration + 1e-6;
                // The damage-over-time buff itself has no source; the enemy that dealt the original hit is
                // kept separately.
                let seq = b.actors()[j].assign_buff_seq(&mut v);
                let src = d.source.filter(|&src| b.actors()[src].is_enemy());
                {
                    let a = b.actor_mut(j);
                    let (live, content) = a.buffs_and_content_mut();
                    let sources = &mut content.get_or_default::<DotSources>().0;
                    sources.retain(|(id, _)| live.iter().any(|v| v.seq == *id));
                    sources.push((seq, src));
                }
                v.ticker = Some(BuffTicker {
                    interval: c.interval,
                    acc: 0.,
                    data: per,
                    tick: |b, j, v| {
                        let source = b.actors()[j]
                            .content
                            .get::<DotSources>()
                            .and_then(|s| s.0.iter().find(|(id, _)| *id == v.seq))
                            .and_then(|(_, s)| *s);
                        if let Some(ticker) = v.ticker {
                            b.apply_skipped_loss(j, ticker.data, source, &[]);
                        }
                    },
                });
                v.independent_limit = Some(1000);
                b.actor_mut(j).put(v);
            });
    });
}
#[derive(Debug, Default)]
struct DotSources(Vec<(u64, Option<usize>)>);
