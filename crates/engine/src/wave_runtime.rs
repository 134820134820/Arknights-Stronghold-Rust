use super::*;

// Also bounds spawn counts.
pub(super) const MAX_ALIVE_ENEMIES: usize = 600;

/// Only the first run of a marked action shows a route preview. Bounties are appended to
/// the input, so compare nominal times.
/// An empty slot shows no preview.
fn preview_times(spec: &BattleInput, queue: &[Spawn]) -> Vec<f32> {
    let mut times: Vec<_> =
        simcore_model::route_previews::preview_actions(spec.wave_id().unwrap_or_default())
            .iter()
            .filter_map(|&index| {
                queue
                    .iter()
                    .filter(|s| s.input["actionIndex"].as_u64() == Some(index))
                    .min_by(|a, b| num(&a.input, "time", 0.).total_cmp(&num(&b.input, "time", 0.)))
            })
            // Each marked action shows two route cursors, however many enemies it spawns.
            .flat_map(|s| {
                let start = s.at as f32 - 3.;
                [start, start + 0.3]
            })
            .collect();
    times.sort_by(f32::total_cmp);
    times
}

/// Leader fights run on a longer frame, all but that of 入门协议.
pub(super) fn battle_frame(spec: &BattleInput) -> Frame {
    if spec.kind.is_final() && spec.mode != "mode_training_2" {
        Frame::LEADER
    } else {
        Frame::FIELD
    }
}

/// The queue waits only for positive differences between offsets. A negative first preview
/// runs immediately and moves the cursor back. Every preview or spawn then takes one step.
pub(super) fn schedule_fragment(spec: &BattleInput, queue: &mut [Spawn]) {
    let mut previews = preview_times(spec, queue).into_iter().peekable();
    queue.sort_by(|a, b| a.at.total_cmp(&b.at));
    let frame = battle_frame(spec);
    let mut cursor = 0.;
    let mut elapsed = 0.;
    let mut execute = |offset: f32| {
        if offset > cursor {
            // Each gap is rounded to whole steps separately.
            elapsed += f64::from(frame.wait(offset - cursor));
        }
        cursor = offset;
        let at = elapsed * frame.seconds;
        elapsed += 1.;
        at
    };
    for spawn in queue {
        let offset = spawn.at as f32;
        while let Some(preview) = previews.next_if(|&t| t <= offset) {
            execute(preview);
        }
        // Battle::lead_in ends at scheduler start, independent of the first preview.
        spawn.at = spec.lead_in.max(0.) + execute(offset);
    }
}

pub(super) fn spawn_counts(input: &Value, excluded: bool) -> bool {
    input["countInTotal"]
        .as_bool()
        .unwrap_or(!excluded && !matches!(input["tag"].as_str(), Some("boss" | "part")))
}

#[derive(Debug)]
struct BossSpawns {
    branches: Arc<Value>,
    definitions: Arc<EnemyTable>,
    overrides: Value,
    scale: Value,
    goals: Vec<Tile>,
    mirrors: std::collections::BTreeSet<String>,
}

pub(super) fn prepare_boss_spawns(
    content: &mut ContentState,
    spec: &BattleInput,
    data: &FieldRows,
) {
    let goals = list(&data.stage["tileSpecialByCell"])
        .iter()
        .zip(0..)
        .filter(|(mark, _)| *mark == "end")
        .map(|(_, i)| (i / targeting::COLS, i % targeting::COLS))
        .collect();
    content.insert(BossSpawns {
        branches: data.boss_branches.clone(),
        definitions: data.enemies.clone(),
        overrides: spec.enemy_overrides.clone(),
        scale: spec.enemy_scale.clone(),
        goals,
        mirrors: Default::default(),
    });
}

fn summon_mods_from(scale: &Value, hp_ratio: f64) -> Value {
    if scale.is_null() {
        return if hp_ratio == 1. {
            Value::Null
        } else {
            json!({"hpMul": hp_ratio})
        };
    }
    let hp = num(scale, "hpMul", 1.);
    let mut mods = json!({"hpMul": if hp > 0. { hp * hp_ratio } else { hp_ratio }});
    for key in ["atkMul", "speedMul", "aspdAdd", "supplyHpMul"] {
        if let Some(value) = scale.get(key) {
            mods[key] = value.clone();
        }
    }
    mods
}

fn summon_mods(content: &ContentState, fallback: Option<&Value>, hp_ratio: f64) -> Value {
    let scale = content
        .get::<BossSpawns>()
        .map_or(&Value::Null, |s| &s.scale);
    let base = if scale.is_null() {
        fallback.filter(|v| v.is_object()).unwrap_or(&Value::Null)
    } else {
        scale
    };
    summon_mods_from(base, hp_ratio)
}

pub(super) fn child_mods<'a>(
    parent: &'a Value,
    content: &ContentState,
) -> std::borrow::Cow<'a, Value> {
    if parent["tag"] == "boss" {
        std::borrow::Cow::Owned(summon_mods(content, Some(&parent["mods"]), 1.))
    } else {
        std::borrow::Cow::Borrowed(&parent["mods"])
    }
}

pub(super) type Children = Rc<[Option<Child>]>;

#[derive(Debug)]
pub(super) struct Child {
    def: Rc<EnemyDef>,
    children: Children,
}

pub(super) fn prepare_children(
    enemy: &EnemyDef,
    definitions: &EnemyTable,
    overrides: &Value,
    mods: &Value,
    registry: WaveRegistry,
    ancestry: &mut Vec<String>,
) -> Result<Children, String> {
    if !enemy.ability.as_ref().is_some_and(registry.requires_child) || ancestry.contains(&enemy.key)
    {
        return Ok(Children::default());
    }
    if enemy.child_keys.is_empty() {
        return Err("missing split child".to_owned());
    }
    ancestry.push(enemy.key.clone());
    let children = enemy
        .child_keys
        .iter()
        .map(|slot| {
            let Some(key) = slot else { return Ok(None) };
            let def = definitions.enemy(key, overrides, mods, registry.read_ability)?;
            if def
                .ability
                .as_ref()
                .is_some_and(|ability| !(registry.supports_child)(ability))
            {
                return Err(format!("unsupported split child {key}"));
            }
            let children =
                prepare_children(&def, definitions, overrides, mods, registry, ancestry)?;
            Ok(Some(Child {
                def: Rc::new(def),
                children,
            }))
        })
        .collect();
    ancestry.pop();
    children
}

#[derive(Clone, Copy, Default)]
pub struct WaveChildSpawn {
    pub counted: bool,
    pub slot: usize,
    pub hp_ratio: Option<f64>,
}

/// A static runtime enemy inheriting another enemy's position, field, and weight.
#[derive(Clone, Copy, Debug)]
pub struct StaticEnemy<'a> {
    pub key: &'a str,
    pub max_hp: f64,
    pub defense: f64,
    pub resistance: f64,
}

/// 盐坨子炮, an enemy-side map device.
pub const SALT_CANNON: &str = "trap_196_cnnon";

/// Enemy-side map devices waiting for the battle start: the inline enemy definitions, the spawn input and the tile.
#[derive(Debug, Default)]
pub(super) struct StageEnemies(pub(super) Vec<(Value, Value, Tile)>);

