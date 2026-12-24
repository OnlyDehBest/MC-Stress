use std::collections::VecDeque;
use std::f64::consts::{PI, TAU};

use rand::Rng;

use crate::model::{MovementProfile, Travel, FLY_PER_TICK, SPRINT_PER_TICK, WALK_PER_TICK};
use crate::pathfind::{find_path, standable, Pos};
use crate::physics::{Body, Outcome};
use crate::world::World;

const CRUISE_PATIENCE: u32 = 60;
const PATH_BUDGET: usize = 1200;
const STUCK_TICKS: u32 = 40;
const LOOK_AHEAD: f64 = 0.8;
const SAFE_DROP: i32 = 3;

#[derive(Default, Clone, Copy)]
pub struct Intent {
    pub step_x: f64,
    pub step_z: f64,
    pub sprint: bool,
}

pub struct Behaviour {
    travel: Travel,
    disperse_ticks: u32,
    heading: f64,
    path: VecDeque<Pos>,
    best_distance: f64,
    stuck_ticks: u32,
    pause_ticks: u32,
    jitter_ticks: u32,
    swimming: bool,
    cruise_ticks: u32,
    blocked_ticks: u32,
}

impl Behaviour {
    pub fn new(profile: &MovementProfile, spread_seconds: f64) -> Self {
        let mut rng = rand::thread_rng();
        let seconds = spread_seconds * profile.disperse_scale * rng.gen_range(0.6..1.4);
        Behaviour {
            travel: profile.travel,
            disperse_ticks: (seconds * 20.0) as u32,
            heading: rng.gen_range(0.0..TAU),
            path: VecDeque::new(),
            best_distance: f64::INFINITY,
            stuck_ticks: 0,
            pause_ticks: rng.gen_range(0..20),
            jitter_ticks: 0,
            swimming: false,
            cruise_ticks: 0,
            blocked_ticks: 0,
        }
    }

    pub fn cruise(&mut self) -> Intent {
        if self.cruise_ticks == 0 {
            self.turn();
        }
        self.cruise_ticks -= 1;
        self.along_heading(FLY_PER_TICK, false)
    }

    pub fn cruise_feedback(&mut self, outcome: Outcome) {
        if outcome == Outcome::Moved {
            self.blocked_ticks = 0;
            return;
        }
        self.blocked_ticks += 1;
        if self.blocked_ticks > CRUISE_PATIENCE {
            self.turn();
        }
    }

    fn turn(&mut self) {
        let mut rng = rand::thread_rng();
        self.heading = rng.gen_range(0.0..TAU);
        self.cruise_ticks = rng.gen_range(200..600);
        self.blocked_ticks = 0;
    }

    pub fn reset_path(&mut self) {
        self.path.clear();
        self.best_distance = f64::INFINITY;
        self.stuck_ticks = 0;
    }

    pub fn intent(&mut self, world: &World, body: &Body) -> Intent {
        if !world.is_loaded(body.x.floor() as i32, body.z.floor() as i32) {
            return Intent::default();
        }
        self.swimming = body.is_swimming(world);
        if self.swimming {
            self.path.clear();
            return self.along_heading(WALK_PER_TICK, false);
        }
        if self.disperse_ticks > 0 {
            self.disperse_ticks -= 1;
            return self.walk_blind(world, body, WALK_PER_TICK);
        }
        match self.travel {
            Travel::Hold => Intent::default(),
            Travel::Jitter => {
                self.jitter_ticks = self.jitter_ticks.wrapping_add(1);
                let direction = if (self.jitter_ticks / 3).is_multiple_of(2) {
                    1.0
                } else {
                    -1.0
                };
                self.walk_blind(world, body, WALK_PER_TICK * direction)
            }
            Travel::Wander => self.follow(world, body, WALK_PER_TICK * 0.6, false),
            Travel::Roam => self.follow(world, body, WALK_PER_TICK, false),
            Travel::Explore => self.follow(world, body, SPRINT_PER_TICK, true),
        }
    }

    pub fn feedback(&mut self, outcome: Outcome) {
        if outcome == Outcome::Moved {
            return;
        }
        if self.swimming || self.disperse_ticks > 0 || self.travel == Travel::Jitter {
            self.heading = rand::thread_rng().gen_range(0.0..TAU);
        } else {
            self.stuck_ticks += 8;
        }
    }

    fn walk_blind(&mut self, world: &World, body: &Body, speed: f64) -> Intent {
        let intent = self.along_heading(speed, false);
        let reach = LOOK_AHEAD / speed.abs();
        let x = (body.x + intent.step_x * reach).floor() as i32;
        let z = (body.z + intent.step_z * reach).floor() as i32;
        if safe_to_enter(world, (x, (body.y + 0.01).floor() as i32, z)) {
            return intent;
        }
        self.heading = rand::thread_rng().gen_range(0.0..TAU);
        Intent::default()
    }

    fn along_heading(&self, speed: f64, sprint: bool) -> Intent {
        Intent {
            step_x: -self.heading.sin() * speed,
            step_z: self.heading.cos() * speed,
            sprint,
        }
    }

