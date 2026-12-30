use std::io;
use std::sync::atomic::Ordering;

use tokio::time::Instant;

use crate::modules::LEADER;
use crate::protocol::{
    read_text_component, with_body, write_string, write_varint, Frame, PayloadReader,
};
use crate::stats::CountGuard;
use crate::world::parse_column;

use super::{Ending, Phase, Session, Teleport};

const LOGIN_DISCONNECT: i32 = 0x00;
const LOGIN_ENCRYPTION: i32 = 0x01;
const LOGIN_SUCCESS: i32 = 0x02;
const LOGIN_COMPRESSION: i32 = 0x03;
const LOGIN_PLUGIN_REQUEST: i32 = 0x04;
const LOGIN_COOKIE_REQUEST: i32 = 0x05;
const LOGIN_PLUGIN_RESPONSE: i32 = 0x02;
const LOGIN_ACKNOWLEDGED: i32 = 0x03;
const LOGIN_COOKIE_RESPONSE: i32 = 0x04;
const COMPRESSION_OPTION: u8 = 0x02;
const ABILITY_FLYING: u8 = 0x02;
const ABILITY_MAY_FLY: u8 = 0x04;
const OPERATOR_STATUS: std::ops::RangeInclusive<u8> = 24..=28;
const GAME_MASTER_STATUS: u8 = 26;
const CHUNKS_PER_TICK: f32 = 25.0;

const TICK_WORK_SAMPLE: i32 = 1;
const TICK_TIME_SAMPLE_TYPE: i32 = 0;

impl Session {
    pub(super) fn receive_login(&mut self, frame: Frame) -> Result<(), Ending> {
        let id = frame.packet_id()?;
        with_body(&frame, |body| {
            let mut reader = PayloadReader::new(body);
            match id {
                LOGIN_COMPRESSION => {
                    let threshold = reader.read_varint()?;
                    if self.config.spec.compresses_after_login_ack() {
                        self.compression_threshold = Some(threshold);
                    } else {
                        self.connection.set_threshold(threshold);
                    }
                }
                LOGIN_PLUGIN_REQUEST => {
                    let mut response = Vec::new();
                    write_varint(&mut response, reader.read_varint()?);
                    response.push(0);
                    self.connection.send(LOGIN_PLUGIN_RESPONSE, &response);
                }
                LOGIN_COOKIE_REQUEST => self.answer_cookie(LOGIN_COOKIE_RESPONSE, &mut reader)?,
                _ => {}
            }
            Ok(())
        })?;
        match id {
            LOGIN_SUCCESS => {
                let options = with_body(&frame, |body| Ok(body.last().copied()))?;
                self.connection.send(LOGIN_ACKNOWLEDGED, &[]);
                if let Some(threshold) = self.compression_threshold.take() {
                    if options.is_some_and(|options| options & COMPRESSION_OPTION != 0) {
                        self.connection.set_threshold(threshold);
                    }
                }
                self.phase = Phase::Configuration;
                self.send_brand();
                self.send_client_information(self.config.spec.cfg_out.client_information);
                Ok(())
            }
            LOGIN_ENCRYPTION => Err(Ending::Failed(
                "server is in online-mode: offline-mode is required".into(),
            )),
            LOGIN_DISCONNECT => with_body(&frame, |body| {
                PayloadReader::new(body).read_string().map(str::to_owned)
            })
            .map_err(Ending::from)
            .and_then(|reason| Err(Ending::Kicked(reason))),
            _ => Ok(()),
        }
    }

