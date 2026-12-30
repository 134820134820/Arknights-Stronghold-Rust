use super::*;
use std::rc::Rc;

#[derive(Clone, Copy, Debug)]
pub(super) enum Params {
    Defense { radius: f64, amount: f64 },
    Resistance { amount: f64 },
    // The chef grants nearby ground enemies and itself 25 resistance and 50 attack speed.
    Chef { radius: f64, res: f64, aspd: f64 },
}

pub(super) fn read(input: AbilityInput<'_>) -> Params {
    if input.record["key"] == "enemy_10229_agactr_2" {
        Params::Chef {
            radius: input.talent_or("AuraAttributeUp.range_radius", 2.5),
            res: input.talent_or("AuraAttributeUp.magic_resistance", 0.),
            aspd: input.talent_or("AuraAttributeUp.attack_speed", 0.),
        }
    } else if input.record["key"] == "enemy_1017_defdrn" {
        Params::Defense {
            radius: input.talent_or("defup.range_radius", 2.5),
            amount: input.talent_or("defup.def", 0.),
        }
    } else {
        Params::Resistance {
            amount: input.talent_or("magdef_add.magic_resistance", 0.),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) enum Targets {
    Operators,
    OtherEnemies,
    GroundEnemies,
    Phalanx,
    AllEnemies,
}

// An aura's effect lasts while the target stays in contact, and each source grants its own. Only the drones
// share a single effect across sources.
#[derive(Debug)]
pub(super) struct Aura {
    pub key: &'static str,
    pub radius: f64,
    pub targets: Targets,
    pub shared: Option<f64>,
    pub mods: Value,
}

impl Aura {
    pub fn install(self, b: &mut Battle, i: usize) {
        b.actor_mut(i).content_mut().insert(Rc::new(self));
        b.hooks_mut()
            .on_death_context
            .on_owned(i, 40, false, |b, j, _, _, _| {
                if b.hook_owner() == Some(j) {
                    update(b, j, false);
                }
            });
    }
}

pub(super) fn tick(b: &mut Battle, i: usize, _: &EnemyAbility) {
    update(b, i, true);
}

fn update(b: &mut Battle, i: usize, active: bool) {
    let source = &b.actors()[i];
    let Some(aura) = source.content().get::<Rc<Aura>>().cloned() else {
        return;
    };
    let (x, y) = source.position();
    let drone = matches!(aura.targets, Targets::Operators | Targets::OtherEnemies);
    let active = active && !source.is_hidden() && !(drone && source.flag(Flag::Silence));
    lease_on_contact(
        b,
        i,
        aura.key,
        aura.shared.map(|value| (value, &aura.mods)),
        |b, j| {
            let a = &b.actors()[j];
            active
                && a.is_alive()
                && !a.is_hidden()
                && match aura.targets {
                    Targets::Operators => a.is_default_ally(),
                    Targets::OtherEnemies => j != i && a.is_enemy(),
                    Targets::GroundEnemies | Targets::AllEnemies => a.is_enemy(),
                    Targets::Phalanx => {
                        j != i && matches!(a.key(), "enemy_1169_duphlx" | "enemy_1169_duphlx_2")
                    }
                }
                && a.overlaps_circle(x, y, aura.radius)
        },
        |b, j| match aura.targets {
            Targets::Operators => !b.actors()[j].is_target_free(),
            Targets::GroundEnemies => !b.actors()[j].is_flying(),
            _ => true,
        },
        || Buff::new(aura.key, aura.mods.clone()),
    );
}

pub(super) fn lease_on_contact(
    b: &mut Battle,
    i: usize,
    key: &'static str,
    shared: Option<(f64, &Value)>,
    inside: impl Fn(&Battle, usize) -> bool,
    admits: impl Fn(&Battle, usize) -> bool,
    make: impl Fn() -> Buff,
) {
    let previous: Vec<_> = (0..b.actors().len()).filter(|&j| b.in_aura(i, key, j)).collect();
    let covered = b.aura_members(i, key, inside, admits);
    let wants = |_: &Battle, j: usize| covered.contains(&j);
    let candidates = (0..b.actors().len()).filter(|j| !previous.contains(j) || !covered.contains(j));
    if let Some((value, mods)) = shared {
        b.lease_strongest(candidates, key, i, value, wants, |_, _| mods.clone());
    } else {
        b.lease_aura(candidates, key, None, Some(i), wants, || {
            let mut grant = make();
            grant.source = Some(i);
            grant
        });
    }
}

pub(super) const HOOKS: Hooks = Hooks {
    spawn: Some(|b, i, ability| {
        let aura = match *ability.config::<Params>().unwrap() {
            Params::Defense { radius, amount } => Aura {
                key: "ab:defdrn",
                radius,
                targets: Targets::OtherEnemies,
                shared: Some(amount),
                mods: json!({"defFlat":amount}),
            },
            Params::Resistance { amount } => {
                let range = b.actors()[i].enemy_definition().unwrap().range_radius;
                Aura {
                    key: "ab:mrfly",
                    radius: if range == 0. { 2.5 } else { range },
                    targets: Targets::OtherEnemies,
                    shared: Some(amount),
                    mods: json!({"resFlat":amount}),
                }
            }
            Params::Chef { radius, res, aspd } => Aura {
                key: "ab:agactr",
                radius,
                targets: Targets::GroundEnemies,
                shared: None,
                mods: json!({"resFlat":res,"aspd":aspd}),
            },
        };
        aura.install(b, i);
    }),
    tick_hidden: true,
    tick: Some(tick),
    ..Hooks::EMPTY
};