    fn follow(&mut self, world: &World, body: &Body, speed: f64, sprint: bool) -> Intent {
        if self.pause_ticks > 0 {
            self.pause_ticks -= 1;
            return Intent::default();
        }
        while let Some(&(x, y, z)) = self.path.front() {
            let dx = f64::from(x) + 0.5 - body.x;
            let dz = f64::from(z) + 0.5 - body.z;
            let distance = dx.hypot(dz);
            if distance < 0.35 && (f64::from(y) - body.y).abs() < 1.2 {
                self.path.pop_front();
                self.best_distance = f64::INFINITY;
                self.stuck_ticks = 0;
                continue;
            }
            if distance < self.best_distance - 0.01 {
                self.best_distance = distance;
                self.stuck_ticks = 0;
            } else {
                self.stuck_ticks += 1;
            }
            if self.stuck_ticks > STUCK_TICKS {
                self.reset_path();
                self.heading = rand::thread_rng().gen_range(0.0..TAU);
                break;
            }
            if distance < 1.0e-6 {
                return Intent::default();
            }
            let step = speed.min(distance);
            return Intent {
                step_x: dx / distance * step,
                step_z: dz / distance * step,
                sprint,
            };
        }
        self.plan(world, body);
        Intent::default()
    }

    fn plan(&mut self, world: &World, body: &Body) {
        let mut rng = rand::thread_rng();
        let start = (
            body.x.floor() as i32,
            (body.y + 0.01).floor() as i32,
            body.z.floor() as i32,
        );
        if !body.on_ground {
            return;
        }
        let explore = self.travel == Travel::Explore;
        for _ in 0..6 {
            let angle = if explore {
                self.heading + rng.gen_range(-PI / 6.0..PI / 6.0)
            } else {
                rng.gen_range(0.0..TAU)
            };
            let distance = if explore {
                rng.gen_range(20.0..32.0)
            } else {
                rng.gen_range(6.0..24.0)
            };
            let x = start.0 + (-angle.sin() * distance).round() as i32;
            let z = start.2 + (angle.cos() * distance).round() as i32;
            let goal = (-12..=8)
                .map(|offset| (x, start.1 - offset, z))
                .find(|&pos| standable(world, pos));
            let Some(goal) = goal else {
                continue;
            };
            if let Some(path) = find_path(world, start, goal, PATH_BUDGET) {
                self.path = path;
                self.best_distance = f64::INFINITY;
                self.stuck_ticks = 0;
                if self.travel == Travel::Wander {
                    self.pause_ticks = rng.gen_range(40..120);
                }
                return;
            }
        }
        self.heading = rng.gen_range(0.0..TAU);
        self.pause_ticks = 20;
        if explore {
            self.disperse_ticks = 20;
        }
    }
}

fn safe_to_enter(world: &World, (x, y, z): Pos) -> bool {
    for level in (y - SAFE_DROP - 1..=y).rev() {
        if world.is_liquid(x, level, z) {
            return true;
        }
        if world.is_hazard(x, level, z) {
            return false;
        }
        if world.height(x, level, z) > 0.0 {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::BotModel;

    fn run(model: BotModel, ticks: u32) -> Body {
        let world = World::flat(63, 4);
        let profile = model.profile();
        let mut behaviour = Behaviour::new(&profile, 1.0);
        let mut body = Body {
            x: 0.5,
            y: 64.0,
            z: 0.5,
            on_ground: true,
            ..Body::default()
        };
        for _ in 0..ticks {
            let intent = behaviour.intent(&world, &body);
            let outcome = body.tick(&world, intent.step_x, intent.step_z);
            behaviour.feedback(outcome);
        }
        body
    }

    #[test]
    fn explorers_leave_spawn_and_stay_on_the_ground() {
        let body = run(BotModel::Voyager, 200);
        assert!(body.x.hypot(body.z) > 20.0);
        assert_eq!(body.y, 64.0);
    }

    fn disperse_from_a_platform(platform_y: i32) -> f64 {
        let mut world = World::flat(50, 4);
        for x in -3..=3 {
            for z in -3..=3 {
                world.set_block(x, platform_y, z, 1);
            }
        }
        let mut behaviour = Behaviour::new(&BotModel::Sentry.profile(), 30.0);
        let mut body = Body {
            x: 0.5,
            y: f64::from(platform_y + 1),
            z: 0.5,
            on_ground: true,
            ..Body::default()
        };
        for _ in 0..400 {
            let intent = behaviour.intent(&world, &body);
            let outcome = body.tick(&world, intent.step_x, intent.step_z);
            behaviour.feedback(outcome);
        }
        body.y
    }

    #[test]
    fn dispersing_bots_do_not_walk_off_cliffs() {
        for _ in 0..25 {
            assert_eq!(disperse_from_a_platform(63), 64.0);
        }
    }

    #[test]
    fn dispersing_bots_still_take_small_drops() {
        assert_eq!(disperse_from_a_platform(52), 51.0);
    }

    #[test]
    fn a_waypoint_straight_below_never_produces_nan() {
        let world = World::flat(63, 1);
        let mut behaviour = Behaviour::new(&BotModel::Runner.profile(), 0.0);
        behaviour.pause_ticks = 0;
        behaviour.path = VecDeque::from([(0, 62, 0)]);
        let body = Body {
            x: 0.5,
            y: 64.0,
            z: 0.5,
            ..Body::default()
        };
        let intent = behaviour.intent(&world, &body);
        assert_eq!((intent.step_x, intent.step_z), (0.0, 0.0));
    }

    #[test]
    fn idle_bots_do_not_move() {
        let body = run(BotModel::Idle, 100);
        assert_eq!((body.x, body.z), (0.5, 0.5));
    }
}
