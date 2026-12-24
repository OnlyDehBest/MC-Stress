use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::behaviour::Intent;
use crate::modules::{flight_altitude, RosterGuard, Throwable, BLOCK_SLOT, LEADER, THROW_SLOT};
use crate::physics::HALF_WIDTH;
use crate::protocol::{write_string, write_varint};
use crate::stats::CountGuard;

use super::{Dig, Session};

const EYE_HEIGHT: f64 = 1.62;
const ATTACK_RANGE: f64 = 3.0;
const DIG_STOP_TICKS: u32 = 30;
const SUBSCRIBE_EVERY_TICKS: u32 = 100;
const DIG_GIVE_UP_TICKS: u32 = 200;
const MAX_CHAT: usize = 256;
const LOADED_FALLBACK_TICKS: u32 = 600;
const SETTLE_TICKS: u32 = 3;
const TOP_FACE: u8 = 1;
const THROW_PITCH: f32 = -20.0;
const STALL_AFTER: Duration = Duration::from_secs(3);
const PLACE_OFFSETS: [(i32, i32); 8] = [
    (1, 0),
    (-1, 0),
    (0, 1),
    (0, -1),
    (2, 0),
    (-2, 0),
    (0, 2),
    (0, -2),
];

impl Session {
    pub(super) fn tick(&mut self) {
        if !self.player.spawned {
            return;
        }
        self.player.ticks_since_spawn += 1;
        if !self.ready_to_move() {
            return;
        }
        self.confirm_teleports();
        self.announce_loaded();
        self.subscribe_tick_times();

        let responsive = self
            .last_server_tick
            .is_none_or(|at| at.elapsed() < STALL_AFTER);
        self.enlist(responsive);
        let intent = self.advance();
        self.report_ground();

        let walking = intent.step_x != 0.0 || intent.step_z != 0.0;
        if walking {
            self.player.yaw = (-intent.step_x).atan2(intent.step_z).to_degrees() as f32;
            self.player.pitch = 0.0;
            self.moving
                .get_or_insert_with(|| CountGuard::enter(&self.swarm, |s| &s.moving));
        } else {
            self.moving = None;
        }

        self.update_input(walking, intent.sprint && walking);
        if responsive {
            self.act();
        }
        self.send_movement();

        self.connection
            .send(self.config.spec.play_out.tick_end, &[]);
    }

    fn report_ground(&mut self) {
        if self.player.grounded || self.player.flying || !self.player.body.grounded(&self.world) {
            return;
        }
        self.player.grounded = true;
        self.swarm
            .conductor
            .set_grounded(self.id, true, std::time::Instant::now());
    }

    fn advance(&mut self) -> Intent {
        if self.player.flying {
            let intent = self.behaviour.cruise();
            let outcome =
                self.player
                    .body
                    .fly(&self.world, intent.step_x, intent.step_z, flight_altitude());
            self.behaviour.cruise_feedback(outcome);
            return intent;
        }
        let intent = if self.dig.is_some() {
            Intent::default()
        } else {
            self.behaviour.intent(&self.world, &self.player.body)
        };
        let outcome = self
            .player
            .body
            .tick(&self.world, intent.step_x, intent.step_z);
        self.behaviour.feedback(outcome);
        intent
    }

    fn enlist(&mut self, responsive: bool) {
        if self.roster.is_none() {
            self.roster = Some(RosterGuard::enter(
                &self.swarm,
                self.id,
                &self.username,
                &self.config.modules,
            ));
        }
        if self.id == LEADER && responsive {
            let commands = self
                .swarm
                .conductor
                .next_commands(&self.config.modules, std::time::Instant::now());
            for command in commands {
                self.send_command(&command);
            }
        }
    }

    fn ready_to_move(&self) -> bool {
        let player = &self.player;
        let surrounded = self
            .world
            .is_loaded(player.body.x.floor() as i32, player.body.z.floor() as i32);
        player.loaded_sent
            || (player.ticks_since_spawn >= SETTLE_TICKS && surrounded)
            || player.ticks_since_spawn > LOADED_FALLBACK_TICKS
    }

    fn subscribe_tick_times(&mut self) {
        if self.player.ticks_since_spawn % SUBSCRIBE_EVERY_TICKS != SETTLE_TICKS
            || !self.swarm.stats.mspt.wants_samples_from(self.id)
        {
            return;
        }
        let spec = self.config.spec;
        self.connection
            .send(spec.play_out.debug_subscribe, spec.tick_time_subscription());
    }

