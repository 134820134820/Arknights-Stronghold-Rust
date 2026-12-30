//! Which of an enemy's skills it may pick while blocked and while not blocked, and which silence holds back.
//!
//! A blocked enemy picks only skills of the COMBAT family, an unblocked one only skills of the ATTACK family.
//! A skill with mask 1 is therefore never cast while blocked, one with mask 2 only while blocked, and one with
//! mask 3 in both cases.
use serde_json::Value;
use simcore_engine::engine::Actor;

/// Bits of a skill's family mask: usable while unblocked (ATTACK) and while blocked (COMBAT).
pub(super) const ATTACK: u8 = 1;
pub(super) const COMBAT: u8 = 2;

/// Enemy, skill, family mask, and whether the skill can be cast while silenced.
#[rustfmt::skip]
const SKILLS: &[(&str, &str, u8, bool)] = &[
    ("enemy_10001_trslim", "StartRun", 3, false),
    ("enemy_10003_trwlpl_2", "Eat", 31, false),
    ("enemy_10027_vtsk", "Appear", 3, true),
    ("enemy_10027_vtsk", "MultiCombat", 2, false),
    ("enemy_10034_cnvsax", "fire", 3, false),
    ("enemy_10044_wintun", "BlockedBoom", 3, false),
    ("enemy_10065_ftzlc", "onfire", 3, true),
    ("enemy_10077_mpbarr", "Spawn", 3, false),
    ("enemy_10085_hllevi_2", "Roar", 3, false),
    ("enemy_10087_hlchgr", "ForeverEnhance", 3, true),
    ("enemy_10116_ymgtop", "spin_begin", 3, true),
    ("enemy_10116_ymgtop", "spin_end", 3, true),
    ("enemy_10116_ymgtop", "SwitchModeTrigger", 3, false),
    ("enemy_10118_ymgprc", "PowerAttack", 3, false),
    ("enemy_10123_uareap", "SkyProjectile", 3, false),
    ("enemy_10141_xdpeng_2", "switch", 3, false),
    ("enemy_1040_bombd", "boomb", 3, true),
    ("enemy_1045_hammer", "stuncombat", 3, false),
    ("enemy_1045_hammer_2", "stuncombat", 3, false),
    ("enemy_1104_lfkght", "AtkDesWeaken", 3, false),
    ("enemy_1104_lfkght_3", "AtkDesWeaken", 3, false),
    ("enemy_1133_harchn", "SummonToken", 3, false),
    ("enemy_1133_harchn_2", "SummonToken", 3, false),
    ("enemy_1160_hvyslr", "stuncombat", 3, false),
    ("enemy_1160_hvyslr_2", "stuncombat", 3, false),
    ("enemy_1183_mlasrt", "PowerAttack", 3, false),
    ("enemy_1209_sfden", "InvisibleShield", 3, true),
    ("enemy_1209_sfden_2", "InvisibleShield", 3, true),
    ("enemy_1272_nhtank", "PollutedRangedAtk", 3, true),
    ("enemy_1272_nhtank_2", "PollutedRangedAtk", 3, true),
    ("enemy_1273_stmgun_2", "Cannon", 3, false),
    ("enemy_1275_dwlock_2", "DeathEye", 3, false),
    ("enemy_1299_ymkilr", "InvisibleCombat", 2, false),
    ("enemy_1299_ymkilr_2", "InvisibleCombat", 2, false),
    ("enemy_1320_wdrrl_2", "AOEAttack", 3, true),
    ("enemy_1321_wdarft", "BornBugs", 3, true),
    ("enemy_1362_dfat", "StunAttack", 3, false),
    ("enemy_1362_dfat_2", "StunAttack", 3, false),
    ("enemy_1373_ltnhor", "attackTwoTarget", 3, false),
    ("enemy_1373_ltnhor_2", "attackTwoTarget", 3, false),
    ("enemy_1376_ltndru", "aoeAttack", 3, false),
    ("enemy_1376_ltndru_2", "aoeAttack", 3, false),
    ("enemy_1403_gunsho", "CrossAttack", 1, false),
    ("enemy_1403_gunsho_2", "CrossAttack", 1, false),
    ("enemy_1404_msnip", "CrossAttack", 1, false),
    ("enemy_1406_chghmr", "PowerHit", 3, false),
    ("enemy_1409_bdguad_2", "CrossBomb", 1, false),
    ("enemy_1429_lrwzrd", "Laser", 3, false),
    ("enemy_1429_lrwzrd_2", "Laser", 3, false),
    ("enemy_1431_lrmzrd", "summonFireball", 3, false),
    ("enemy_1431_lrmzrd_2", "summonFireball", 3, false),
    ("enemy_1436_dsdivi", "0", 3, false),
    ("enemy_1436_dsdivi_2", "0", 3, false),
    ("enemy_1438_dspred", "0", 3, false),
    ("enemy_1438_dspred", "1", 3, false),
    ("enemy_1502_crowns", "blink", 2, false),
    ("enemy_1504_cqbw", "C4", 3, false),
    ("enemy_1509_mousek", "DriftSand", 3, true),
    ("enemy_1509_mousek", "Mark", 3, true),
    ("enemy_1509_mousek", "SandStorm", 3, true),
    ("enemy_1511_mdrock", "RefreshShield", 3, false),
    ("enemy_1512_mcmstr", "bomb[reborning]", 3, false),
    ("enemy_1513_dekght", "ChargeAttack", 3, true),
    ("enemy_1513_dekght_2", "TripleAttack", 3, true),
    ("enemy_1516_jakill", "armorpiercing", 3, false),
    ("enemy_1516_jakill", "ironsandstorm", 3, false),
    ("enemy_1517_xi", "CrossAttack", 3, true),
    ("enemy_1517_xi", "CrossAttackMark", 3, true),
    ("enemy_1517_xi", "CrossAttackMarkReborn", 3, true),
    ("enemy_1517_xi", "ShieldBurst", 3, true),
    ("enemy_1517_xi", "ShieldBurstReborn", 3, true),
    ("enemy_1521_dslily", "Doom", 3, true),
    ("enemy_1521_dslily", "Rockfall", 3, false),
    ("enemy_1521_dslily", "RockfallG1", 3, false),
    ("enemy_1521_dslily", "RockfallG2", 3, false),
    ("enemy_1521_dslily", "SummonTentac", 3, true),
    ("enemy_1521_dslily", "SummonTentacG1", 3, true),
    ("enemy_1521_dslily", "SummonTentacG2", 3, true),
    ("enemy_1521_dslily", "Tidewater", 3, false),
    ("enemy_1521_dslily", "TidewaterG1", 3, false),
    ("enemy_1521_dslily", "TidewaterG2", 3, false),
    ("enemy_1525_blkswb", "Blink", 2, false),
    ("enemy_1525_blkswb", "Blink2", 2, false),
    ("enemy_1525_blkswb", "CircleAttack", 3, false),
    ("enemy_1525_blkswb", "CircleAttack2", 3, false),
    ("enemy_1535_wlfmster", "FearCage", 3, false),
    ("enemy_1535_wlfmster", "WildCalling", 3, false),
    ("enemy_1539_reid", "Rush", 1, true),
    ("enemy_2003_rockman", "StunAttack", 3, false),
    ("enemy_2004_balloon", "TakeOff", 2, false),
    ("enemy_2008_flking", "refreshshield", 3, false),
    ("enemy_2016_csphtm", "blink", 2, false),
    ("enemy_2050_smsha", "ChainBuff", 3, false),
    ("enemy_2052_smgia", "StunAttack", 3, false),
    ("enemy_2085_skzjxd", "Show", 3, false),
    ("enemy_2085_skzjxd_2", "Show", 3, false),
    ("enemy_2123_dyjsww", "Blink", 3, false),
    ("enemy_2124_dyjsfg", "CombatAoe", 2, false),
    ("enemy_2135_shkrbt", "Blink", 3, false),
    ("enemy_9009_acfort", "FireWeapon", 3, false),
    ("enemy_9009_acfort", "KillOthers", 31, false),
    ("enemy_9012_acloon", "Skill", 3, false),
    ("enemy_9012_acloon", "Skill_2", 3, false),
    ("enemy_9013_acstmk", "1", 3, false),
    ("enemy_9013_acstmk", "2", 3, false),
    ("enemy_9013_acstmk_2", "1", 3, false),
    ("enemy_9013_acstmk_2", "2", 3, false),
    ("enemy_9013_acstmk_2", "3", 3, false),
    ("enemy_9014_acstma", "1", 3, false),
    ("enemy_9014_acstma", "2", 3, false),
    ("enemy_9015_acstmb", "1", 3, false),
    ("enemy_9015_acstmb", "2", 3, false),
    ("enemy_9017_achunt", "1", 3, false),
    ("enemy_9017_achunt_2", "1", 3, false),
    ("enemy_9017_achunt_2", "2", 3, false),
    ("enemy_9017_achunt_2", "3", 3, false),
    ("enemy_9019_actrpb", "1", 3, false),
    ("enemy_9020_actrpc", "1", 3, false),
    ("enemy_9021_acduml", "1", 3, false),
    ("enemy_9021_acduml_2", "1", 3, false),
    ("enemy_9022_acdumm", "1", 3, false),
    ("enemy_9024_acsgnt", "Attract", 3, true),
    ("enemy_9024_acsgnt", "PowerAttack", 3, false),
    ("enemy_9024_acsgnt", "Switch2Giant", 0, false),
    ("enemy_9024_acsgnt", "Switch2Snowy", 3, true),
    ("enemy_9026_acltm", "Sk1", 3, true),
    ("enemy_9027_acfnca", "Bound", 3, true),
    ("enemy_9027_acfnca", "FalldownImpl", 1, true),
    ("enemy_9027_acfnca", "Launch", 1, false),
    ("enemy_9029_acfnc", "SommonSquad", 3, true),
    ("enemy_9029_acfnc_2", "LaunchArmor", 3, true),
    ("enemy_9029_acfnc_2", "SkSummonArmor", 3, true),
    ("enemy_9029_acfnc_2", "SommonSquad", 3, true),
    ("enemy_9032_aclionk", "Suicide", 3, false),
    ("enemy_9032_aclionk", "equip", 3, true),
    ("enemy_9032_aclionk", "equipA", 3, true),
    ("enemy_9032_aclionk", "store", 3, true),
    ("enemy_9032_aclionk", "storeA", 3, true),
    ("enemy_9033_acdeer", "Doom", 3, true),
    ("enemy_9033_acdeer", "Lasso", 3, false),
    ("enemy_9035_acspider", "Net", 3, true),
    ("enemy_9035_acspider_2", "AcidRain", 3, true),
    ("enemy_9035_acspider_2", "Net", 3, true),
    ("enemy_9037_aceel", "Discharge", 3, false),
    ("enemy_9037_aceel", "PowerAtk", 2, true),
    ("enemy_9037_aceel", "ShieldGen", 1, true),
    ("enemy_9037_aceel_2", "Discharge", 3, false),
    ("enemy_9037_aceel_2", "PowerAtk", 2, true),
    ("enemy_9037_aceel_2", "ShieldGen", 1, true),
];

