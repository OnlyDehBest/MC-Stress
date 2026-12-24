use crate::world::World;

pub const HALF_WIDTH: f64 = 0.3;
pub const HEIGHT: f64 = 1.8;
const GRAVITY: f64 = 0.08;
const DRAG: f64 = 0.98;
const JUMP_VELOCITY: f64 = 0.42;
const STEP_HEIGHT: f64 = 0.6;
const JUMP_REACH: f64 = 1.25;
const SWIM_DEPTH: f64 = 0.4;
const SWIM_ACCELERATION: f64 = 0.04;
const WATER_DRAG: f64 = 0.8;
const WATER_GRAVITY: f64 = 0.005;
const WATER_SPEED: f64 = 0.5;
const CLIMB_OUT_VELOCITY: f64 = 0.3;
const EPSILON: f64 = 1.0e-6;
const CLIMB_SPEED: f64 = 0.375;
const UNLOADED_DESCENT: f64 = 0.1;
const FLIGHT_SUBSTEPS: u32 = 2;

#[derive(Clone, Copy, Default)]
pub struct Body {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub velocity_y: f64,
    pub on_ground: bool,
    pub has_seen_terrain: bool,
}

#[derive(PartialEq, Eq, Debug)]
pub enum Outcome {
    Moved,
    Blocked,
}

fn span(center: f64) -> std::ops::RangeInclusive<i32> {
    (center - HALF_WIDTH + EPSILON).floor() as i32..=(center + HALF_WIDTH - EPSILON).floor() as i32
}

fn covered(world: &World, x: f64, z: f64) -> bool {
    span(x).all(|block_x| span(z).all(|block_z| world.is_loaded(block_x, block_z)))
}

fn obstacle(world: &World, x: f64, y: f64, z: f64) -> Option<f64> {
    let mut highest: Option<f64> = None;
    for block_x in span(x) {
        for block_z in span(z) {
            for block_y in y.floor() as i32 - 1..=(y + HEIGHT - EPSILON).floor() as i32 {
                let height = world.height(block_x, block_y, block_z);
                let top = f64::from(block_y) + height;
                if height > 0.0 && top > y + EPSILON && f64::from(block_y) < y + HEIGHT - EPSILON {
                    highest = Some(highest.map_or(top, |current| current.max(top)));
                }
            }
        }
    }
    highest
}

fn landing(world: &World, x: f64, from: f64, to: f64, z: f64) -> Option<f64> {
    let mut highest: Option<f64> = None;
    for block_x in span(x) {
        for block_z in span(z) {
            for block_y in to.floor() as i32 - 1..=from.floor() as i32 {
                let height = world.height(block_x, block_y, block_z);
                let top = f64::from(block_y) + height;
                if height > 0.0 && top <= from + EPSILON && top >= to - EPSILON {
                    highest = Some(highest.map_or(top, |current| current.max(top)));
                }
            }
        }
    }
    highest
}

impl Body {
    pub fn grounded(&self, world: &World) -> bool {
        world.is_loaded(self.x.floor() as i32, self.z.floor() as i32)
            && (self.on_ground || self.is_swimming(world))
    }

    pub fn tick(&mut self, world: &World, step_x: f64, step_z: f64) -> Outcome {
        if !world.is_loaded(self.x.floor() as i32, self.z.floor() as i32) {
            if self.has_seen_terrain && !self.on_ground && self.y > f64::from(world.min_y()) {
                self.y -= UNLOADED_DESCENT;
            }
            return Outcome::Moved;
        }
        self.has_seen_terrain = true;
        let swimming = self.is_swimming(world);
        let speed = if swimming { WATER_SPEED } else { 1.0 };
        self.fall(world, swimming);
        let stuck = obstacle(world, self.x, self.y, self.z).is_some();
        let (step_x, step_z) = (step_x * speed, step_z * speed);
        let along_x = (step_x, 0.0);
        let along_z = (0.0, step_z);
        let order = if step_x.abs() < step_z.abs() {
            [along_z, along_x]
        } else {
            [along_x, along_z]
        };
        let [first, second] = order.map(|(x, z)| self.slide(world, x, z, stuck, swimming));
        if first == Outcome::Blocked || second == Outcome::Blocked {
            Outcome::Blocked
        } else {
            Outcome::Moved
        }
    }

