
use super::*;
use serde_json::json;
use std::rc::Rc;

pub(super) const SKILLS: &[&str] = &["skchr_swire_1", "skchr_swire_2"];
const GUIDE: &str = "talent:swire_guide";
const INTERVAL: f64 = 0.2;
const NINE: [[i32; 2]; 9] = [
    [1, -1],
    [1, 0],
    [1, 1],
    [0, -1],
    [0, 0],
    [0, 1],
    [-1, -1],
    [-1, 0],
    [-1, 1],
];

#[derive(Debug)]
struct Guide {
    attack: f64,
    scale: f64,
    base_grid: Range,
    skill_grid: Option<Range>,
    native_v3: bool,
}

impl Guide {
    fn read(d: &Value) -> Self {
        let talent = &d["namedTalents"][0];
        let skill = &d["skill"];
        Self {
            attack: n(&talent["bb"], "atk", 0.),
            scale: n(&skill["bb"], "talent_scale", 1.),
            base_grid: grid(&talent["rangeGrid"])
                .filter(|g| !g.is_empty())
                .unwrap_or_else(|| NINE.to_vec()),
            skill_grid: (n(&skill["bb"], "talent_range_flag", 0.) > 0.)
                .then(|| grid(&skill["rangeGrid"]).filter(|g| !g.is_empty()))
                .flatten(),
            native_v3: matches!(
                d["id"].as_str(),
                Some("chess_char_3_27_a" | "chess_char_3_27_b")
            ),
        }
    }

    fn effect(&self, active: bool) -> (&[[i32; 2]], f64) {
        if active {
            (
                self.skill_grid.as_deref().unwrap_or(&self.base_grid),
                self.attack * self.scale,
            )
        } else {
            (&self.base_grid, self.attack)
        }
    }

    fn accepts_position(
        native_v3: bool,
        is_self: bool,
        position: Option<DeploymentPosition>,
    ) -> bool {
        if native_v3 {
            // Only other allies that qualify for melee deployment receive the aura.
            !is_self
                && matches!(
                    position,
                    Some(DeploymentPosition::Melee | DeploymentPosition::Either)
                )
        } else {
            matches!(position, None | Some(DeploymentPosition::Melee))
        }
    }
}

pub(super) fn configure(
    unit: &mut UnitContent,
    d: &Value,
    skill: &mut SkillContent,
) -> Result<(), String> {
    attack_bonus(skill, &d["skill"]["bb"]);
    unit.kit_config = Some(Rc::new(Guide::read(d)));
    unit.install_owned_hooks = Some(install);
    Ok(())
}

fn refresh(b: &mut Battle, i: usize) {
    let holder = &b.actors()[i];
    let config = holder.unit_config::<Guide>().unwrap();
    let native_v3 = config.native_v3;
    let (grid, attack) = config.effect(holder.active);
    let tiles: Vec<_> = b.tiles_in_grid(i, grid).collect();
    let interval = if native_v3 {
        simcore_engine::engine::DT
    } else {
        INTERVAL
    };
    tier3::aura_matching(b, i, GUIDE, interval, |b, j| {
        let ally = &b.actors()[j];
        (!ally.is_enemy()
            && !ally.hidden
            && !ally.is_device()
            && (j == i || !ally.is_isolated())
            && Guide::accepts_position(
                native_v3,
                j == i,
                ally.unit_content().and_then(|u| u.deployment_position),
            )
            && tiles.contains(&ally.tile()))
        .then(|| json!({"atkPct":attack}))
    });
}

fn install(b: &mut Battle, unit: usize) {
    let native_v3 = b.actors()[unit].unit_config::<Guide>().unwrap().native_v3;
    let interval = if native_v3 {
        simcore_engine::engine::DT
    } else {
        INTERVAL
    };
    b.every_owned_effect(unit, interval, true, move |b| {
        refresh(b, unit);
        true
    });
    let hooks = b.hooks_mut();
    hooks.on_skill_open.on_owned(unit, 0, false, |b, i, _| {
        if b.hook_owner() == Some(i) {
            refresh(b, i);
        }
    });
    hooks.on_skill_end.on_owned(unit, 0, false, |b, i, _| {
        if b.hook_owner() == Some(i) {
            refresh(b, i);
        }
    });
    if native_v3 {
        hooks.on_death.on_owned(unit, 0, false, |b, i| {
            if b.hook_owner() == Some(i) {
                tier3::aura_clear(b, i, GUIDE);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swire_s1_expands_and_doubles_while_s2_only_scales_the_guide() {
        let mut data = json!({
            "namedTalents":[{"bb":{"atk":0.12},"rangeGrid":[[0,0]]}],
            "skill":{"bb":{"talent_range_flag":1,"talent_scale":2},"rangeGrid":[[0,0],[2,0]]}
        });
        let s1 = Guide::read(&data);
        assert_eq!(s1.effect(false), (&[[0, 0]][..], 0.12));
        assert_eq!(s1.effect(true), (&[[0, 0], [2, 0]][..], 0.24));

        data["skill"]["bb"] = json!({"talent_scale":2.7,"atk":0.5});
        let s2 = Guide::read(&data);
        assert_eq!(s2.effect(true), (&[[0, 0]][..], 0.12 * 2.7));
    }

    #[test]
    fn v3_swire_aura_uses_melee_buildable_mask_and_excludes_holder() {
        let v3 = Guide::read(&json!({"id":"chess_char_3_27_b"})).native_v3;
        let v2 = Guide::read(&json!({"id":"chess_char_3_03_b"})).native_v3;
        assert!(Guide::accepts_position(
            v2,
            true,
            Some(DeploymentPosition::Melee)
        ));
        assert!(!Guide::accepts_position(
            v3,
            true,
            Some(DeploymentPosition::Melee)
        ));
        assert!(Guide::accepts_position(
            v3,
            false,
            Some(DeploymentPosition::Melee)
        ));
        assert!(Guide::accepts_position(
            v3,
            false,
            Some(DeploymentPosition::Either)
        ));
        assert!(!Guide::accepts_position(
            v3,
            false,
            Some(DeploymentPosition::Ranged)
        ));
        assert!(!Guide::accepts_position(v3, false, None));
    }
}