    pub(super) fn receive_configuration(&mut self, frame: Frame) -> Result<(), Ending> {
        let spec = self.config.spec;
        let (ids, out) = (&spec.cfg_in, &spec.cfg_out);
        let id = frame.packet_id()?;
        if id == ids.disconnect {
            return Err(Ending::Kicked(self.kick_reason(&frame)?));
        }
        with_body(&frame, |body| {
            let mut reader = PayloadReader::new(body);
            if id == ids.keep_alive {
                self.connection.send(out.keep_alive, body);
            } else if id == ids.ping {
                self.connection.send(out.pong, body);
            } else if id == ids.known_packs {
                self.connection.send(out.known_packs, body);
            } else if id == ids.resource_pack {
                self.accept_resource_pack(out.resource_pack, &mut reader)?;
            } else if id == ids.cookie_request {
                self.answer_cookie(out.cookie_response, &mut reader)?;
            } else if id == ids.code_of_conduct {
                self.connection.send(out.accept_code_of_conduct, &[]);
            } else if id == ids.finish {
                self.connection.send(out.finish, &[]);
                self.phase = Phase::Play;
            }
            Ok(())
        })?;
        Ok(())
    }

    pub(super) fn receive_play(&mut self, frame: Frame) -> Result<(), Ending> {
        let spec = self.config.spec;
        let (ids, out) = (&spec.play_in, &spec.play_out);
        let id = frame.packet_id()?;

        if id == ids.chunk {
            let column = self.swarm.chunk_cache.get_or_parse(frame.raw(), || {
                with_body(&frame, |body| parse_column(spec.protocol, body))
            })?;
            self.world.insert(column);
            self.swarm.stats.chunks.fetch_add(1, Ordering::Relaxed);
            return Ok(());
        }
        if id == ids.disconnect {
            return Err(Ending::Kicked(self.kick_reason(&frame)?));
        }

        let entity_packet = [
            ids.spawn_entity,
            ids.entity_move,
            ids.entity_move_look,
            ids.entity_teleport,
            ids.entity_sync,
            ids.entity_destroy,
        ]
        .contains(&id);
        if entity_packet && !self.config.attack {
            return Ok(());
        }
        let handled = entity_packet
            || [
                ids.keep_alive,
                ids.ping,
                ids.login,
                ids.respawn,
                ids.position,
                ids.health,
                ids.time,
                ids.debug_sample,
                ids.resource_pack,
                ids.cookie_request,
                ids.start_configuration,
                ids.chunk_batch_finished,
                ids.unload_chunk,
                ids.block_change,
                ids.section_blocks,
                ids.abilities,
            ]
            .contains(&id);
        let own_status = id == ids.entity_status && self.id == LEADER;
        if !handled && !own_status {
            return Ok(());
        }

        with_body(&frame, |body| {
            let mut reader = PayloadReader::new(body);
            if id == ids.keep_alive {
                self.connection.send(out.keep_alive, body);
            } else if id == ids.ping {
                self.connection.send(out.pong, body);
            } else if id == ids.login {
                self.player.entity_id = reader.read_i32()?;
                if self.joined_at.replace(Instant::now()).is_none() && self.returning {
                    self.swarm.stats.reconnects.fetch_add(1, Ordering::Relaxed);
                }
                self.connected
                    .get_or_insert_with(|| CountGuard::enter(&self.swarm, |s| &s.connected));
                if self.leave_at.is_none() {
                    self.leave_at = self
                        .config
                        .modules
                        .session_length(self.id)
                        .map(|length| Instant::now() + length);
                }
            } else if id == ids.respawn {
                self.leave_world();
            } else if id == ids.abilities {
                self.apply_abilities(reader.read_u8()?);
            } else if id == ids.entity_status {
                if reader.read_i32()? == self.player.entity_id {
                    self.apply_status(reader.read_u8()?);
                }
            } else if id == ids.position {
                self.synchronize_position(&mut reader)?;
            } else if id == ids.health {
                if reader.read_f32()? <= 0.0 {
                    self.connection.send(out.client_command, &[0]);
                }
            } else if id == ids.time {
                self.last_server_tick = Some(Instant::now());
                self.swarm.stats.tps.report(self.id, reader.read_i64()?);
            } else if id == ids.debug_sample {
                self.record_tick_time(&mut reader)?;
            } else if id == ids.resource_pack {
                self.accept_resource_pack(out.resource_pack, &mut reader)?;
            } else if id == ids.cookie_request {
                self.answer_cookie(out.cookie_response, &mut reader)?;
            } else if id == ids.start_configuration {
                self.connection.send(out.configuration_acknowledged, &[]);
                self.phase = Phase::Configuration;
                self.leave_world();
                self.send_client_information(spec.cfg_out.client_information);
            } else if id == ids.chunk_batch_finished {
                self.connection
                    .send(out.chunk_batch_received, &CHUNKS_PER_TICK.to_be_bytes());
            } else if id == ids.unload_chunk {
                let chunk_z = reader.read_i32()?;
                let chunk_x = reader.read_i32()?;
                self.world.unload(chunk_x, chunk_z);
            } else if id == ids.block_change {
                let (x, y, z) = decode_position(reader.read_i64()?);
                self.world.set_block(x, y, z, reader.read_varint()? as u16);
            } else if id == ids.section_blocks {
                self.apply_section_blocks(&mut reader)?;
            } else if id == ids.spawn_entity {
                self.entities.spawn(body, |kind| spec.is_attackable(kind))?;
            } else if id == ids.entity_move || id == ids.entity_move_look {
                self.entities.relative_move(body, spec.protocol)?;
            } else if id == ids.entity_sync && spec.protocol >= 777 {
                self.entities.path_move(body)?;
            } else if id == ids.entity_teleport || id == ids.entity_sync {
                self.entities.absolute_move(body)?;
            } else if id == ids.entity_destroy {
                self.entities.destroy(body)?;
            }
            Ok(())
        })?;
        Ok(())
    }

