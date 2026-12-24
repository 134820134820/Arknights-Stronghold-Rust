//! What an enemy does that changes how a player places against it, as tags from one fixed vocabulary.
//!
//! The registration of each ability (registry/*.reg) names its tags, read from the same talents and skills as the
//! ability itself, so a wave's overrides reach them too.

use super::AbilityInput;
use serde_json::Value;
use simcore_model::json::num;

#[derive(Clone, Debug, PartialEq)]
pub struct Trait {
    pub name: &'static str,
    /// In the order of the word's `values`; 0 where one does not apply.
    pub values: Vec<f64>,
}

/// One word of the vocabulary. `values` are the numbers a tag of it carries, each with its unit.
pub struct Word {
    pub name: &'static str,
    pub meaning: &'static str,
    pub values: &'static [(&'static str, &'static str)],
}

macro_rules! vocabulary {
    ($($name:ident($($value:ident: $unit:literal),*) $meaning:literal;)+) => {
        /// Readers may count on its order and values: a change to either shows in `vocabulary_digest`.
        pub const VOCABULARY: &[Word] = &[$(Word {
            name: stringify!($name),
            meaning: $meaning,
            values: &[$((stringify!($value), $unit)),*],
        }),+];
        /// The words, as constructors.
        pub(crate) mod words {
            use super::Trait;
            $(pub(crate) fn $name($($value: f64),*) -> Trait {
                Trait { name: stringify!($name), values: vec![$(super::rounded($value)),*] }
            })+
        }
    };
}

/// Drops the tail of sums such as 1 - 0.7.
fn rounded(value: f64) -> f64 {
    (value * 1e6).round() / 1e6
}

