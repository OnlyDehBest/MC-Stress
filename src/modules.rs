use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use rand::Rng;
use serde::Deserialize;

use crate::swarm::BotSwarm;

pub const LEADER: u64 = 1;
pub const BLOCK_SLOT: u8 = 0;
pub const THROW_SLOT: u8 = 1;
const FLIGHT_ALTITUDE: i32 = 220;
const DROP_ALTITUDE: i32 = 200;
const COMMANDS_PER_POLL: usize = 8;
const REFILL_PERIOD: Duration = Duration::from_secs(20);
const SETUP_DELAY: Duration = Duration::from_millis(1000);
const REFILL_DELAY: Duration = Duration::from_millis(1500);
const SYNC_GRACE: Duration = Duration::from_secs(1);
const FOOTING: Duration = Duration::from_secs(2);
const MIN_SESSION_SECONDS: u64 = 10;
const MIN_TELEPORT_SECONDS: u64 = 5;
const MIN_ACTION_MS: u64 = 250;
const TICK_MS: u64 = 50;
const FIRST_ACTION_TICKS: u32 = 40;

#[derive(Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Throwable {
    #[default]
    Off,
    Snowball,
    Egg,
}

impl Throwable {
    fn item(self) -> Option<&'static str> {
        match self {
            Throwable::Off => None,
            Throwable::Snowball => Some("snowball"),
            Throwable::Egg => Some("egg"),
        }
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Modules {
    pub churn_seconds: u64,
    pub teleport_seconds: u64,
    pub teleport_range: u32,
    pub flight: bool,
    pub build: bool,
    pub build_interval_ms: u64,
    pub throw: Throwable,
    pub throw_interval_ms: u64,
}

impl Default for Modules {
    fn default() -> Self {
        Modules {
            churn_seconds: 0,
            teleport_seconds: 0,
            teleport_range: 3000,
            flight: false,
            build: false,
            build_interval_ms: 1500,
            throw: Throwable::Off,
            throw_interval_ms: 1000,
        }
    }
}

impl Modules {
    pub fn normalized(mut self) -> Modules {
        let at_least = |value: u64, floor: u64| if value == 0 { 0 } else { value.max(floor) };
        self.churn_seconds = at_least(self.churn_seconds, MIN_SESSION_SECONDS);
        self.teleport_seconds = at_least(self.teleport_seconds, MIN_TELEPORT_SECONDS);
        self.teleport_range = self.teleport_range.clamp(100, 1_000_000);
        self.build_interval_ms = self.build_interval_ms.max(MIN_ACTION_MS);
        self.throw_interval_ms = self.throw_interval_ms.max(MIN_ACTION_MS);
        self
    }

    pub fn needs_operator(&self) -> bool {
        self.teleport_seconds > 0 || self.flight || self.build || self.throw != Throwable::Off
    }

    pub fn labels(&self) -> Vec<&'static str> {
        [
            (self.churn_seconds > 0, "join/quit"),
            (self.teleport_seconds > 0, "teleport"),
            (self.flight, "flight"),
            (self.build, "build"),
            (self.throw != Throwable::Off, "throw"),
        ]
        .iter()
        .filter_map(|(enabled, name)| enabled.then_some(*name))
        .collect()
    }

    pub fn session_length(&self, id: u64) -> Option<Duration> {
        if self.churn_seconds == 0 || id == LEADER {
            return None;
        }
        let base = self.churn_seconds as f64;
        Some(Duration::from_secs_f64(
            base * rand::thread_rng().gen_range(0.5..1.5),
        ))
    }
}

pub struct Timer {
    period: u32,
    left: u32,
}

impl Timer {
    pub fn new(interval: Duration) -> Timer {
        let period = (interval.as_millis() as u64 / TICK_MS).max(1) as u32;
        Timer {
            period,
            left: FIRST_ACTION_TICKS + rand::thread_rng().gen_range(0..period),
        }
    }

    pub fn due(&mut self) -> bool {
        self.left = self.left.saturating_sub(1);
        if self.left > 0 {
            return false;
        }
        self.left = self.period;
        true
    }
}

struct Member {
    name: String,
    setup_due: Option<Instant>,
    refill_due: Instant,
    teleport_due: Option<Instant>,
    survival_due: Option<Instant>,
    grounded_since: Option<Instant>,
}

#[derive(Default)]
struct State {
    operator: bool,
    members: BTreeMap<u64, Member>,
    cursor: u64,
}

#[derive(Default)]
pub struct Conductor {
    state: Mutex<State>,
}

impl Conductor {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn reset(&self) {
        *self.lock() = State::default();
    }