/// The cannon's record from the season pack (stage device `cannon`). Its numbers already include the
/// stage modifiers; its behaviour is the enemy ability `saltCannon`.
/// None when the pack has no record or the landing tile lies outside this field.
pub(super) fn salt_cannon(device: &Value, grid: &Grid) -> SimResult<Option<(Value, Value, Tile)>> {
    let record = &device["cannon"];
    if record.is_null() {
        return Ok(None);
    }
    let number = |key: &str| {
        record[key]
            .as_f64()
            .filter(|v| v.is_finite())
            .ok_or_else(|| format!("cannon {key}"))
    };
    let landing = tile(&record["landing"])?;
    let route_end = tile(&record["routeEnd"])?;
    let position = (num(device, "row", f64::NAN), num(device, "col", f64::NAN));
    if !position.0.is_finite() || !position.1.is_finite() {
        return Err("cannon position".into());
    }
    if !grid.inside(landing) {
        // The pack keeps every half and phase of the map; only cannons that shoot into this field act here.
        return Ok(None);
    }
    let (max_hp, sp_cost) = (number("maxHp")?, number("spCost")?);
    if max_hp <= 0. || sp_cost <= 0. {
        return Err("cannon numbers".into());
    }
    let definitions = json!({ (SALT_CANNON): {
        "key": SALT_CANNON,
        "maxHp": max_hp, "atk": number("atk")?, "def": number("def")?, "res": number("res")?,
        // The cannon has weight zero, taunt -1 and zero block. It neither walks nor makes normal attacks.
        "massLevel": 0., "moveSpeed": 0., "dmgType": "none", "applyWay": "NONE", "lpr": 0.,
        "tauntLevel": -1., "notCountInTotal": true,
        // The cannon is immune to cold,
        // freeze, silence and levitation.
        "immune": ["frozen", "silence", "levitate"],
        "hooks": ["saltCannon"],
        "ability": {
            "key": "saltCannon", "kind": "saltCannon",
            "landing": [landing.0, landing.1], "routeEnd": [route_end.0, route_end.1],
            "spCost": sp_cost, "initSp": number("initSp")?, "spRecovery": number("spRecovery")?,
        },
    }});
    let input = json!({"enemyKey": SALT_CANNON, "fixedDevice": true, "alias": device["alias"]});
    Ok(Some((
        definitions,
        input,
        (position.0 as i32, position.1 as i32),
    )))
}

#[derive(Clone, Copy, Debug)]
pub enum EnemyShotTarget {
    Homing(usize),
    Point(f64, f64),
}

impl From<usize> for EnemyShotTarget {
    fn from(target: usize) -> Self {
        Self::Homing(target)
    }
}

pub type WaveAttack = fn(&mut Battle, usize, &EnemyAbility);
pub type CompanionDeath = fn(&mut Battle, usize, usize, &EnemyAbility, DeathReason);
#[derive(Debug, Default)]
struct DeathWatch(Vec<(usize, CompanionDeath)>);

pub type WaveAttackHit = fn(&mut Battle, usize, &EnemyAbility, &[(usize, u32)]);

#[derive(Clone, Copy, Default)]
pub struct EnemyAttackProfile {
    pub projectile_speed: Option<f64>,
    pub melee: bool,
    pub max_targets: Option<usize>,
    pub block_free: bool,
    pub ground_targets: bool,
    pub no_air_targets: bool,
    pub radius: Option<f64>,
    pub melee_damage: bool,
    pub suppress: bool,
}

/// Resolve immutable kit bindings once, when the enemy enters the field.
/// Profiles, visibility and skill eligibility remain live at every call.
#[derive(Clone, Copy, Default)]
pub struct WaveSchedule {
    pub before_tick: Option<fn(&mut Actor, &EnemyAbility)>,
    pub tick: Option<WaveAttack>,
    pub tick_hidden: bool,
    pub attack_profile: Option<fn(&Actor, &EnemyAbility) -> EnemyAttackProfile>,
    pub attack_turn: Option<fn(&mut Battle, usize, &EnemyAbility, bool) -> Option<f64>>,
    /// The enemy's unblocked attack is empty: always ready, never strikes. Its one attack cooldown is
    /// then that of the blocked attack.
    pub empty_attack: bool,
}

impl std::fmt::Debug for WaveSchedule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WaveSchedule")
            .field("before_tick", &self.before_tick.is_some())
            .field("tick", &self.tick.is_some())
            .field("tick_hidden", &self.tick_hidden)
            .field("attack_profile", &self.attack_profile.is_some())
            .field("attack_turn", &self.attack_turn.is_some())
            .field("empty_attack", &self.empty_attack)
            .finish()
    }
}

#[derive(Clone, Copy)]
pub struct WaveRegistry {
    pub read_ability: AbilityReader,
    pub requires_child: fn(&EnemyAbility) -> bool,
    pub supports_child: fn(&EnemyAbility) -> bool,
    pub incoming: fn(&mut Battle, usize, &EnemyAbility, &mut DamageEvent),
    pub spawn: fn(&mut Battle, usize, &EnemyAbility),
    pub schedule: fn(&str, &EnemyAbility) -> WaveSchedule,
    pub death: fn(&mut Battle, usize, &EnemyAbility, Option<usize>),
    pub companion_death: fn(&EnemyAbility) -> Option<CompanionDeath>,
    pub taken: fn(&mut Battle, usize, &EnemyAbility, &DamageEvent, f64),
    pub dealt: fn(&mut Battle, usize, usize, &EnemyAbility, &DamageEvent, f64),
    pub blocked: fn(&mut Battle, usize, usize, &EnemyAbility),
    pub status_applied: fn(&mut Battle, usize, &EnemyAbility, Status),
    /// The enemy's own choice of attack targets, from the ones already chosen by the common priority.
    pub lock_targets: fn(&mut Battle, usize, &EnemyAbility, &mut Vec<usize>),
    pub before_attack:
        fn(&mut Battle, usize, &EnemyAbility, &mut Vec<usize>, &mut hooks::StrikeProfile),
    pub after_attack: WaveAttackHit,
    pub has_buff_callbacks: fn(&EnemyAbility) -> bool,
    pub buff_tick: fn(&mut Battle, usize, &EnemyAbility, &str),
    pub buff_expired: fn(&mut Battle, usize, &EnemyAbility, &str),
    pub hit_out: fn(&mut Battle, usize, usize, &EnemyAbility, &mut DamageEvent),
    pub prevent_death: fn(&mut Battle, usize, &EnemyAbility) -> bool,
}

pub trait WaveTimer: std::fmt::Debug {
    fn fire(&mut self, battle: &mut Battle) -> Option<f64>;
}

struct Periodic<F> {
    period: f64,
    tick: F,
}

impl<F> std::fmt::Debug for Periodic<F> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Periodic").field(&self.period).finish()
    }
}

impl<F: FnMut(&mut Battle) -> bool> WaveTimer for Periodic<F> {
    fn fire(&mut self, battle: &mut Battle) -> Option<f64> {
        (self.tick)(battle).then_some(self.period)
    }
}

impl Actor {
    pub fn set_enemy_hp(&mut self, hp: f64) {
        self.put_hp(hp.clamp(0., self.s.hp));
    }
    /// Restore the HP fraction reached by an enemy's rebirth.
    pub fn restore_enemy_rebirth_progress(&mut self, hp_ratio: f64) {
        self.set_current_hp((self.s.hp * hp_ratio.clamp(0., 1.)).max(1.));
    }
    /// Complete a rebirth after its buff expires and reset movement and attack timing.
    pub fn finish_enemy_rebirth(&mut self, hp_ratio: f64) {
        self.restore_enemy_rebirth_progress(hp_ratio);
        self.clear_route();
        self.reattach_attacks();
    }
    pub fn base_defenses(&self) -> (f64, f64) {
        (self.base.def, self.base.res)
    }
    pub fn defenses(&self) -> (f64, f64) {
        (self.s.def, self.s.res)
    }
    pub fn effective_max_hp(&self) -> f64 {
        self.max_hp()
    }
    pub fn set_enemy_attack_form(&mut self, damage: DamageType, melee: bool) {
        let def = Rc::make_mut(self.enemy.as_mut().unwrap());
        def.dmg_type = damage;
        def.melee = melee;
    }
    pub fn start_enemy_flight(&mut self) {
        self.set_enemy_flight(true);
        self.clear_route();
    }
    pub fn set_enemy_flight(&mut self, flying: bool) {
        if let Some(def) = &mut self.enemy
            && def.flying != flying
        {
            Rc::make_mut(def).flying = flying;
            // Switching between walking and flying starts a new route from the current tile.
            self.route.start = self.tile();
            self.route.stable_node = Some(self.route.start);
            self.clear_route();
        }
    }
    pub fn enemy_shape(&self) -> Option<HitArea> {
        self.enemy_definition()?.hit_area
    }
    /// Whether this unit carries a prior field’s remaining health into a shared battle.
    pub fn has_carried_health(&self) -> bool {
        self.carry.hp_pct.is_some_and(|ratio| ratio > 0.)
    }