vocabulary! {
    // Movement and blocking
    unblockable() "Never blocked.";
    unblockable_phase() "Cannot be blocked during part of the fight.";
    stationary() "Stands still: never walks to the goal.";
    immovable() "Cannot be pushed or pulled.";
    hovering() "Counts as airborne on a ground route until brought down.";
    takes_off() "Switches between ground and air.";
    blink(cooldown: "s") "Teleports past or towards an operator.";
    charge(atk_scale: "xATK", speed_scale: "damage per tile/s") "Rams what it runs into.";
    accelerates(speed: "x move speed at most") "Speeds up while it walks freely; blocking or control resets it.";
    speed_burst(speed: "x move speed") "Runs faster after a trigger.";
    transport(seats: "enemies") "Carries other enemies and sets them down when it falls.";
    // Being hit
    stealth() "Cannot be targeted unless blocked or revealed.";
    stealth_aura(radius: "tiles", duration: "s", cooldown: "s") "Hides the enemies around it.";
    refraction(res: "resistance", hp: "+x max HP") "Extra resistance, and with it health, until silenced.";
    damage_reduction(ratio: "0-1") "Takes less physical and Arts damage.";
    unblocked_reduction(ratio: "0-1") "Takes less damage while not blocked.";
    front_reduction(ratio: "0-1") "Takes less damage from one side.";
    low_hp_reduction(hp_ratio: "0-1", ratio: "0-1") "Takes less damage below a health line.";
    dodge(hp_ratio: "0-1", chance: "0-1") "Dodges physical and Arts damage once below a health line.";
    barrier(amount: "HP", hp_ratio: "of max HP", cooldown: "s, 0 once") "Raises a damage-absorbing shield.";
    hit_shield(hits: "hits", cooldown: "s, 0 once") "A shield that cancels a number of hits.";
    hit_counted(arts_only: "1 if only Arts hits count") "Its health counts hits, whatever their damage.";
    invulnerable() "Cannot be attacked at all.";
    invulnerable_phase() "Cannot be damaged during part of the fight.";
    armor_up(def: "DEF", def_ratio: "xDEF", res: "resistance") "Gains defences in one state or phase.";
    armor_decay(def: "DEF", res: "resistance", hits: "hits") "Loses defences with every hit taken.";
    status_resist(ratio: "0-1") "Control effects last shorter.";
    regeneration(per_second: "HP/s") "Recovers health.";
    lifesteal(ratio: "xdamage") "Heals from the damage it deals.";
    taunt(level: "taunt levels") "Attacked first (last if negative).";
    vulnerable(scale: "xdamage") "Takes more damage in an exposed state.";
    push_weakness() "Loses health, its strength or its form when pushed or pulled.";
    self_decay(per_second: "HP/s", hp_ratio: "of max HP/s") "Loses health on its own.";
    damage_link(ratio: "0-1") "Shares damage with linked enemies.";
    // Phases and death
    dormant() "Does nothing until damaged or blocked.";
    phase_change(phases: "forms") "Fights on in another form with other attacks.";
    rebirth(delay: "s", hp_ratio: "0-1") "Gets up again after falling.";
    remains(hits: "hits, 0 invulnerable", delay: "s") "Leaves remains to destroy before it recovers.";
    enrage_low_hp(hp_ratio: "0-1", atk: "+xATK", aspd: "+attack speed") "Stronger below a health line.";
    block_up(hp_ratio: "0-1", count: "block count") "Takes up more block count below a health line.";
    enrage_ally_death(atk: "+xATK", aspd: "+attack speed") "Stronger as other enemies die.";
    ramp_up(atk: "+xATK", aspd: "+attack speed") "Grows stronger over attacks or time, given at its most.";
    split(hp_ratio: "0-1") "Divides into copies below a health line.";
    death_spawn(count: "enemies") "Leaves other enemies when it falls.";
    summon(count: "enemies", cooldown: "s, 0 not periodic") "Brings in other enemies while alive.";
    death_blast(atk_scale: "xATK", radius: "tiles") "Explodes when it falls.";
    death_zone(per_second: "damage/s", atk_scale: "xATK/s", radius: "tiles", duration: "s") "Leaves a harmful area when it falls.";
    self_destruct(atk_scale: "xATK", damage: "damage", radius: "tiles") "Blows itself up against an operator.";
    // Attacks
    no_attack() "Has no basic attack.";
    ground_only() "Cannot hit airborne units.";
    first_strike(atk_scale: "xATK", attacks: "attacks") "Its first hits are stronger.";
    power_attack(every: "attacks", atk_scale: "xATK") "Every Nth attack is special.";
    skill_attack(atk_scale: "xATK a cast", damage: "fixed damage a cast", targets: "units, 0 all", radius: "tiles", cooldown: "s") "Attacks with a timed skill.";
    multi_hit(hits: "hits") "Strikes several times an attack.";
    multi_target(targets: "units") "Attacks several units at once.";
    splash(radius: "tiles") "Its attacks hit the area around the target.";
    line_attack(atk_scale: "xATK", cooldown: "s, 0 every attack") "Hits along a row or column.";
    global_attack(atk_scale: "xATK", cooldown: "s") "Hits the whole field.";
    cluster_strike(atk_scale: "xATK", cooldown: "s") "Strikes where operators stand close together.";
    chain(targets: "units", falloff: "x each jump") "Jumps between nearby units.";
    damage_aura(atk_scale: "xATK/s", radius: "tiles") "Damages units around it all the time.";
    ground_zone(per_second: "damage/s", radius: "tiles", duration: "s, 0 follows it") "Its attacks or steps leave a harmful area.";
    damage_over_time(per_second: "damage/s", atk_scale: "xATK/s", hp_ratio: "of max HP/s", duration: "s, 0 while held") "Leaves lasting damage on a unit.";
    conditional_damage(atk_scale: "xATK") "Hits harder under a condition on the target.";
    def_penetration(ratio: "0-1") "Ignores part of the target's DEF.";
    retaliate() "Punishes whoever hits it.";
    targets_high_def() "Picks the highest DEF first.";
    targets_high_atk() "Picks the highest ATK first.";
    targets_high_hp() "Picks the highest health first.";
    targets_low() "Picks the lowest ATK or health first.";
    targets_high_ground() "Picks high ground units first.";
    // Weakening operators
    stun(duration: "s", radius: "tiles, 0 one unit") "Stuns.";
    cold(duration: "s") "Chills, and freezes on a second hit.";
    disable(duration: "s") "Stops attacks or skills without a stun.";
    devour(duration: "s until the next") "Removes an operator outright.";
    atk_down(ratio: "0-1", duration: "s, 0 while near") "Lowers ATK.";
    aspd_down(flat: "attack speed", ratio: "0-1", radius: "tiles", duration: "s, 0 while near") "Lowers attack speed.";
    def_down(ratio: "0-1", duration: "s, 0 while near") "Lowers DEF.";
    block_down(count: "block count", radius: "tiles") "Lowers block count.";
    blocker_bonus(count: "block count") "Gives its blocker block count.";
    sp_drain(ratio: "0-1 of recovery, 0 points taken") "Slows, takes or clears skill points.";
    heal_block(duration: "s") "Prevents healing.";
    fragile(scale: "xdamage", duration: "s, 0 while held") "Makes operators take more damage.";
    cost_down(ratio: "0-1") "Slows deployment points and redeployment.";
    // Elemental injury
    neural(ratio: "xATK") "Deals neural injury.";
    erosion(ratio: "xATK") "Deals erosion injury.";
    burn(ratio: "xATK") "Deals burn injury.";
    apoptosis(ratio: "xATK") "Deals apoptosis injury.";
    // With its own side
    ally_defense(def: "DEF", res: "resistance", reduction: "0-1", radius: "tiles") "Hardens other enemies.";
    ally_offense(atk: "+xATK", aspd: "+attack speed", speed: "+x move speed", radius: "tiles") "Strengthens other enemies.";
    ally_shield(hits: "hits", radius: "tiles") "Gives other enemies hit shields.";
    ally_heal(atk_scale: "xATK", radius: "tiles") "Heals other enemies.";
    synergy() "Stronger with, or feeding on, certain other enemies.";
    terrain() "Stronger or weaker on special ground.";
}