    fn confirm_teleports(&mut self) {
        let spec = self.config.spec;
        for teleport in std::mem::take(&mut self.player.pending_teleports) {
            let mut confirm = Vec::new();
            write_varint(&mut confirm, teleport.id);
            let mut placement = position_bytes(teleport.position);
            placement.extend_from_slice(&look_bytes(teleport.look));
            if spec.protocol >= 777 {
                confirm.extend_from_slice(&placement);
                self.connection
                    .send(spec.play_out.confirm_teleport, &confirm);
            } else {
                self.connection
                    .send(spec.play_out.confirm_teleport, &confirm);
                placement.push(0);
                self.connection
                    .send(spec.play_out.position_look, &placement);
            }
            self.player.sent_position = teleport.position;
            self.player.sent_look = teleport.look;
            self.player.ticks_since_position = 0;
        }
    }

    fn announce_loaded(&mut self) {
        if !self.player.loaded_sent {
            self.player.loaded_sent = true;
            self.connection
                .send(self.config.spec.play_out.player_loaded, &[]);
        }
    }

    fn update_input(&mut self, walking: bool, sprint: bool) {
        let spec = self.config.spec;
        if sprint != self.player.sprinting {
            self.player.sprinting = sprint;
            let action = match (spec.protocol >= 771, sprint) {
                (true, true) => 1,
                (true, false) => 2,
                (false, true) => 3,
                (false, false) => 4,
            };
            let mut body = Vec::new();
            write_varint(&mut body, self.player.entity_id);
            write_varint(&mut body, action);
            write_varint(&mut body, 0);
            self.connection.send(spec.play_out.player_command, &body);
        }
        let input = u8::from(walking) | if sprint { 0x40 } else { 0 };
        if input != self.player.input {
            self.player.input = input;
            self.connection.send(spec.play_out.player_input, &[input]);
        }
    }

    fn send_movement(&mut self) {
        let out = &self.config.spec.play_out;
        let player = &mut self.player;
        let position = (player.body.x, player.body.y, player.body.z);
        let look = (player.yaw, player.pitch);
        let moved = position != player.sent_position;
        let turned = look != player.sent_look;
        player.ticks_since_position += 1;

        if moved || player.ticks_since_position >= 20 {
            if turned {
                self.send_position_and_look();
                return;
            }
            let mut body = position_bytes(position);
            body.push(u8::from(player.body.on_ground));
            player.sent_position = position;
            player.ticks_since_position = 0;
            player.sent_on_ground = player.body.on_ground;
            self.connection.send(out.position, &body);
        } else if turned {
            let mut body = look_bytes(look);
            body.push(u8::from(player.body.on_ground));
            player.sent_look = look;
            player.sent_on_ground = player.body.on_ground;
            self.connection.send(out.look, &body);
        } else if player.body.on_ground != player.sent_on_ground {
            player.sent_on_ground = player.body.on_ground;
            self.connection
                .send(out.on_ground, &[u8::from(player.body.on_ground)]);
        }
    }

    fn send_position_and_look(&mut self) {
        let player = &mut self.player;
        let position = (player.body.x, player.body.y, player.body.z);
        let look = (player.yaw, player.pitch);
        let mut body = position_bytes(position);
        body.extend_from_slice(&look_bytes(look));
        body.push(u8::from(player.body.on_ground));
        player.sent_position = position;
        player.sent_look = look;
        player.sent_on_ground = player.body.on_ground;
        player.ticks_since_position = 0;
        self.connection
            .send(self.config.spec.play_out.position_look, &body);
    }

    fn act(&mut self) {
        self.continue_digging();
        if self.timers.action.due() {
            if self.config.swing {
                self.swing();
            }
            self.send_next_command();
            if let Some(message) = self.config.chat_message.clone() {
                self.send_chat(&message);
            }
            if self.config.interact {
                self.use_item();
            }
        }
        if self.timers.attack.due() && self.config.attack {
            self.attack_nearest();
        }
        if self.timers.mine.due() && self.config.mine && self.dig.is_none() {
            self.start_digging();
        }
        if self.timers.build.due() && self.config.modules.build {
            self.build();
        }
        if self.timers.throw.due() && self.config.modules.throw != Throwable::Off {
            self.throw();
        }
    }

    fn send_next_command(&mut self) {
        let config = self.config.clone();
        if config.commands.is_empty() {
            return;
        }
        let command = &config.commands[self.command_index % config.commands.len()];
        self.command_index = self.command_index.wrapping_add(1);
        self.send_command(command);
    }