    pub fn is_operator(&self) -> bool {
        self.op.is_some() && self.token.is_none()
    }
    pub fn enemy_definition(&self) -> Option<&EnemyDef> {
        self.enemy.as_deref()
    }
    pub fn enemy_ability(&self) -> Option<&EnemyAbility> {
        self.enemy_definition()?.ability.as_ref()
    }
    #[inline]
    pub(super) fn enemy_attack_profile(&self) -> EnemyAttackProfile {
        match self.wave.attack_profile {
            Some(read) => read(
                self,
                self.enemy_ability().expect("registered enemy ability"),
            ),
            None => EnemyAttackProfile::default(),
        }
    }
    pub fn set_position(&mut self, (x, y): (f64, f64)) {
        self.place(x, y);
        // Put somewhere else, a held enemy no longer glides to its stand.
        self.block_slide = None;
    }

    pub fn set_flying_ally(&mut self, flying: bool) {
        self.fields.flying_ally = flying;
    }

    // Moves up to `distance` toward the point. True on arrival.
    pub fn step_toward(&mut self, (x, y): (f64, f64), distance: f64) -> bool {
        let dx = x - self.x;
        let dy = y - self.y;
        let remaining = hypot(dx, dy);
        if remaining <= distance + 1e-9 {
            self.set_position((x, y));
            return true;
        }
        self.set_position((
            self.x + (dx / remaining) * distance,
            self.y + (dy / remaining) * distance,
        ));
        false
    }
    pub fn position(&self) -> (f64, f64) {
        (self.x, self.y)
    }
    pub fn key(&self) -> &str {
        &self.key
    }
    #[inline]
    pub fn is_alive(&self) -> bool {
        self.alive
    }
    #[inline]
    pub fn is_hidden(&self) -> bool {
        self.hidden
    }
    #[inline]
    pub fn is_device(&self) -> bool {
        self.device
    }
    /// Current HP, without resolving a pending max-HP change.
    pub fn current_hp(&self) -> f64 {
        self.hp.get()
    }
    pub fn hp(&self) -> f64 {
        self.hp.get()
    }
    pub fn max_hp(&self) -> f64 {
        self.s.hp
    }
    pub fn effective_hp_ratio(&self) -> f64 {
        self.hp_ratio()
    }
    /// Alive, shown and not stunned.
    pub fn can_act(&self) -> bool {
        self.alive && !self.hidden && !self.flag(Flag::Stun)
    }
    pub fn is_born(&self) -> bool {
        self.buffs()
            .iter()
            .any(|buff| buff.key == crate::engine::BORN_STATE)
    }
    pub fn can_cast_enemy_skill(&self, now: f64, silenciable: bool) -> bool {
        self.alive
            && !self.hidden
            && !self.flag(Flag::Stun)
            && !self.is_born()
            && !(silenciable && self.flag(Flag::Silence))
            && now >= self.unbalance_until - 1e-9
    }
    /// Ends the palsy stop now. The palsy stacks stay.
    pub fn clear_palsying(&mut self, now: f64) {
        if self.palsying_until > now && (self.stand - self.palsying_until).abs() < 1e-9 {
            self.stand = now;
        }
        self.palsying_until = f64::NEG_INFINITY;
    }
    pub fn displacement_active(&self, now: f64) -> bool {
        now < self.unbalance_until - 1e-9
    }
    pub fn is_moving(&self) -> bool {
        self.moving
    }
    pub fn has_catalogue_status(&self, key: &str) -> bool {
        self.buffs
            .iter()
            .any(|b| b.catalogue_status && b.status_key() == key)
    }
    pub fn set_movement_speed_floor(&mut self, speed: f64) {
        self.move_speed_floor = speed;
        self.recalc();
    }
    pub fn movement_speed(&self) -> f64 {
        self.s.speed
    }
    pub fn pause_until(&mut self, until: f64) {
        self.pause_until = until;
    }
    pub fn defense(&self) -> f64 {
        self.s.def
    }
    pub fn attack(&self) -> f64 {
        self.s.atk
    }
    pub fn blocker(&self) -> Option<usize> {
        self.blocker
    }
    pub fn deployed_at(&self) -> f64 {
        self.deployed_at
    }

    pub fn uid(&self) -> &Value {
        &self.uid
    }
    pub fn deployment(&self) -> u32 {
        self.seq
    }
    pub fn child_key(&self) -> Option<&str> {
        self.children
            .first()?
            .as_ref()
            .map(|child| child.def.key.as_str())
    }
    pub fn route_wait_remaining(&self) -> Option<f64> {
        self.route.wait
    }

    pub fn set_enemy_block_weight(&mut self, weight: f64) {
        if let Some(definition) = &mut self.enemy {
            Rc::make_mut(definition).block_cnt = weight;
        }
    }

    /// Suppress contributions to the wave counters on the enemy's eventual departure.
    pub fn exclude_from_wave_counts(&mut self) {
        self.counted = false;
        self.in_total = false;
    }

    pub fn skip_route_wait(&mut self) {
        if matches!(self.route.legs.get(self.route.leg), Some(Leg::Wait(_))) {
            self.route.wait = None;
            self.route.leg += 1;
            self.clear_route();
        }
    }
    /// Tiles on the current path up to the next checkpoint, starting with the enemy's own.
    pub fn route_tiles_ahead(&self) -> Vec<Tile> {
        let round = |x: f64| crate::math::floor_to_i32(x + 0.5);
        let (mut x, mut y) = self.position();
        let mut tiles = vec![(round(y), round(x))];
        let remaining = self.route.path.get(self.route.point..).unwrap_or_default();
        for &(row, col) in remaining {
            let (tx, ty) = (col as f64, row as f64);
            let count = (hypot(tx - x, ty - y) * 4.).ceil().max(1.) as usize; // four samples per tile
            for step in 1..=count {
                let step = step as f64;
                let count = count as f64;
                let tile = (
                    round(y + ((ty - y) * step) / count),
                    round(x + ((tx - x) * step) / count),
                );
                if tiles.last() != Some(&tile) {
                    tiles.push(tile);
                }
            }
            (x, y) = (tx, ty);
        }
        tiles
    }
    /// Update the actor's facing without rebuilding its attack range.
    pub fn set_facing(&mut self, direction: &str) {
        self.fields.dir = direction.into();
    }

    pub fn set_horizontal_facing(&mut self, right: bool) {
        let direction = if right { "RIGHT" } else { "LEFT" };
        if self.dir != direction {
            self.fields.dir.clear();
            self.fields.dir.push_str(direction);
        }
    }
    /// First final waypoint of the compiled route, including numbered routes.
    pub fn route_destination(&self) -> Option<Tile> {
        self.route.legs.iter().find_map(|leg| match leg {
            Leg::Move(checkpoint, true) => Some(checkpoint.tile),
            _ => None,
        })
    }