    fn leave_world(&mut self) {
        self.world.clear();
        self.entities.clear();
        self.behaviour.reset_path();
        self.dig = None;
        self.player.spawned = false;
        self.player.loaded_sent = false;
        self.player.sprinting = false;
        self.player.input = 0;
        self.player.pending_teleports.clear();
        self.player.flying = false;
        self.player.body.has_seen_terrain = false;
        if std::mem::replace(&mut self.player.grounded, false) {
            self.swarm
                .conductor
                .set_grounded(self.id, false, std::time::Instant::now());
        }
        self.last_server_tick = None;
        self.placed = None;
    }

    fn apply_abilities(&mut self, flags: u8) {
        let may_fly = flags & ABILITY_MAY_FLY != 0;
        if may_fly && self.config.modules.flight {
            self.player.flying = true;
            self.connection
                .send(self.config.spec.play_out.abilities, &[ABILITY_FLYING]);
        } else if !may_fly {
            self.player.flying = false;
        }
    }

    fn apply_status(&mut self, status: u8) {
        if !OPERATOR_STATUS.contains(&status) {
            return;
        }
        let operator = status >= GAME_MASTER_STATUS;
        if self.swarm.conductor.set_operator(operator) && self.config.modules.needs_operator() {
            self.swarm.log(if operator {
                format!("{} is operator: modules active.", self.username)
            } else {
                format!("{} lost operator rights: modules paused.", self.username)
            });
        }
    }

    fn apply_section_blocks(&mut self, reader: &mut PayloadReader) -> io::Result<()> {
        let packed = reader.read_i64()?;
        let section_x = (packed >> 42) as i32;
        let section_z = ((packed << 22) >> 42) as i32;
        let section_y = ((packed << 44) >> 44) as i32;
        for _ in 0..reader.read_varint()? {
            let record = reader.read_varlong()? as u64;
            self.world.set_block(
                section_x * 16 + ((record >> 8) & 0xF) as i32,
                section_y * 16 + (record & 0xF) as i32,
                section_z * 16 + ((record >> 4) & 0xF) as i32,
                (record >> 12) as u16,
            );
        }
        Ok(())
    }

