use std::time::{SystemTime, UNIX_EPOCH};

use crate::behaviour::Intent;
use crate::protocol::{write_string, write_varint};
use crate::stats::CountGuard;

use super::{Dig, Session};

const EYE_HEIGHT: f64 = 1.62;
const ATTACK_RANGE: f64 = 3.0;
const DIG_STOP_TICKS: u32 = 30;
const SUBSCRIBE_EVERY_TICKS: u32 = 100;
const DIG_GIVE_UP_TICKS: u32 = 200;
const MAX_CHAT: usize = 256;
const LOADED_FALLBACK_TICKS: u32 = 60;
const SETTLE_TICKS: u32 = 3;
const TOP_FACE: u8 = 1;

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
        self.act();
        self.send_movement();

        self.connection
            .send(self.config.spec.play_out.tick_end, &[]);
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
        self.action_countdown = self.action_countdown.saturating_sub(1);
        if self.action_countdown > 0 {
            return;
        }
        self.action_countdown = self.action_ticks;

        if self.config.swing {
            self.swing();
        }
        if let Some(command) = self.config.command.clone() {
            self.send_command(&command);
        }
        if let Some(message) = self.config.chat_message.clone() {
            self.send_chat(&message);
        }
        if self.config.attack {
            self.attack_nearest();
        }
        if self.config.mine && self.dig.is_none() {
            self.start_digging();
        }
        if self.config.interact {
            self.use_item();
        }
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
        let Some((target, face)) = target else {
            return;
        };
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

    fn send_dig(&mut self, status: u8, (x, y, z): (i32, i32, i32), face: u8) {
        self.sequence += 1;
        let packed = ((i64::from(x) & 0x3FF_FFFF) << 38)
            | ((i64::from(z) & 0x3FF_FFFF) << 12)
            | (i64::from(y) & 0xFFF);
        let mut body = vec![status];
        body.extend_from_slice(&packed.to_be_bytes());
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