    fn build(&mut self) {
        if self.dig.is_some() {
            return;
        }
        if let Some(target) = self.placed.take() {
            if self.world.height(target.0, target.1, target.2) > 0.0 {
                self.dig_block(target, TOP_FACE);
                return;
            }
        }
        let body = self.player.body;
        let (x, y, z) = (
            body.x.floor() as i32,
            body.y.floor() as i32,
            body.z.floor() as i32,
        );
        let clear_of_self = |cell: i32, center: f64| {
            f64::from(cell + 1) <= center - HALF_WIDTH || f64::from(cell) >= center + HALF_WIDTH
        };
        let free = PLACE_OFFSETS
            .iter()
            .map(|(dx, dz)| (x + dx, y, z + dz))
            .find(|&(bx, by, bz)| {
                (clear_of_self(bx, body.x) || clear_of_self(bz, body.z))
                    && self.world.height(bx, by, bz) <= 0.0
                    && !self.world.is_liquid(bx, by, bz)
                    && self.world.height(bx, by - 1, bz) >= 1.0
            });
        let Some(target) = free else {
            return;
        };
        self.select_slot(BLOCK_SLOT);
        self.sequence += 1;
        let support = (target.0, target.1 - 1, target.2);
        let packet = place_packet(self.config.spec.protocol, support, self.sequence);
        self.connection
            .send(self.config.spec.play_out.block_place, &packet);
        self.swing();
        self.placed = Some(target);
    }

    fn throw(&mut self) {
        self.select_slot(THROW_SLOT);
        self.player.pitch = THROW_PITCH;
        self.use_item();
    }

    fn select_slot(&mut self, slot: u8) {
        self.connection.send(
            self.config.spec.play_out.held_item,
            &i16::from(slot).to_be_bytes(),
        );
    }

    fn swing(&mut self) {
        let spec = self.config.spec;
        let body: &[u8] = if spec.protocol >= 777 { &[] } else { &[0] };
        self.connection.send(spec.play_out.swing, body);
    }

    fn send_command(&mut self, command: &str) {
        let spec = self.config.spec;
        let mut body = Vec::new();
        write_string(&mut body, command);
        if spec.protocol < 766 {
            body.extend_from_slice(&timestamp().to_be_bytes());
            body.extend_from_slice(&0i64.to_be_bytes());
            body.extend_from_slice(&[0, 0, 0, 0, 0]);
        }
        self.connection.send(spec.play_out.chat_command, &body);
    }

    fn send_chat(&mut self, message: &str) {
        let spec = self.config.spec;
        let limited: String = message.chars().take(MAX_CHAT).collect();
        let mut body = Vec::new();
        write_string(&mut body, &limited);
        body.extend_from_slice(&timestamp().to_be_bytes());
        body.extend_from_slice(&0i64.to_be_bytes());
        body.extend_from_slice(&[0, 0, 0, 0, 0]);
        if spec.protocol >= 770 {
            body.push(0);
        }
        self.connection.send(spec.play_out.chat_message, &body);
    }

    fn attack_nearest(&mut self) {
        let spec = self.config.spec;
        let eye = [
            self.player.body.x,
            self.player.body.y + EYE_HEIGHT,
            self.player.body.z,
        ];
        let feet = [eye[0], self.player.body.y, eye[2]];
        let Some((target, position)) = self.entities.nearest(feet, ATTACK_RANGE) else {
            return;
        };
        let [dx, dy, dz] = [
            position[0] - eye[0],
            position[1] + 0.9 - eye[1],
            position[2] - eye[2],
        ];
        self.player.yaw = (-dx).atan2(dz).to_degrees() as f32;
        self.player.pitch = (-dy.atan2(dx.hypot(dz))).to_degrees() as f32;

        let mut body = Vec::new();
        write_varint(&mut body, target);
        if spec.play_out.attack >= 0 {
            self.connection.send(spec.play_out.attack, &body);
        } else {
            write_varint(&mut body, 1);
            body.push(0);
            self.connection.send(spec.play_out.use_entity, &body);
        }
        self.swing();
    }

    fn start_digging(&mut self) {
        let x = self.player.body.x.floor() as i32;
        let y = self.player.body.y.floor() as i32;
        let z = self.player.body.z.floor() as i32;
        let target = [y + 1, y, y - 1].into_iter().find_map(|level| {
            [(1, 0, 4u8), (-1, 0, 5), (0, 1, 2), (0, -1, 3)]
                .into_iter()
                .map(|(dx, dz, side)| {
                    let face = if level < y { TOP_FACE } else { side };
                    ((x + dx, level, z + dz), face)
                })
                .find(|((bx, by, bz), _)| self.world.height(*bx, *by, *bz) > 0.0)
        });
        if let Some((target, face)) = target {
            self.dig_block(target, face);
        }
    }