/// The four elemental injuries among the words.
pub const ELEMENTS: [&str; 4] = ["neural", "erosion", "burn", "apoptosis"];

pub(super) type Read = fn(&AbilityInput<'_>) -> Vec<Trait>;

/// The numbers a registration takes from the ability. One the data lacks fails the whole reading.
impl AbilityInput<'_> {
    /// A talent's value.
    pub(super) fn t(&self, key: &str) -> f64 {
        self.talent_need(key)
    }
    /// A skill's blackboard value.
    pub(super) fn s(&self, skill: &str, key: &str) -> f64 {
        self.skill_need(skill, key)
    }
    /// Seconds between a skill's casts, whether a cooldown or recovering SP times it.
    pub(super) fn cd(&self, skill: &str) -> f64 {
        let record = self.skill(skill);
        num(record, "cooldown", 0.).max(num(record, "spCost", 0.))
    }
    /// The attacks from one cast of an attack-charged skill to the next.
    pub(super) fn every(&self, skill: &str) -> f64 {
        num(self.skill(skill), "spCost", 0.) + 1.
    }
    pub(super) fn is(&self, key: &str) -> bool {
        self.key == key
    }
}

/// What an ability replaces of its enemy's table numbers from the moment it takes the field.
#[derive(Debug, Default)]
pub struct Fielded {
    pub attack: Option<&'static str>,
    pub damage: Option<&'static str>,
    /// The furthest any of its forms reaches; `WHOLE_FIELD` when nothing bounds it.
    pub range: Option<f64>,
    /// Added to the table's attack speed.
    pub attack_speed: f64,
}

pub const WHOLE_FIELD: f64 = 99.;

pub fn fielded(key: &str, record: &Value, overrides: &Value) -> Fielded {
    let missing = std::cell::Cell::new(false);
    let talent = |name| AbilityInput { key, record, overrides, missing: &missing }.talent_or(name, 0.);
    let reach = |range| Fielded { range: Some(range), ..Default::default() };
    match key {
        // Its first form does not attack; the hits that end it decide the next one.
        "enemy_10081_mpplai" => Fielded { attack: Some("all"), damage: Some("phys"), ..Default::default() },
        "enemy_9013_acstmk" | "enemy_9013_acstmk_2" | "enemy_1516_jakill" => {
            Fielded { damage: Some("arts"), ..Default::default() }
        }
        "enemy_1376_ltndru" | "enemy_1376_ltndru_2" => reach(1.5),
        "enemy_1388_wingnt" | "enemy_1388_wingnt_2" | "enemy_1512_mcmstr" => reach(2.5),
        "enemy_9021_acduml" | "enemy_9021_acduml_2" | "enemy_9022_acdumm" | "enemy_9029_acfnc" | "enemy_9029_acfnc_2"
        | "enemy_9033_acdeer" | "enemy_9035_acspider" | "enemy_9035_acspider_2" => reach(WHOLE_FIELD),
        "enemy_10127_rkmbst_2" => Fielded { attack_speed: talent("M0Shield.attack_speed"), ..Default::default() },
        // Prisoners start confined.
        _ => Fielded { attack_speed: talent("confinement.attack_speed"), ..Default::default() },
    }
}

/// The tags of enemy `key` with the ability `record`: none for an enemy without one.
pub fn traits(key: &str, record: &Value, overrides: &Value) -> Result<Vec<Trait>, String> {
    let Some((_, registration)) = super::registration(key, record) else {
        return Ok(Vec::new());
    };
    let missing = std::cell::Cell::new(false);
    let input = AbilityInput { key, record, overrides, missing: &missing };
    let tags = (registration.traits)(&input);
    if missing.get() {
        return Err(format!("{key}: its trait tags read a value its ability does not have"));
    }
    Ok(tags)
}
