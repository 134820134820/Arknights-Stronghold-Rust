use super::*;
use simcore_model::grid::Tile;
pub(super) mod chest;

struct Context<'a> {
    player: &'a Value,
    mark: &'a Value,
    buff: &'a Value,
    tag: &'a str,
}

impl Context<'_> {
    fn unit(&self) -> Option<usize> {
        // A targeted strategy requires a live instance ID even when its original tile is reused.
        let uid = self.mark["uid"].as_u64().filter(|&uid| uid > 0)?;
        list(&self.player["units"])
            .iter()
            .position(|unit| s(&unit["kind"]) != "token" && unit["uid"].as_u64() == Some(uid))
    }

    fn tile(&self) -> Result<Tile, String> {
        let coordinate = |key: &str| i32::try_from(self.mark[key].as_i64()?).ok();
        coordinate("row")
            .zip(coordinate("col"))
            .ok_or_else(|| unsupported("command mark location", self.tag))
    }
}

type Handler = fn(&Context<'_>, &mut PlayerEffects) -> Result<(), String>;
include!(concat!(env!("OUT_DIR"), "/marks.rs"));

pub(super) fn install(
    player: &Value,
    data: &Value,
    effects: &mut PlayerEffects,
) -> Result<(), String> {
    for mark in list(&player["commandMarks"]) {
        let chest = mark["enemyId"] == chest::CHEST;
        if chest {
            chest::collect(player, mark, effects)?;
        }
        let tag = s(&mark["tag"]);
        if tag.is_empty() {
            continue;
        }
        let buffs = &data["effects"][tag];
        if !chest
            && (!mark["enemyId"].is_null() || (buffs.is_null() && !enabled(&mark["prepApplied"])))
        {
            return Err(unsupported("command mark", tag));
        }
        for buff in list(buffs) {
            if let Some(handler) = lookup(s(&buff["bbKey"])) {
                handler(
                    &Context {
                        player,
                        mark,
                        buff,
                        tag,
                    },
                    effects,
                )?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targeted_strategy_marks_follow_the_original_instance_only() {
        let mut player = json!({"units":[{"uid":18,"row":2,"col":3},{"uid":19},{"uid":0},{}]});
        let target = |player: &Value, mark: Value| {
            Context {
                player,
                mark: &mark,
                buff: &Value::Null,
                tag: "",
            }
            .unit()
        };
        assert_eq!(target(&player, json!({"uid":18})), Some(0));
        player["units"][0]["uid"] = json!(20);
        for mark in [
            json!({"uid":18}),
            json!({"uid":0}),
            json!({"uid":-1}),
            json!({}),
        ] {
            assert_eq!(target(&player, mark), None);
        }
    }

    #[test]
    fn untagged_marks_do_not_install_battle_effects() {
        let mut effects = PlayerEffects::default();
        let mut player = json!({"commandMarks":[
            {"id":34,"round":10,"uid":32,"event":"SERVER_PREP_FIN","count":1},
            {"id":35,"round":10,"uid":32,"layerCapBonus":10},
            {"row":1,"col":2},
            {"tag":"","itemId":"unused"}
        ]});
        assert_eq!(install(&player, &Value::Null, &mut effects), Ok(()));
        player["commandMarks"][0]["tag"] = json!("unknown");
        assert_eq!(
            install(&player, &Value::Null, &mut effects),
            Err("unsupported command mark unknown".into())
        );
    }
}