    fn dig_block(&mut self, target: (i32, i32, i32), face: u8) {
        self.send_dig(0, target, face);
        self.swing();
        self.dig = Some(Dig {
            target,
            face,
            elapsed: 0,
        });
    }

    fn continue_digging(&mut self) {
        let Some(dig) = self.dig.as_mut() else {
            return;
        };
        dig.elapsed += 1;
        let (target @ (x, y, z), face, elapsed) = (dig.target, dig.face, dig.elapsed);
        if self.world.height(x, y, z) <= 0.0 || elapsed >= DIG_GIVE_UP_TICKS {
            self.dig = None;
            return;
        }
        if elapsed == DIG_STOP_TICKS {
            self.send_dig(self.config.spec.stop_digging_action(), target, face);
        }
        if elapsed % 6 == 0 {
            self.swing();
        }
    }

    fn send_dig(&mut self, status: u8, target: (i32, i32, i32), face: u8) {
        self.sequence += 1;
        let mut body = vec![status];
        body.extend_from_slice(&pack_position(target).to_be_bytes());
        body.push(face);
        write_varint(&mut body, self.sequence);
        self.connection
            .send(self.config.spec.play_out.player_action, &body);
    }

    fn use_item(&mut self) {
        let spec = self.config.spec;
        self.sequence += 1;
        let mut body = vec![0];
        write_varint(&mut body, self.sequence);
        if spec.protocol >= 767 {
            body.extend_from_slice(&look_bytes((self.player.yaw, self.player.pitch)));
        }
        self.connection.send(spec.play_out.use_item, &body);
    }

    pub(super) fn send_brand(&mut self) {
        let mut body = Vec::new();
        write_string(&mut body, "minecraft:brand");
        write_string(&mut body, "vanilla");
        self.connection
            .send(self.config.spec.cfg_out.custom_payload, &body);
    }

    pub(super) fn send_client_information(&mut self, packet_id: i32) {
        let mut body = Vec::new();
        write_string(&mut body, "en_us");
        body.push(self.config.view_distance as u8);
        write_varint(&mut body, 0);
        body.push(1);
        body.push(0x7f);
        write_varint(&mut body, 1);
        body.push(0);
        body.push(1);
        if self.config.spec.protocol >= 768 {
            write_varint(&mut body, 0);
        }
        self.connection.send(packet_id, &body);
    }
}

fn pack_position((x, y, z): (i32, i32, i32)) -> i64 {
    ((i64::from(x) & 0x3FF_FFFF) << 38)
        | ((i64::from(z) & 0x3FF_FFFF) << 12)
        | (i64::from(y) & 0xFFF)
}

fn place_packet(protocol: i32, support: (i32, i32, i32), sequence: i32) -> Vec<u8> {
    let mut body = vec![0];
    body.extend_from_slice(&pack_position(support).to_be_bytes());
    write_varint(&mut body, i32::from(TOP_FACE));
    for cursor in [0.5f32, 1.0, 0.5] {
        body.extend_from_slice(&cursor.to_be_bytes());
    }
    body.push(0);
    if protocol >= 768 {
        body.push(0);
    }
    write_varint(&mut body, sequence);
    body
}

fn position_bytes((x, y, z): (f64, f64, f64)) -> Vec<u8> {
    let mut body = Vec::with_capacity(33);
    for value in [x, y, z] {
        body.extend_from_slice(&value.to_be_bytes());
    }
    body
}

fn look_bytes((yaw, pitch): (f32, f32)) -> Vec<u8> {
    let mut body = Vec::with_capacity(8);
    body.extend_from_slice(&yaw.to_be_bytes());
    body.extend_from_slice(&pitch.to_be_bytes());
    body
}

fn timestamp() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placing_gained_a_world_border_flag_in_1_21_2() {
        let old = place_packet(767, (1, 64, -1), 7);
        let new = place_packet(768, (1, 64, -1), 7);
        assert_eq!(old.len() + 1, new.len());
        assert_eq!(old.len(), 1 + 8 + 1 + 12 + 1 + 1);
        assert_eq!(&old[1..9], &pack_position((1, 64, -1)).to_be_bytes());
    }
}