    pub fn spawn_tag(&self) -> Option<&str> {
        self.spawn_input()["tag"].as_str()
    }
    pub fn spawn_input(&self) -> &Value {
        self.input.as_deref().unwrap_or(&Value::Null)
    }
    pub fn base_hp(&self) -> f64 {
        self.base.hp
    }
    pub fn set_base_hp(&mut self, hp: f64) {
        self.base.hp = hp;
        self.recalc();
    }
    /// Update base combat stats together, preserving the usual lazy HP rescale.
    pub fn set_base_attack_and_hp(&mut self, attack: f64, hp: f64) {
        if self.base.atk != attack || self.base.hp != hp {
            self.set_base_hp(hp);
            self.base.atk = attack;
            self.recalc();
        }
    }

    pub fn clear_route(&mut self) {
        self.route.path.clear();
    }
    pub fn record_attack(&mut self, now: f64) {
        self.last_attack_at = now;
        self.attacks += 1;
    }
    pub fn reset_attack_cooldown(&mut self) {
        self.set_kit_cooldown(0.);
    }
    /// The next attack plays its opening again, because a different attack was cast last.
    pub fn restart_attack_streak(&mut self) {
        self.attack_streak = None;
    }
    pub fn content(&self) -> &ContentState {
        &self.content
    }
    pub fn content_mut(&mut self) -> &mut ContentState {
        &mut self.fields.content
    }
    pub fn buffs(&self) -> &[Buff] {
        &self.buffs
    }
    pub fn buffs_and_content_mut(&mut self) -> (&[Buff], &mut ContentState) {
        (&self.fields.buffs, &mut self.fields.content)
    }
}

impl Battle {
    pub(super) fn enemy_heal(&mut self, i: usize, radius: f64) {
        let (x, y) = self.actors[i].position();
        let uses_boss_pool = self.boss_pool().is_some();
        let mut target = None;
        let mut best_ratio = f64::INFINITY;
        for (j, actor) in self.field_foes() {
            if j == i || actor.hidden || !actor.body_near(x, y, radius.max(1.)) {
                continue;
            }
            if actor.hp.get() >= actor.s.hp || (uses_boss_pool && actor.is_boss()) {
                continue;
            }
            let ratio = actor.hp_ratio();
            if ratio < best_ratio {
                best_ratio = ratio;
                target = Some(j);
            }
        }
        if let Some(j) = target {
            self.actors[i].last_attack_at = self.time();
            self.actors[i].attacks += 1;
            self.heal(i, j, self.actors[i].s.atk, false);
            self.actors[i].start_attack_interval();
        }
    }

    pub(super) fn interrupt_palsy(&mut self, i: usize) -> bool {
        /// Seconds the target is stopped after palsy takes an attack.
        const PALSYING: f64 = 0.5;
        let Some(id) = self.actors[i]
            .buffs
            .iter()
            .find(|b| b.key == "palsy")
            .map(|b| b.seq)
        else {
            return false;
        };
        let mut keep = false;
        self.on_palsy_trigger(i, id, &mut keep);
        let now = self.time();
        let e = &mut self.actors[i];
        if e.alive {
            if !keep && let Some(buff) = e.fields.buffs.iter_mut().find(|b| b.seq == id) {
                if buff.stacks <= 1 {
                    e.remove("palsy");
                } else {
                    buff.stacks -= 1;
                    e.recalc();
                }
            }
            // Interrupt the attack but retain the cooldown progress since its start.
            if e.attack_cycle() {
                e.cut_attack(now);
            } else {
                e.cd = e.attack_period();
            }
            // `palsy[stack]` paralyses for 0.5 s: the enemy neither moves nor attacks, blocked or not.
            e.palsying_until = now + PALSYING;
            e.stand = e.stand.max(e.palsying_until);
        }
        true
    }