    fn record_tick_time(&mut self, reader: &mut PayloadReader) -> io::Result<()> {
        let count = reader.read_varint()?;
        let mut tick_work = None;
        for index in 0..count {
            let value = reader.read_i64()?;
            if index == TICK_WORK_SAMPLE {
                tick_work = Some(value);
            }
        }
        if reader.read_varint()? == TICK_TIME_SAMPLE_TYPE {
            if let Some(nanos) = tick_work {
                self.swarm.stats.mspt.report(self.id, nanos);
            }
        }
        Ok(())
    }

    fn synchronize_position(&mut self, reader: &mut PayloadReader) -> io::Result<()> {
        let modern = self.config.spec.protocol >= 768;
        let early_id = if modern {
            Some(reader.read_varint()?)
        } else {
            None
        };
        let mut position = [reader.read_f64()?, reader.read_f64()?, reader.read_f64()?];
        if modern {
            reader.skip(24)?;
        }
        let mut yaw = reader.read_f32()?;
        let mut pitch = reader.read_f32()?;
        let flags = if modern {
            reader.read_i32()?
        } else {
            i32::from(reader.read_u8()?)
        };
        let teleport_id = match early_id {
            Some(id) => id,
            None => reader.read_varint()?,
        };

        let player = &mut self.player;
        let current = [player.body.x, player.body.y, player.body.z];
        for (axis, value) in position.iter_mut().enumerate() {
            if flags & (1 << axis) != 0 {
                *value += current[axis];
            }
        }
        if flags & 0x08 != 0 {
            yaw += player.yaw;
        }
        if flags & 0x10 != 0 {
            pitch += player.pitch;
        }

        if player.spawned {
            self.swarm.stats.corrections.fetch_add(1, Ordering::Relaxed);
        } else {
            player.spawned = true;
            player.ticks_since_spawn = 0;
        }
        [player.body.x, player.body.y, player.body.z] = position;
        player.body.velocity_y = 0.0;
        player.body.on_ground = false;
        if std::mem::replace(&mut player.grounded, false) {
            self.swarm
                .conductor
                .set_grounded(self.id, false, std::time::Instant::now());
        }
        player.yaw = yaw;
        player.pitch = pitch;
        self.behaviour.reset_path();

        player.pending_teleports.push(Teleport {
            id: teleport_id,
            position: (position[0], position[1], position[2]),
            look: (yaw, pitch),
        });
        Ok(())
    }

    fn kick_reason(&self, frame: &Frame) -> io::Result<String> {
        let protocol = self.config.spec.protocol;
        with_body(frame, |body| {
            let mut reader = PayloadReader::new(body);
            if protocol >= 765 {
                read_text_component(&mut reader)
            } else {
                reader.read_string().map(str::to_owned)
            }
        })
    }

    fn answer_cookie(&mut self, response_id: i32, reader: &mut PayloadReader) -> io::Result<()> {
        let mut response = Vec::new();
        write_string(&mut response, reader.read_string()?);
        response.push(0);
        self.connection.send(response_id, &response);
        Ok(())
    }

    fn accept_resource_pack(
        &mut self,
        response_id: i32,
        reader: &mut PayloadReader,
    ) -> io::Result<()> {
        let results: &[u8] = if self.config.spec.protocol >= 765 {
            &[3, 4, 0]
        } else {
            &[3, 0]
        };
        let uuid = if self.config.spec.protocol >= 765 {
            reader.read_bytes(16)?
        } else {
            &[]
        };
        for &result in results {
            let mut response = uuid.to_vec();
            response.push(result);
            self.connection.send(response_id, &response);
        }
        Ok(())
    }
}

fn decode_position(value: i64) -> (i32, i32, i32) {
    (
        (value >> 38) as i32,
        ((value << 52) >> 52) as i32,
        ((value << 26) >> 38) as i32,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_positions_keep_their_sign() {
        let packed = ((-5i64 & 0x3FF_FFFF) << 38) | ((-9i64 & 0x3FF_FFFF) << 12) | (-60i64 & 0xFFF);
        assert_eq!(decode_position(packed), (-5, -60, -9));
    }
}
