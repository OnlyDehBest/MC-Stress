use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, VecDeque};

use crate::world::World;

pub type Pos = (i32, i32, i32);

struct Node {
    cost: f64,
    estimate: f64,
    pos: Pos,
}

impl PartialEq for Node {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for Node {}
impl PartialOrd for Node {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Node {
    fn cmp(&self, other: &Self) -> Ordering {
        other.estimate.total_cmp(&self.estimate)
    }
}

pub fn standable(world: &World, (x, y, z): Pos) -> bool {
    if !world.is_loaded(x, z) || world.is_hazard(x, y, z) || world.is_hazard(x, y + 1, z) {
        return false;
    }
    let inside = world.height(x, y, z);
    let below = world.height(x, y - 1, z);
    let supported = if inside > 0.0 {
        inside <= 0.6
    } else {
        below > 0.6 && below <= 1.0 && !world.is_hazard(x, y - 1, z)
    };
    supported && world.height(x, y + 1, z) == 0.0
}

fn step(world: &World, (x, y, z): Pos, dx: i32, dz: i32) -> Option<(Pos, f64)> {
    let (next_x, next_z) = (x + dx, z + dz);
    if standable(world, (next_x, y, next_z)) {
        return Some(((next_x, y, next_z), 1.0));
    }
    if standable(world, (next_x, y + 1, next_z)) && world.height(x, y + 2, z) == 0.0 {
        return Some(((next_x, y + 1, next_z), 1.6));
    }
    if world.height(next_x, y, next_z) > 0.0 || world.height(next_x, y + 1, next_z) > 0.0 {
        return None;
    }
    (1..=3)
        .find(|drop| standable(world, (next_x, y - drop, next_z)))
        .map(|drop| ((next_x, y - drop, next_z), 1.0 + f64::from(drop) * 0.4))
}

fn neighbours(world: &World, from: Pos, out: &mut Vec<(Pos, f64)>) {
    const STRAIGHT: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];
    const DIAGONAL: [(i32, i32); 4] = [(1, 1), (1, -1), (-1, 1), (-1, -1)];
    out.clear();
    out.extend(
        STRAIGHT
            .iter()
            .filter_map(|&(dx, dz)| step(world, from, dx, dz)),
    );
    let (x, y, z) = from;
    for (dx, dz) in DIAGONAL {
        if standable(world, (x + dx, y, z + dz))
            && standable(world, (x + dx, y, z))
            && standable(world, (x, y, z + dz))
        {
            out.push(((x + dx, y, z + dz), 1.414));
        }
    }
}

fn heuristic(a: Pos, b: Pos) -> f64 {
    let dx = f64::from((a.0 - b.0).abs());
    let dz = f64::from((a.2 - b.2).abs());
    dx.max(dz) + 0.414 * dx.min(dz) + f64::from((a.1 - b.1).abs()) * 0.4
}

pub fn find_path(world: &World, start: Pos, goal: Pos, max_nodes: usize) -> Option<VecDeque<Pos>> {
    let mut open = BinaryHeap::new();
    let mut came_from: HashMap<Pos, Pos> = HashMap::new();
    let mut scores: HashMap<Pos, f64> = HashMap::from([(start, 0.0)]);
    let mut buffer = Vec::with_capacity(8);
    open.push(Node {
        cost: 0.0,
        estimate: heuristic(start, goal),
        pos: start,
    });
    let mut closest = (heuristic(start, goal), start);
    let mut expanded = 0;
    while let Some(Node { cost, pos, .. }) = open.pop() {
        if pos == goal {
            closest = (0.0, pos);
            break;
        }
        if cost > scores.get(&pos).copied().unwrap_or(f64::INFINITY) {
            continue;
        }
        let remaining = heuristic(pos, goal);
        if remaining < closest.0 {
            closest = (remaining, pos);
        }
        expanded += 1;
        if expanded > max_nodes {
            break;
        }
        neighbours(world, pos, &mut buffer);
        for &(next, step_cost) in &buffer {
            let tentative = cost + step_cost;
            if tentative < scores.get(&next).copied().unwrap_or(f64::INFINITY) {
                came_from.insert(next, pos);
                scores.insert(next, tentative);
                open.push(Node {
                    cost: tentative,
                    estimate: tentative + heuristic(next, goal),
                    pos: next,
                });
            }
        }
    }
    let mut current = closest.1;
    let mut path = VecDeque::new();
    while let Some(&previous) = came_from.get(&current) {
        path.push_front(current);
        current = previous;
    }
    (!path.is_empty()).then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_around_a_wall() {
        let mut world = World::flat(63, 1);
        for z in -8..6 {
            world.set_block(3, 64, z, 1);
            world.set_block(3, 65, z, 1);
        }
        let path = find_path(&world, (0, 64, 0), (6, 64, 0), 5000).unwrap();
        assert!(path.iter().any(|p| p.2 >= 6));
        assert_eq!(path.back(), Some(&(6, 64, 0)));
    }

    #[test]
    fn unreachable_goal_still_gets_closer() {
        let world = World::flat(63, 0);
        let path = find_path(&world, (1, 64, 1), (40, 64, 1), 2000).unwrap();
        assert_eq!(path.back().map(|p| p.0), Some(15));
    }
}