    pub fn join(&self, id: u64, name: &str, modules: &Modules, now: Instant) {
        let teleport_due = (modules.teleport_seconds > 0).then(|| {
            let period = modules.teleport_seconds as f64;
            now + Duration::from_secs_f64(period * rand::thread_rng().gen_range(0.2..1.2))
        });
        self.lock().members.insert(
            id,
            Member {
                name: name.to_string(),
                setup_due: Some(now + SETUP_DELAY),
                refill_due: now + REFILL_DELAY,
                teleport_due,
                survival_due: None,
                grounded_since: None,
            },
        );
    }

    pub fn set_grounded(&self, id: u64, grounded: bool, now: Instant) {
        if let Some(member) = self.lock().members.get_mut(&id) {
            member.grounded_since = grounded.then_some(now);
        }
    }

    pub fn leave(&self, id: u64) {
        self.lock().members.remove(&id);
    }

    pub fn set_operator(&self, operator: bool) -> bool {
        let mut state = self.lock();
        let changed = state.operator != operator;
        state.operator = operator;
        changed
    }

    pub fn operator(&self) -> bool {
        self.lock().operator
    }

    pub fn next_commands(&self, modules: &Modules, now: Instant) -> Vec<String> {
        let mut commands = Vec::new();
        let mut state = self.lock();
        if !state.operator || !modules.needs_operator() {
            return commands;
        }
        let State {
            members, cursor, ..
        } = &mut *state;
        let start = *cursor;
        let order: Vec<u64> = members
            .range(start + 1..)
            .chain(members.range(..=start))
            .map(|(id, _)| *id)
            .collect();
        for id in order {
            if commands.len() >= COMMANDS_PER_POLL {
                break;
            }
            if let Some(member) = members.get_mut(&id) {
                member.collect(modules, now, &mut commands);
                *cursor = id;
            }
        }
        commands
    }
}

impl Member {
    fn collect(&mut self, modules: &Modules, now: Instant, commands: &mut Vec<String>) {
        let name = &self.name;
        if self.setup_due.is_some_and(|due| due <= now) {
            commands.push(format!("gamemode creative {name}"));
            if !modules.flight {
                self.survival_due = Some(now + SYNC_GRACE);
            }
            self.setup_due = None;
        }
        let steady = self
            .grounded_since
            .is_some_and(|since| since + FOOTING <= now);
        if steady && self.survival_due.is_some_and(|due| due <= now) {
            commands.push(format!("gamemode survival {name}"));
            self.survival_due = None;
        }
        if self.refill_due <= now {
            if modules.build {
                commands.push(format!(
                    "item replace entity {name} hotbar.{BLOCK_SLOT} with minecraft:dirt 64"
                ));
            }
            if let Some(item) = modules.throw.item() {
                commands.push(format!(
                    "item replace entity {name} hotbar.{THROW_SLOT} with minecraft:{item} 16"
                ));
            }
            self.refill_due = now + REFILL_PERIOD;
        }
        if self.teleport_due.is_some_and(|due| due <= now) {
            let range = i64::from(modules.teleport_range);
            let mut rng = rand::thread_rng();
            let (x, z) = (rng.gen_range(-range..=range), rng.gen_range(-range..=range));
            let altitude = if modules.flight {
                FLIGHT_ALTITUDE
            } else {
                commands.push(format!("gamemode creative {name}"));
                self.survival_due = Some(now + SYNC_GRACE);
                self.grounded_since = None;
                DROP_ALTITUDE
            };
            commands.push(format!("tp {name} {x} {altitude} {z}"));
            self.teleport_due = Some(now + Duration::from_secs(modules.teleport_seconds));
        }
    }
}

pub fn flight_altitude() -> f64 {
    f64::from(FLIGHT_ALTITUDE)
}

pub struct RosterGuard {
    swarm: Arc<BotSwarm>,
    id: u64,
}

impl RosterGuard {
    pub fn enter(swarm: &Arc<BotSwarm>, id: u64, name: &str, modules: &Modules) -> Self {
        swarm.conductor.join(id, name, modules, Instant::now());
        RosterGuard {
            swarm: swarm.clone(),
            id,
        }
    }
}