fn row(enemy: &str, skill: &str) -> (u8, bool) {
    SKILLS
        .iter()
        .find(|&&(e, s, _, _)| e == enemy && s == skill)
        .map(|&(_, _, mask, ignore)| (mask, ignore))
        .unwrap_or_else(|| panic!("no record for {enemy} skill {skill}"))
}

/// The family mask of `enemy`'s skill `skill`. A skill missing from the table is an error.
pub(super) fn family(enemy: &str, skill: &str) -> u8 {
    row(enemy, skill).0
}

/// Whether silence keeps `enemy`'s skill `skill` from being cast. A skill missing from the table is an error.
pub(super) fn silenceable(enemy: &str, skill: &str) -> bool {
    !row(enemy, skill).1
}

/// Whether a skill of family `mask` can be picked now: the COMBAT family while blocked, the ATTACK family
/// otherwise.
pub(super) fn pickable(actor: &Actor, mask: u8) -> bool {
    mask & if actor.blocker().is_some() {
        COMBAT
    } else {
        ATTACK
    } != 0
}

/// An enemy's skill record (Null when the enemy lacks it) with its family mask.
#[derive(Clone, Debug)]
pub(super) struct EnemySkill {
    pub(super) record: Value,
    pub(super) family: u8,
}

impl EnemySkill {
    pub(super) fn read(enemy: &str, key: &str, record: Value) -> Self {
        let family = if record.is_null() {
            0
        } else {
            family(enemy, key)
        };
        Self { record, family }
    }

    /// Whether `actor` can pick this skill in its current blocked state.
    pub(super) fn pickable(&self, actor: &Actor) -> bool {
        pickable(actor, self.family)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn family_reads_the_mask() {
        assert_eq!(family("enemy_1404_msnip", "CrossAttack"), ATTACK);
        assert_eq!(family("enemy_10027_vtsk", "MultiCombat"), COMBAT);
        assert_eq!(family("enemy_1321_wdarft", "BornBugs"), ATTACK | COMBAT);
    }

    #[test]
    fn silenceable_reads_the_flag() {
        assert!(silenceable("enemy_1504_cqbw", "C4"));
        assert!(!silenceable("enemy_1040_bombd", "boomb"));
    }

    #[test]
    #[should_panic(expected = "no record")]
    fn an_unknown_skill_is_an_error() {
        family("enemy_1404_msnip", "Blink");
    }
}