    pub(super) fn tick_enemy_buff(&mut self, i: usize, seq: u64) {
        if let Some(a) = self.actors[i].enemy_ability().cloned()
            && let Some(buff) = self.actors[i].buffs.iter().find(|buff| buff.seq == seq)
        {
            let key = buff.key.clone();
            (self.registry.waves.buff_tick)(self, i, &a, &key);
        }
    }
    pub(super) fn expire_enemy_buff(&mut self, i: usize, key: &str) {
        if let Some(a) = self.actors[i].enemy_ability().cloned() {
            (self.registry.waves.buff_expired)(self, i, &a, key);
        }
    }
    pub fn cleanse_enemy_rebirth(&mut self, i: usize) {
        let remove: Vec<_> = self.actors[i]
            .buffs
            .iter()
            .filter(|b| {
                !b.persist
                    && b.source
                        .map_or(b.catalogue_status || b.key == "terrain:infection", |s| {
                            !self.actors[s].is_enemy()
                        })
            })
            .map(|b| b.seq)
            .collect();
        for seq in remove {
            self.actors[i].remove_by_seq(seq);
        }
    }
    pub fn enemy_projectile(
        &mut self,
        source: usize,
        target: EnemyShotTarget,
        speed: f64,
        hit_dead: bool,
        on_hit: impl Fn(&mut Battle, Option<usize>, f64, f64) + 'static,
    ) -> u64 {
        let from = self.actors[source].position();
        self.enemy_projectile_from(source, from, target, speed, hit_dead, on_hit)
    }
    /// `enemy_projectile` leaving from `(x, y)` instead of the source, such as a bouncing shot's next segment.
    pub fn enemy_projectile_from(
        &mut self,
        source: usize,
        (x, y): (f64, f64),
        target: EnemyShotTarget,
        speed: f64,
        hit_dead: bool,
        on_hit: impl Fn(&mut Battle, Option<usize>, f64, f64) + 'static,
    ) -> u64 {
        let (target, seq, tx, ty) = match target {
            EnemyShotTarget::Homing(j) => {
                let t = &self.actors[j];
                (Some(j), t.seq, t.x, t.y)
            }
            EnemyShotTarget::Point(tx, ty) => (None, 0, tx, ty),
        };
        self.next_skill_shot += 1;
        let id = self.next_skill_shot;
        self.shots.push(Shot {
            source: Some(source),
            removable: true,
            a: source,
            target,
            seq,
            x,
            y,
            tx,
            ty,
            age: 0.,
            max_age: DEFAULT_PROJECTILE_AGE,
            return_progress: None,
            bound: None,
            sweep: None,
            hit_dead,
            speed: if speed.is_finite() && speed >= 0. {
                speed
            } else {
                12.
            },
            base_speed: if speed.is_finite() && speed >= 0. {
                speed
            } else {
                12.
            },
            impact: ShotImpact::Skill {
                id,
                on_hit: Rc::new(on_hit),
            },
        });
        id
    }
    /// Fire a projectile through the aim point at the given speed for its
    /// lifetime. Each frame, check the nearest ally within its radius that
    /// it has yet to hit. Contact can end its flight. Effects that slow,
    /// clear or intercept ordinary projectiles also affect this one.
    pub fn enemy_line_projectile(
        &mut self,
        source: usize,
        direction: (f64, f64),
        speed: f64,
        life: f64,
        radius: f64,
        on_meet: impl Fn(&mut Battle, usize, f64, f64) -> bool + 'static,
    ) -> u64 {
        let (x, y) = self.actors[source].position();
        let (dx, dy) = direction;
        let norm = hypot(dx, dy).max(1e-9);
        let far = speed * life + 1.;
        let (tx, ty) = (x + dx / norm * far, y + dy / norm * far);
        self.next_skill_shot += 1;
        let id = self.next_skill_shot;
        self.shots.push(Shot {
            source: Some(source),
            removable: true,
            a: source,
            target: None,
            seq: 0,
            x,
            y,
            tx,
            ty,
            age: 0.,
            max_age: life,
            return_progress: None,
            bound: None,
            sweep: Some(Sweep {
                radius,
                hit: Vec::new(),
                on_meet: Rc::new(on_meet),
            }),
            hit_dead: true,
            speed,
            base_speed: speed,
            impact: ShotImpact::Skill {
                id,
                // At the end of its life with nothing met it is gone (the end-point blast is not modelled).
                on_hit: Rc::new(|_, _, _, _| {}),
            },
        });
        id
    }
    pub fn enemy_projectile_position(&self, id: u64) -> Option<(f64, f64)> {
        self.shots
            .iter()
            .find(|p| matches!(p.impact, ShotImpact::Skill {id: shot,..} if shot==id))
            .map(|p| (p.x, p.y))
    }
    pub fn actors_mut(&mut self) -> &mut [Actor] {
        &mut self.actors
    }
    pub fn content(&self) -> &ContentState {
        &self.content
    }
    pub fn content_mut(&mut self) -> &mut ContentState {
        &mut self.content
    }
    pub fn enemy_skill_targets(&self, i: usize, radius: f64) -> Vec<usize> {
        let (x, y) = self.actors[i].position();
        let mut targets: Vec<_> = self
            .actors
            .iter()
            .enumerate()
            .filter(|(j, a)| self.enemy_can_target(i, *j, true) && a.overlaps_circle(x, y, radius))
            .map(|(j, _)| j)
            .collect();
        self.sort_enemy_attack_targets(i, &mut targets);
        targets
    }
    pub fn enemy_area_selectable(&self, i: usize, j: usize) -> bool {
        self.actors[j].is_ally_aura_target()
            && !(self.actors[j].flag(Flag::Liftoff) && !self.actors[i].is_flying())
    }
    pub fn terrain_at_actor(&self, actor: usize) -> Option<&'static str> {
        let (x, y) = self.actors[actor].position();
        self.stage_rules.terrain_at(x, y)
    }

    /// Where a blink of `distance` along the enemy's route lands, or None when that spot is not passable.
    pub fn blink_forward_target(&self, i: usize, distance: f64) -> Option<(f64, f64)> {
        let e = &self.actors[i];
        let (mut x, mut y) = e.position();
        let mut left = distance;
        let next_leg = match e.route.legs.get(e.route.leg) {
            Some(Leg::Move(checkpoint, _)) => Some(&checkpoint.tile),
            Some(Leg::Appear(tile)) => Some(tile),
            _ => None,
        };
        let remaining = e.route.path.get(e.route.point..).unwrap_or_default();
        let path = if remaining.is_empty() {
            next_leg.map(std::slice::from_ref).unwrap_or_default()
        } else {
            remaining
        };
        for &(r, c) in path {
            if left <= 1e-9 {
                break;
            }
            let (dx, dy) = (c as f64 - x, r as f64 - y);
            let d = simcore_model::math::hypot(dx, dy);
            if d <= left {
                x = c as f64;
                y = r as f64;
                left -= d;
            } else {
                x += (dx / d) * left;
                y += (dy / d) * left;
                break;
            }
        }
        if !e.is_flying()
            && !self
                .grid
                .ground_passable((crate::math::floor_to_i32(y + 0.5), crate::math::floor_to_i32(x + 0.5)))
        {
            return None;
        }
        Some((x, y))
    }

    pub fn blink_enemy_forward(&mut self, i: usize, distance: f64) -> Option<(f64, f64)> {
        let to = self.blink_forward_target(i, distance)?;
        let e = &mut self.actors[i];
        let origin = e.position();
        e.set_position(to);
        let mut buff = Buff::new("ab:blink", Value::Null);
        buff.left = 1.;
        buff.flags = json!({"invulnerable":true,"unblockable":true});
        e.put(buff);
        e.clear_route();
        Some(origin)
    }
    pub fn in_deep_water(&self, i: usize) -> bool {
        self.grid.deep_water(self.actors[i].tile())
    }
    pub fn low_ground(&self, actor: usize) -> bool {
        self.grid.low(self.actors[actor].tile())
    }
    pub fn schedule_wave(
        &mut self,
        delay: f64,
        timer: impl WaveTimer + 'static,
        holds_battle: bool,
    ) {
        self.schedule(
            delay,
            Action::Wave {
                timer: Box::new(timer),
                holds_battle,
                periodic_owner: None,
            },
        );
    }

    /// Runs `tick` every `interval` seconds, keeping its place in the timer order between runs.
    /// Return false from the callback to stop the timer.
    pub fn every_effect(
        &mut self,
        interval: f64,
        immediate: bool,
        tick: impl FnMut(&mut Battle) -> bool + 'static,
    ) {
        self.schedule_periodic(interval, immediate, None, tick);
    }

    /// Register a periodic effect that is cancelled when its owner permanently leaves.
    pub fn every_owned_effect(
        &mut self,
        owner: usize,
        interval: f64,
        immediate: bool,
        tick: impl FnMut(&mut Battle) -> bool + 'static,
    ) {
        self.schedule_periodic(interval, immediate, Some(owner), tick);
    }

    fn schedule_periodic(
        &mut self,
        interval: f64,
        immediate: bool,
        periodic_owner: Option<usize>,
        tick: impl FnMut(&mut Battle) -> bool + 'static,
    ) {
        let period = interval.max(self.dt());
        self.schedule(
            if immediate { 0.0 } else { period },
            Action::Wave {
                timer: Box::new(Periodic { period, tick }),
                holds_battle: false,
                periodic_owner,
            },
        );
    }

    pub(super) fn notify_enemy_departure(&mut self, victim: usize, reason: DeathReason) {
        let Some(watch) = self.content.get::<DeathWatch>() else {
            return;
        };
        for (i, callback) in watch.0.clone() {
            if self.actors[i].alive
                && let Some(a) = self.actors[i].enemy_ability().cloned()
            {
                callback(self, i, victim, &a, reason);
            }
        }
    }

    fn wave_auras(&mut self) {
        // Snapshot the end, not the live state: an earlier handler can spawn, load or unload enemies.
        let mut retired = false;
        for slot in 0..self.wave_tick_actors.len() {
            let i = self.wave_tick_actors[slot];
            let a = &self.actors[i];
            retired |= !a.alive;
            if a.alive && a.enemy_carrier.is_none() {
                if let Some(ability) = a.enemy_ability().cloned() {
                    if let Some(run) = a.wave.before_tick {
                        run(&mut self.actors[i], &ability);
                    }
                    let a = &self.actors[i];
                    if let Some(run) = a.wave.tick
                        && (!a.hidden || a.wave.tick_hidden)
                    {
                        run(self, i, &ability);
                    }
                    let e = &mut self.actors[i];
                    // A patrolling leader starts its route over at the last leg. Runs after its other tick handlers.
                    let route = &mut e.route;
                    if e.fields.alive
                        && route.patrol
                        && route.legs.len() >= 2
                        && route.leg >= route.legs.len() - 1
                    {
                        route.leg = 0;
                        route.path.clear();
                        route.wait = None;
                    }
                }
            }
        }
        // Death removes the slot permanently. Hidden, carried and rebirthing
        // enemies remain alive and must keep their original encounter order.
        if retired {
            self.wave_tick_actors.retain(|&i| self.actors[i].alive);
        }
    }

    /// Runs `action` when the lead-in before the battle ends, or at once if it is already over.
    pub fn at_auto_chess_mode_change(&mut self, action: impl FnOnce(&mut Battle) + 'static) {
        let delay = self.lead_in() - self.time();
        if delay > 1e-9 {
            self.after_effect(delay, true, action);
        } else {
            action(self);
        }
    }

    /// One callback with the native timer's priority and battle-completion semantics.
    pub fn after_effect(
        &mut self,
        delay: f64,
        holds_battle: bool,
        action: impl FnOnce(&mut Battle) + 'static,
    ) {
        struct Once<F>(Option<F>);
        impl<F> std::fmt::Debug for Once<F> {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("Once")
            }
        }
        impl<F: FnOnce(&mut Battle)> WaveTimer for Once<F> {
            fn fire(&mut self, b: &mut Battle) -> Option<f64> {
                (self.0.take().unwrap())(b);
                None
            }
        }
        self.schedule_wave(delay, Once(Some(action)), holds_battle);
    }

    /// What projectile `key` does `delay` seconds after `source` fired it. One that stops with its source does
    /// nothing once that deployment is gone.
    pub fn after_projectile(
        &mut self,
        key: &str,
        source: usize,
        delay: f64,
        holds_battle: bool,
        action: impl FnOnce(&mut Battle) + 'static,
    ) {
        let bound = simcore_model::projectile_source::stops_with_source(key)
            .then(|| self.actors[source].seq);
        self.after_effect(delay, holds_battle, move |b| {
            let a = &b.actors[source];
            if bound.is_none_or(|seq| a.alive && a.seq == seq) {
                action(b);
            }
        });
    }

    pub fn passable_center(&self, parent: usize) -> (f64, f64) {
        let (x, y) = self.actors[parent].position();
        let (c, r) = ((x + 0.5).floor(), (y + 0.5).floor());
        if self.ground_at(c, r) { (c, r) } else { (x, y) }
    }
    /// Replaces the parent with `count` children around its tile after `delay`. The offsets are drawn when
    /// the timer expires, row before column.
    pub fn replace_on_tile(&mut self, parent: usize, delay: f64, count: usize, offset: f64) {
        let (x, y) = self.passable_center(parent);
        self.after_effect(delay, true, move |b| {
            for _ in 0..count {
                let py = y + (b.rng_draw() * 2. - 1.) * offset;
                let px = x + (b.rng_draw() * 2. - 1.) * offset;
                b.spawn_deathrattle_child_at(parent, px, py);
            }
        });
    }
    pub fn low_at(&self, x: f64, y: f64) -> bool {
        let tile = (crate::math::floor_to_i32(y + 0.5), crate::math::floor_to_i32(x + 0.5));
        self.grid.inside(tile) && self.grid.low(tile)
    }
    pub fn ground_at(&self, x: f64, y: f64) -> bool {
        let tile = (crate::math::floor_to_i32(y + 0.5), crate::math::floor_to_i32(x + 0.5));
        self.grid.inside(tile) && self.grid.ground_passable(tile)
    }
    pub fn kill_wave_actor(&mut self, i: usize, killer: Option<usize>) {
        self.kill(i, killer);
    }

    pub fn enemy_start_tiles(&self) -> impl Iterator<Item = Tile> + '_ {
        self.grid.enemy_start_tiles()
    }

    pub fn nearest_boss_goal(&self, (r, c): Tile) -> Option<Tile> {
        let spawns = self.content.get::<BossSpawns>()?;
        spawns
            .goals
            .iter()
            .copied()
            .filter(|&tile| self.grid.inside(tile))
            .min_by_key(|&(y, x)| (y - r).pow(2) + (x - c).pow(2))
    }

    /// An enemy at an exit. In a leader battle its first one takes no life, whichever tile it is: it spawns anew in the
    /// form it first entered with, at full health and with none of its effects, on the level's `boss_escaped_walk` or
    /// `boss_escaped_fly` branch for that form. The tutorial level has no such branch: there the enemy is gone.
    pub(super) fn reach_exit(&mut self, actor: usize) {
        let a = &self.actors[actor];
        if a.escaped || self.content.get::<BossSpawns>().is_none() {
            return self.leak(actor, false);
        }
        let def = Rc::clone(a.entered_as.as_ref().unwrap());
        let branch = if def.flying { "boss_escaped_fly" } else { "boss_escaped_walk" };
        let Some(row) = self.boss_branch_route(branch) else {
            return self.exit_field(actor);
        };
        let route = tile(&row["start"]).and_then(|start| {
            compile_spawn_route(&self.grid, &RouteRow::from_value(row)?, start)
        });
        let route = match route {
            Ok(route) => route,
            Err(reason) => {
                self.fault.get_or_insert(reason);
                return;
            }
        };
        let (counted, in_total, unite) = (a.counted, a.in_total, a.unite_runtime);
        let spawn = Spawn {
            at: self.time(),
            input: Rc::clone(a.input.as_ref().unwrap()),
            children: Rc::clone(&a.children),
            def,
            route,
            counted,
        };
        self.exit_field(actor);
        let next = self.spawn(spawn, None);
        let next = &mut self.actors[next];
        next.in_total = in_total;
        next.unite_runtime = unite;
        next.escaped = true;
    }

    pub fn boss_summon_mods_for(&self, parent: usize, hp_ratio: f64) -> Value {
        let fallback = self.actors.get(parent).map(|a| &a.spawn_input()["mods"]);
        summon_mods(&self.content, fallback, hp_ratio)
    }

    fn enemy_capacity_reached(&self) -> bool {
        self.actors.len() >= MAX_ALIVE_ENEMIES
            // the field's enemies only (a map device such as 盐坨子炮 is not one of them)
            && self.actors.iter().filter(|actor| actor.is_alive() && actor.is_field_enemy()).count()
                >= MAX_ALIVE_ENEMIES
    }

    /// Spawns an immobile enemy from an inline definition. It does not count toward the wave total.
    pub fn spawn_static_enemy(&mut self, anchor: usize, request: StaticEnemy<'_>) -> Option<usize> {
        if self.enemy_capacity_reached() {
            self.fault.get_or_insert_with(|| {
                format!("enemy capacity reached while spawning {}", request.key)
            });
            return None;
        }
        let original = self.actors.get(anchor)?;
        let mass_level = original.enemy_definition()?.mass_level;
        if request.key.is_empty()
            || !original.is_alive()
            || ![
                request.max_hp,
                request.defense,
                request.resistance,
                mass_level,
            ]
            .into_iter()
            .all(f64::is_finite)
        {
            return None;
        }
        let key = request.key;
        let position = original.position();
        let start = original.tile();
        let owner = original
            .field_owner
            .and_then(|index| self.field.players.get(index))
            .map(|player| player.id.as_str());
        let input = json!({"enemyKey": key, "ownerPlayerId": owner});
        let definitions = json!({ (key): {
            "maxHp": request.max_hp, "atk": 0., "def": request.defense, "res": request.resistance,
            "massLevel": mass_level, "moveSpeed": 0., "dmgType": "none", "applyWay": "NONE",
            "lpr": 0., "notCountInTotal": true
        }});
        let def = enemy_for_spawn(
            &definitions,
            &Value::Null,
            &input,
            false,
            self.registry.waves.read_ability,
        )
        .ok()?;
        let route = Route {
            start,
            legs: vec![Leg::Move(MoveCheckpoint::centered(start), true)],
            ..Default::default()
        };
        let spawn = Spawn {
            at: self.time(),
            input: Rc::new(input),
            def: Rc::new(def),
            route,
            children: Children::default(),
            counted: false,
        };
        let index = self.spawn(spawn, Some(position));
        self.actors[index].exempt_from_timeout_leak = true;
        Some(index)
    }

    /// Enemy-side map devices enter after the opening effects and before the battle-start event. They
    /// stand on their own tile, are not counted, do not leak at timeout and do not hold the battle open.
    pub(super) fn spawn_stage_enemies(&mut self) {
        let Some(pending) = self.content.get_mut::<StageEnemies>() else {
            return;
        };
        for (definitions, input, tile) in std::mem::take(&mut pending.0) {
            self.place_enemy_device(&definitions, input, tile);
        }
    }

    /// A device of the enemy's side set down during the battle, described by its own `record`. Like
    /// a map device it is no enemy of the wave: not counted, and the battle does not wait for it.
    pub fn spawn_enemy_device(&mut self, record: Value, tile: Tile) -> Option<usize> {
        if self.enemy_capacity_reached() {
            self.fault.get_or_insert_with(|| format!("enemy capacity reached while spawning {}", record["key"]));
            return None;
        }
        let key = record["key"].as_str()?.to_owned();
        let input = json!({"enemyKey": key, "fixedDevice": true});
        self.place_enemy_device(&json!({ (key): record }), input, tile)
    }

    fn place_enemy_device(&mut self, definitions: &Value, input: Value, tile: Tile) -> Option<usize> {
        let def = match enemy_for_spawn(definitions, &Value::Null, &input, true, self.registry.waves.read_ability) {
            Ok(def) => def,
            Err(reason) => {
                self.fault.get_or_insert(reason);
                return None;
            }
        };
        let spawn = Spawn {
            at: self.time(),
            input: Rc::new(input),
            def: Rc::new(def),
            route: Route {
                start: tile,
                legs: vec![Leg::Move(MoveCheckpoint::centered(tile), true)],
                ..Default::default()
            },
            children: Children::default(),
            counted: false,
        };
        let index = self.spawn(spawn, Some((f64::from(tile.1), f64::from(tile.0))));
        self.actors[index].exempt_from_timeout_leak = true;
        Some(index)
    }

    /// A runtime spawn stays outside the scheduled wave total even if its kills/leaks count.
    pub fn spawn_boss_enemy(
        &mut self,
        input: Value,
        position: Option<(f64, f64)>,
    ) -> Option<usize> {
        let source = self.content.get::<BossSpawns>()?;
        let route = &input["route"];
        let position = position
            .or_else(|| Some((route["start"][1].as_f64()?, route["start"][0].as_f64()?)))?;
        let start = (
            crate::math::floor_to_i32(position.1 + 0.5),
            crate::math::floor_to_i32(position.0 + 0.5),
        );
        let build = || -> SimResult<Spawn> {
            let def = Rc::new(source.definitions.enemy(
                input["enemyKey"].as_str().ok_or("missing enemy key")?,
                &source.overrides,
                &input["mods"],
                self.registry.waves.read_ability,
            )?);
            let children = prepare_children(
                &def,
                &source.definitions,
                &source.overrides,
                &child_mods(&input, &self.content),
                self.registry.waves,
                &mut Vec::new(),
            )?;
            Ok(Spawn {
                at: self.time(),
                counted: spawn_counts(&input, def.not_count_in_total),
                def,
                children,
                route: compile_spawn_route(&self.grid, &RouteRow::from_value(&input["route"])?, start)?,
                input: Rc::new(input),
            })
        };
        match build() {
            Ok(spawn) => Some(self.spawn(spawn, Some(position))),
            Err(reason) => {
                self.fault.get_or_insert(reason);
                None
            }
        }
    }

    /// Schedules the second copy of the leader's spawns where a second leader comes, once per leader.
    pub fn schedule_boss_mirror(&mut self, leader: usize, branch: &str) {
        if !self.field.second_leader || !self.actors[leader].is_boss() {
            return;
        }
        let key = self.actors[leader].key.clone();
        let Some(spawns) = self.content.get_mut::<BossSpawns>() else {
            return;
        };
        if !spawns.mirrors.insert(key.clone()) {
            return;
        }
        let requests = list(&spawns.branches[branch][0]).to_vec();
        let mods = self.actors[leader].spawn_input()["mods"].clone();
        for mut request in requests
            .into_iter()
            .filter(|request| request["enemyKey"] == key)
        {
            let delay = (self.lead_in() + num(&request, "time", 0.) - self.time()).max(0.);
            request["tag"] = json!("boss");
            request["mods"] = mods.clone();
            self.after_effect(delay, false, move |battle| {
                if battle
                    .actors
                    .iter()
                    .filter(|actor| {
                        actor.alive && actor.is_boss() && request["enemyKey"] == actor.key
                    })
                    .take(2)
                    .count()
                    < 2
                {
                    battle.spawn_boss_enemy(request, None);
                }
            });
        }
    }

    /// The normalized route of a template branch's first action.
    pub fn boss_branch_route(&self, branch: &str) -> Option<&Value> {
        let route = &self.content.get::<BossSpawns>()?.branches[branch][0][0]["route"];
        route.is_object().then_some(route)
    }

    /// Tiles of the static devices each phase of the branch activates, in template order.
    pub fn boss_device_branch(&self, branch: &str) -> Vec<Vec<Tile>> {
        self.content
            .get::<BossSpawns>()
            .map_or_else(Vec::new, |spawns| {
                list(&spawns.branches[branch])
                    .iter()
                    .map(|phase| {
                        list(phase)
                            .iter()
                            .filter_map(|action| tile(&action["deviceTile"]).ok())
                            .collect()
                    })
                    .collect()
            })
    }

    pub fn spawn_boss_branch(
        &mut self,
        branch: &str,
        phase: usize,
        mods: &Value,
    ) -> Option<Vec<usize>> {
        let phases = self.content.get::<BossSpawns>()?.branches[branch].as_array()?;
        let requests = phases
            .get(phase.min(phases.len().saturating_sub(1)))
            .map(list)?
            .to_vec();
        let mut spawned = vec![];
        for mut request in requests {
            if request["enemyKey"].is_null() {
                continue;
            }
            request["mods"] = mods.clone();
            let count = num(&request, "count", 1.)
                .ceil()
                .clamp(1., MAX_ALIVE_ENEMIES as f64) as usize;
            for _ in 0..count {
                if self.enemy_capacity_reached() {
                    return Some(spawned);
                }
                if let Some(index) = self.spawn_boss_enemy(request.clone(), None) {
                    spawned.push(index);
                }
            }
        }
        Some(spawned)
    }

    /// A summoned enemy that walks to the exit leaks like a scheduled one, unless its summon is harmless or
    /// it costs less than 1 life point. This covers death spawns, the parasite's 大君之赐, the giant rock
    /// spiders' summons, the breeders' death spawn and the 集养者 split. They stay outside the scheduled
    /// wave total.
    pub fn walking_child(&self) -> WaveChildSpawn {
        WaveChildSpawn {
            counted: true,
            ..Default::default()
        }
    }

    pub fn spawn_deathrattle_child_at(&mut self, parent: usize, x: f64, y: f64) {
        let options = self.walking_child();
        self.spawn_child_at(parent, x, y, options);
    }

    pub fn spawn_child_at(
        &mut self,
        parent: usize,
        x: f64,
        y: f64,
        options: WaveChildSpawn,
    ) -> Option<usize> {
        self.spawn_wave_child(parent, x, y, Some(parent), options)
    }
    pub fn spawn_stationary_child(&mut self, parent: usize, x: f64, y: f64) {
        self.spawn_wave_child(parent, x, y, None, WaveChildSpawn::default());
    }
    pub fn replace_fallen_enemy(&mut self, parent: usize, fallen: usize) {
        let (x, y) = self.actors[fallen].position();
        let options = self.walking_child();
        self.spawn_wave_child(parent, x, y, Some(fallen), options);
    }
    fn spawn_wave_child(
        &mut self,
        parent: usize,
        x: f64,
        y: f64,
        route_owner: Option<usize>,
        options: WaveChildSpawn,
    ) -> Option<usize> {
        let a = &self.actors[parent];
        let children = Rc::clone(&a.children);
        let child = children.get(options.slot)?.as_ref()?;
        let def = &child.def;
        // A leader's spawn mods leave out the health multiplier (its health is the leader pool), but its
        // children are ordinary enemies and carry the round's multipliers.
        let mut mods = child_mods(a.spawn_input(), &self.content).into_owned();
        if let Some(obj) = mods.as_object_mut() {
            obj.remove("bountyId");
            obj.remove("bountyCoins");
        }
        let input = json!({"enemyKey":def.key,"mods":mods,"sourcePlayerId":a.spawn_input()["sourcePlayerId"],"ownerPlayerId":self.owner});
        let px = x.clamp(
            self.grid.rect[2] as f64 - 0.5,
            self.grid.rect[3] as f64 + 0.5,
        );
        let py = y.clamp(
            self.grid.rect[0] as f64 - 0.5,
            self.grid.rect[1] as f64 + 0.5,
        );
        let (start, has_checkpoints, legs) = if let Some(owner) = route_owner {
            let route = &self.actors[owner].route;
            let mut legs = route.legs[route.leg..].to_vec();
            if let (Some(Leg::Wait(w)), Some(left)) = (legs.first_mut(), route.wait) {
                *w = left;
            }
            (route.start, route.has_checkpoints, legs)
        } else {
            // Every offset child stays at the parent's tile.
            let [r0, r1, c0, c1] = self.grid.rect;
            let end = (
                (crate::math::floor_to_i32(a.y + 0.5)).clamp(r0, r1),
                (crate::math::floor_to_i32(a.x + 0.5)).clamp(c0, c1),
            );
            let start = (py.round() as i32, px.round() as i32);
            (
                start,
                true,
                vec![
                    Leg::Wait(99999.),
                    Leg::Move(MoveCheckpoint::centered(end), true),
                ],
            )
        };
        let index = self.actors.len();
        self.spawn(
            Spawn {
                at: self.time(),
                input: Rc::new(input),
                def: def.clone(),
                children: child.children.clone(),
                route: Route {
                    legs,
                    start,
                    has_checkpoints,
                    ..Default::default()
                },
                counted: options.counted && def.lpr >= 1. && !def.not_count_in_total,
            },
            Some((px, py)),
        );
        if let Some(ratio) = options.hp_ratio {
            let actor = &mut self.actors[index];
            let max_hp = actor.effective_max_hp();
            actor.set_enemy_hp((max_hp * ratio).max(1.)); // copies keep at least 1 HP
        }
        Some(index)
    }
}