impl Drop for RosterGuard {
    fn drop(&mut self) {
        self.swarm.conductor.leave(self.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn later(now: Instant, seconds: u64) -> Instant {
        now + Duration::from_secs(seconds)
    }

    fn drain(conductor: &Conductor, modules: &Modules, now: Instant) -> Vec<String> {
        let mut all = Vec::new();
        loop {
            let batch = conductor.next_commands(modules, now);
            if batch.is_empty() {
                return all;
            }
            all.extend(batch);
        }
    }

    #[test]
    fn nothing_is_sent_without_operator_rights() {
        let (conductor, now) = (Conductor::default(), Instant::now());
        let modules = Modules {
            build: true,
            ..Modules::default()
        };
        conductor.join(2, "Bot_2", &modules, now);
        assert!(drain(&conductor, &modules, later(now, 5)).is_empty());
        conductor.set_operator(true);
        assert_eq!(
            drain(&conductor, &modules, later(now, 5)),
            [
                "gamemode creative Bot_2",
                "item replace entity Bot_2 hotbar.0 with minecraft:dirt 64"
            ]
        );
    }

    #[test]
    fn teleports_never_search_for_the_surface_on_the_server() {
        let now = Instant::now();
        for (flight, altitude) in [(true, " 220 "), (false, " 200 ")] {
            let conductor = Conductor::default();
            let modules = Modules {
                flight,
                teleport_seconds: 60,
                teleport_range: 500,
                ..Modules::default()
            };
            conductor.set_operator(true);
            conductor.join(2, "Bot_2", &modules, now);
            let sent = drain(&conductor, &modules, later(now, 80));
            let jump = sent.iter().find(|c| c.starts_with("tp Bot_2 "));
            assert!(jump.is_some_and(|c| c.contains(altitude)), "{sent:?}");
            assert!(drain(&conductor, &modules, later(now, 81)).is_empty());
        }
    }

    #[test]
    fn a_walker_stays_in_creative_until_it_reports_the_ground() {
        let (conductor, now) = (Conductor::default(), Instant::now());
        let modules = Modules {
            teleport_seconds: 600,
            teleport_range: 500,
            ..Modules::default()
        };
        conductor.set_operator(true);
        conductor.join(2, "Bot_2", &modules, now);
        assert_eq!(
            drain(&conductor, &modules, later(now, 2)),
            ["gamemode creative Bot_2"]
        );
        conductor.set_grounded(2, true, later(now, 3));
        assert!(drain(&conductor, &modules, later(now, 4)).is_empty());
        assert_eq!(
            drain(&conductor, &modules, later(now, 5)),
            ["gamemode survival Bot_2"]
        );
        let jump = drain(&conductor, &modules, later(now, 800));
        assert_eq!(jump[0], "gamemode creative Bot_2");
        assert!(jump[1].starts_with("tp Bot_2 "), "{jump:?}");
        assert!(drain(&conductor, &modules, later(now, 900)).is_empty());
        conductor.set_grounded(2, true, later(now, 900));
        assert_eq!(
            drain(&conductor, &modules, later(now, 902)),
            ["gamemode survival Bot_2"]
        );
    }

    #[test]
    fn every_member_is_served_within_the_command_budget() {
        let (conductor, now) = (Conductor::default(), Instant::now());
        let modules = Modules {
            flight: true,
            ..Modules::default()
        };
        conductor.set_operator(true);
        for id in 1..=20 {
            conductor.join(id, &format!("Bot_{id}"), &modules, now);
        }
        let first = conductor.next_commands(&modules, later(now, 5));
        assert_eq!(first.len(), COMMANDS_PER_POLL);
        let all = drain(&conductor, &modules, later(now, 5));
        assert_eq!(first.len() + all.len(), 20);
    }

    #[test]
    fn a_bot_that_left_gets_nothing() {
        let (conductor, now) = (Conductor::default(), Instant::now());
        let modules = Modules {
            flight: true,
            ..Modules::default()
        };
        conductor.set_operator(true);
        conductor.join(2, "Bot_2", &modules, now);
        conductor.leave(2);
        assert!(drain(&conductor, &modules, later(now, 5)).is_empty());
    }

    #[test]
    fn the_leader_never_churns_and_limits_are_enforced() {
        let modules = Modules {
            churn_seconds: 1,
            ..Modules::default()
        }
        .normalized();
        assert_eq!(modules.churn_seconds, MIN_SESSION_SECONDS);
        assert!(modules.session_length(LEADER).is_none());
        let length = modules.session_length(2).map(|value| value.as_secs());
        assert!(length.is_some_and(|value| (5..15).contains(&value)));
        assert!(!modules.needs_operator());
    }

    #[test]
    fn timers_fire_once_per_period() {
        let mut timer = Timer::new(Duration::from_millis(500));
        let fired = (0..200).filter(|_| timer.due()).count();
        assert!((16..=17).contains(&fired), "{fired}");
    }
}