    pub fn fly(&mut self, world: &World, step_x: f64, step_z: f64, altitude: f64) -> Outcome {
        if !world.is_loaded(self.x.floor() as i32, self.z.floor() as i32) {
            return Outcome::Moved;
        }
        self.has_seen_terrain = true;
        self.velocity_y = 0.0;
        self.on_ground = false;
        if self.y < altitude {
            let target = (self.y + CLIMB_SPEED).min(altitude);
            if obstacle(world, self.x, target, self.z).is_none() {
                self.y = target;
            }
        }
        let part = f64::from(FLIGHT_SUBSTEPS);
        for _ in 0..FLIGHT_SUBSTEPS {
            let (x, z) = (self.x + step_x / part, self.z + step_z / part);
            if !covered(world, x, z) {
                return Outcome::Blocked;
            }
            if obstacle(world, x, self.y, z).is_none() {
                (self.x, self.z) = (x, z);
            } else if obstacle(world, self.x, self.y + CLIMB_SPEED, self.z).is_none() {
                self.y += CLIMB_SPEED;
                return Outcome::Moved;
            } else {
                return Outcome::Blocked;
            }
        }
        Outcome::Moved
    }

    pub fn is_swimming(&self, world: &World) -> bool {
        world.is_liquid(
            self.x.floor() as i32,
            (self.y + SWIM_DEPTH).floor() as i32,
            self.z.floor() as i32,
        )
    }

    fn fall(&mut self, world: &World, swimming: bool) {
        if swimming {
            self.velocity_y += SWIM_ACCELERATION;
        }
        let target = self.y + self.velocity_y;
        if self.velocity_y <= 0.0 {
            match landing(world, self.x, self.y, target, self.z) {
                Some(ground) => {
                    self.y = ground;
                    self.velocity_y = 0.0;
                    self.on_ground = true;
                }
                None => {
                    self.y = target;
                    self.on_ground = false;
                }
            }
        } else if obstacle(world, self.x, target, self.z).is_some() {
            self.velocity_y = 0.0;
        } else {
            self.y = target;
            self.on_ground = false;
        }
        self.velocity_y = if swimming {
            self.velocity_y * WATER_DRAG - WATER_GRAVITY
        } else {
            (self.velocity_y - GRAVITY) * DRAG
        };
    }