pub(super) fn install(h: &mut hooks::Hooks) {
    // The enemy's own kit is installed before the leader and player spawn handlers.
    h.on_enemy_spawn.on(100, false, |b, i, _| {
        if let Some(ability) = b.actors[i].enemy_ability().cloned() {
            (b.registry.waves.spawn)(b, i, &ability);
            if let Some(handler) = (b.registry.waves.companion_death)(&ability) {
                b.content
                    .get_or_default::<DeathWatch>()
                    .0
                    .push((i, handler));
            }
        }
    });
    // Enemy damage handlers run at priority 50, before bonds: the target's first, then the source's.
    h.on_damage_taken.on(50, false, |b, target, event, amount| {
        if event.kind == DamageType::Element {
            return;
        }
        if let Some(ability) = b.actors[target].enemy_ability().cloned() {
            (b.registry.waves.taken)(b, target, &ability, event, amount);
        }
        if let Some(source) = event.source
            && event.is_attack
            && event.path.is_some()
            && !b.actors[target].is_enemy()
            && let Some(ability) = b.actors[source].enemy_ability().cloned()
        {
            (b.registry.waves.dealt)(b, source, target, &ability, event, amount);
        }
    });
    // Runs after the priority-300 handlers that make a whole attack miss.
    h.on_damage_hit.on(200, false, |b, target, damage| {
        if !damage.cancel
            && let Some(source) = damage.source
            && let Some(ability) = b.actors[source].enemy_ability().cloned()
        {
            (b.registry.waves.hit_out)(b, source, target, &ability, damage);
        }
    });
    h.on_damage_hit.on(-500, false, |b, i, d| {
        if !d.cancel
            && let Some(a) = b.actors[i].enemy_ability().cloned()
        {
            (b.registry.waves.incoming)(b, i, &a, d);
        }
    });
    // Leaders are immune to erosion gauge damage.
    h.on_element_hit.on(100, false, |b, target, damage| {
        if b.actors[target].is_boss() && damage.element == Some("erosion") {
            damage.cancel = true;
        }
    });
    h.on_status_applied.on(50, false, |b, _, i, event, _| {
        if let Some(ability) = b.actors[i].enemy_ability().cloned() {
            (b.registry.waves.status_applied)(b, i, &ability, event.status);
        }
    });
    h.on_blocked.on(50, false, |b, blocker, i| {
        if let Some(a) = b.actors[i].enemy_ability().cloned() {
            (b.registry.waves.blocked)(b, i, blocker, &a);
        }
    });
    // 阻隔工事 (100 HP, 0 DEF, 0 RES): the blocked enemy breaks it by attacking it, so HP decides how many
    // hits it takes. An enemy that cannot attack breaks it after one attack interval.
    h.on_blocked.on(0, false, |b, device, enemy| {
        let harmless = b.actors[enemy]
            .enemy
            .as_ref()
            .is_some_and(|d| d.dmg_type == DamageType::None)
            || b.actors[enemy].s.atk <= 0.;
        if b.actors[device].key == "trap_1105_accrate" && b.actors[device].device && harmless {
            b.schedule(
                b.actors[enemy].attack_period().clamp(0.1, 10.),
                Action::Break { device, enemy },
            );
        }
    });
    h.on_kill_victim.on(1000, false, |b, _, victim| {
        if b.actors[victim]
            .enemy_ability()
            .cloned()
            .is_some_and(|ability| (b.registry.waves.prevent_death)(b, victim, &ability))
            && b.actors[victim].hp.get() > 0.
        {
            b.stop_propagation();
        }
    });
    h.on_heal.on(-50, false, |b, _, target, amount, opts| {
        if !opts.regen && *amount > 0. && !b.actors[target].is_enemy() {
            b.actor_mut(target).remove("ab:bleed");
        }
    });
    h.on_enemy_death.on(0, false, |b, i, killer| {
        if let Some(ability) = b.actors[i].enemy_ability().cloned() {
            (b.registry.waves.death)(b, i, &ability, killer);
        }
        b.notify_enemy_departure(i, DeathReason::Killed);
    });
    // Enemy abilities run before the default-priority device tick.
    h.on_tick.on(50, false, |b, _| {
        b.wave_auras();
    });
}

#[cfg(test)]
mod spawn_tests {
    use super::*;

    #[test]
    fn explicit_count_overrides_tag_and_definition() {
        assert!(spawn_counts(&json!({"tag": "duck"}), false));
        assert!(!spawn_counts(&json!({"tag": "part"}), false));
        assert!(!spawn_counts(&json!({"tag": "boss"}), false));
        assert!(spawn_counts(
            &json!({"tag": "part", "countInTotal": true}),
            true
        ));
        assert!(!spawn_counts(
            &json!({"tag": "bounty", "countInTotal": false}),
            false
        ));
    }
}