    fn slide(
        &mut self,
        world: &World,
        step_x: f64,
        step_z: f64,
        stuck: bool,
        swimming: bool,
    ) -> Outcome {
        if step_x == 0.0 && step_z == 0.0 {
            return Outcome::Moved;
        }
        let x = self.x + step_x;
        let z = self.z + step_z;
        if !covered(world, x, z) {
            return Outcome::Blocked;
        }
        let Some(top) = obstacle(world, x, self.y, z) else {
            (self.x, self.z) = (x, z);
            return Outcome::Moved;
        };
        if stuck {
            (self.x, self.z) = (x, z);
            return Outcome::Moved;
        }
        let rise = top - self.y;
        if self.on_ground && rise <= STEP_HEIGHT && obstacle(world, x, top, z).is_none() {
            (self.x, self.y, self.z) = (x, top, z);
            return Outcome::Moved;
        }
        if rise <= JUMP_REACH && obstacle(world, x, top, z).is_none() {
            if swimming {
                self.velocity_y = CLIMB_OUT_VELOCITY;
                self.on_ground = false;
            } else if self.on_ground {
                self.velocity_y = JUMP_VELOCITY;
                self.on_ground = false;
            }
            return Outcome::Moved;
        }
        Outcome::Blocked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(x: f64, y: f64, z: f64) -> Body {
        Body {
            x,
            y,
            z,
            ..Body::default()
        }
    }

    #[test]
    fn falls_and_rests_on_the_floor() {
        let world = World::flat(63, 1);
        let mut player = body(0.5, 70.0, 0.5);
        for _ in 0..60 {
            player.tick(&world, 0.0, 0.0);
        }
        assert_eq!(player.y, 64.0);
        assert!(player.on_ground);
    }

    #[test]
    fn jumps_over_a_one_block_ledge() {
        let mut world = World::flat(63, 1);
        for z in -2..3 {
            for x in 3..8 {
                world.set_block(x, 64, z, 1);
            }
        }
        let mut player = body(0.5, 64.0, 0.5);
        player.on_ground = true;
        let mut previous = player.y;
        for _ in 0..30 {
            assert_eq!(player.tick(&world, 0.2, 0.0), Outcome::Moved);
            assert!(player.y - previous <= JUMP_VELOCITY + EPSILON);
            previous = player.y;
        }
        assert_eq!(player.y, 65.0);
        assert!(player.x > 4.0);
    }

    #[test]
    fn a_two_block_wall_stops_the_bot_outside_it() {
        let mut world = World::flat(63, 1);
        for z in -2..3 {
            world.set_block(3, 64, z, 1);
            world.set_block(3, 65, z, 1);
        }
        let mut player = body(0.5, 64.0, 0.5);
        player.on_ground = true;
        let mut blocked = false;
        for _ in 0..30 {
            blocked |= player.tick(&world, 0.2, 0.0) == Outcome::Blocked;
        }
        assert!(blocked);
        assert!(player.x + HALF_WIDTH <= 3.0 + EPSILON);
    }

    #[test]
    fn a_body_on_a_sea_bed_swims_up_to_the_surface() {
        let mut world = World::flat(63, 1);
        world.flood((-3, 64, -3), (3, 69, 3));
        let mut player = body(0.5, 64.0, 0.5);
        player.on_ground = true;
        for _ in 0..80 {
            player.tick(&world, 0.0, 0.0);
        }
        for _ in 0..40 {
            player.tick(&world, 0.0, 0.0);
            assert!(player.y > 68.5 && player.y < 70.6, "y {}", player.y);
        }
    }

    #[test]
    fn a_swimmer_climbs_out_onto_the_shore() {
        let mut world = World::flat(63, 1);
        world.flood((-3, 64, -3), (3, 66, 3));
        for z in -3..4 {
            for x in 4..10 {
                for y in 64..67 {
                    world.set_block(x, y, z, 1);
                }
            }
        }
        let mut player = body(0.5, 64.0, 0.5);
        player.on_ground = true;
        for _ in 0..160 {
            player.tick(&world, 0.2, 0.0);
            if player.x > 5.0 {
                break;
            }
        }
        for _ in 0..20 {
            player.tick(&world, 0.0, 0.0);
        }
        assert_eq!(player.y, 67.0);
        assert!(player.x > 4.0);
    }

    #[test]
    fn corners_resolve_the_larger_axis_first_like_the_server() {
        let mut world = World::flat(63, 1);
        world.set_block(0, 64, 1, 1);
        let mut player = body(1.262, 64.0, 0.616);
        player.velocity_y = 0.333;
        player.tick(&world, 0.054, 0.209);
        assert_eq!((player.x, player.z), (1.262 + 0.054, 0.616));
    }

    #[test]
    fn the_hitbox_never_reaches_into_an_unloaded_chunk() {
        let world = World::flat(63, 0);
        let mut player = body(15.6, 64.0, 8.5);
        assert_eq!(player.tick(&world, 0.2, 0.0), Outcome::Blocked);
        assert_eq!(player.x, 15.6);
        assert_eq!(player.tick(&world, -0.2, 0.0), Outcome::Moved);
    }

    #[test]
    fn flying_climbs_to_altitude_and_crosses_walls() {
        let mut world = World::flat(63, 1);
        for y in 64..70 {
            world.set_block(4, y, 0, 1);
        }
        let mut player = body(0.5, 64.0, 0.5);
        for _ in 0..30 {
            player.fly(&world, 0.5, 0.0, 68.0);
        }
        assert!(player.x > 6.0, "{}", player.x);
        assert!(player.y >= 70.0, "{}", player.y);
    }

    #[test]
    fn flying_waits_for_missing_chunks() {
        let world = World::flat(63, 0);
        let mut player = body(14.0, 90.0, 8.0);
        for _ in 0..10 {
            player.fly(&world, 1.0, 0.0, 90.0);
        }
        assert!(player.x <= 15.7, "{}", player.x);
        assert_eq!(player.fly(&world, 1.0, 0.0, 90.0), Outcome::Blocked);
    }

    #[test]
    fn an_airborne_bot_sinks_slowly_while_its_chunk_is_missing() {
        let world = World::flat(63, 0);
        let mut player = body(8.0, 200.0, 8.0);
        player.tick(&world, 0.0, 0.0);
        player.x = 100.0;
        let before = player.y;
        player.tick(&world, 0.0, 0.0);
        assert!((before - player.y - 0.1).abs() < 1.0e-9);
    }

    #[test]
    fn a_bot_that_only_flew_still_sinks_over_a_missing_chunk() {
        let world = World::flat(63, 0);
        let mut player = body(8.0, 200.0, 8.0);
        player.fly(&world, 0.0, 0.0, 200.0);
        player.x = 100.0;
        let before = player.y;
        player.tick(&world, 0.0, 0.0);
        assert!(player.y < before);
    }

    #[test]
    fn unloaded_chunk_freezes_physics() {
        let world = World::flat(63, 0);
        let mut player = body(100.5, 70.0, 100.5);
        player.tick(&world, 0.2, 0.0);
        assert_eq!((player.x, player.y), (100.5, 70.0));
    }
}
