use std::collections::HashMap;
use std::io;

use crate::protocol::PayloadReader;

#[derive(Default)]
pub struct EntityStore {
    entities: HashMap<i32, [f64; 3]>,
}

impl EntityStore {
    pub fn spawn(&mut self, body: &[u8], wanted: impl Fn(i32) -> bool) -> io::Result<()> {
        let mut reader = PayloadReader::new(body);
        let id = reader.read_varint()?;
        reader.skip(16)?;
        if wanted(reader.read_varint()?) {
            let position = [reader.read_f64()?, reader.read_f64()?, reader.read_f64()?];
            self.entities.insert(id, position);
        }
        Ok(())
    }

    pub fn relative_move(&mut self, body: &[u8], protocol: i32) -> io::Result<()> {
        let mut reader = PayloadReader::new(body);
        let id = reader.read_varint()?;
        let Some(position) = self.entities.get_mut(&id) else {
            return Ok(());
        };
        let steps = if protocol >= 777 {
            reader.read_varint()? >> 1
        } else {
            0
        };
        if protocol >= 778 && steps > 0 {
            reader.read_u8()?;
        }
        for _ in 0..steps.max(1) {
            if steps > 0 {
                reader.read_varint()?;
            }
            for axis in position.iter_mut() {
                *axis += f64::from(reader.read_i16()?) / 4096.0;
            }
        }
        Ok(())
    }

    pub fn absolute_move(&mut self, body: &[u8]) -> io::Result<()> {
        let mut reader = PayloadReader::new(body);
        let id = reader.read_varint()?;
        if let Some(position) = self.entities.get_mut(&id) {
            *position = read_vector(&mut reader)?;
        }
        Ok(())
    }

    pub fn path_move(&mut self, body: &[u8]) -> io::Result<()> {
        let mut reader = PayloadReader::new(body);
        let id = reader.read_varint()?;
        let Some(position) = self.entities.get_mut(&id) else {
            return Ok(());
        };
        if reader.read_varint()? == 0 {
            *position = read_vector(&mut reader)?;
            return Ok(());
        }
        for _ in 0..reader.read_varint()? {
            *position = read_vector(&mut reader)?;
            reader.read_varint()?;
        }
        Ok(())
    }

    pub fn destroy(&mut self, body: &[u8]) -> io::Result<()> {
        let mut reader = PayloadReader::new(body);
        for _ in 0..reader.read_varint()? {
            self.entities.remove(&reader.read_varint()?);
        }
        Ok(())
    }

    pub fn clear(&mut self) {
        self.entities.clear();
    }

    pub fn nearest(&self, from: [f64; 3], range: f64) -> Option<(i32, [f64; 3])> {
        let distance =
            |p: &[f64; 3]| -> f64 { p.iter().zip(from).map(|(a, b)| (a - b) * (a - b)).sum() };
        self.entities
            .iter()
            .filter(|(_, position)| distance(position) <= range * range)
            .min_by(|a, b| distance(a.1).total_cmp(&distance(b.1)))
            .map(|(id, position)| (*id, *position))
    }
}

fn read_vector(reader: &mut PayloadReader) -> io::Result<[f64; 3]> {
    Ok([reader.read_f64()?, reader.read_f64()?, reader.read_f64()?])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::write_varint;

    fn spawn_body(id: i32, kind: i32, x: f64) -> Vec<u8> {
        let mut body = Vec::new();
        write_varint(&mut body, id);
        body.extend_from_slice(&[0; 16]);
        write_varint(&mut body, kind);
        for value in [x, 64.0, 0.0] {
            body.extend_from_slice(&value.to_be_bytes());
        }
        body
    }

    #[test]
    fn only_wanted_types_are_tracked_and_follow_moves() {
        let mut store = EntityStore::default();
        store
            .spawn(&spawn_body(1, 5, 1.0), |kind| kind == 9)
            .unwrap();
        store
            .spawn(&spawn_body(2, 9, 2.0), |kind| kind == 9)
            .unwrap();
        let mut movement = vec![2];
        for delta in [4096i16, 0, 0] {
            movement.extend_from_slice(&delta.to_be_bytes());
        }
        store.relative_move(&movement, 776).unwrap();
        assert_eq!(
            store.nearest([0.0, 64.0, 0.0], 5.0),
            Some((2, [3.0, 64.0, 0.0]))
        );
        store.destroy(&[1, 2]).unwrap();
        assert!(store.nearest([0.0, 64.0, 0.0], 5.0).is_none());
    }

    #[test]
    fn stepped_moves_accumulate_every_step() {
        let mut store = EntityStore::default();
        store.spawn(&spawn_body(2, 9, 0.0), |_| true).unwrap();
        let mut step = vec![1];
        for delta in [4096i16, 0, 0] {
            step.extend_from_slice(&delta.to_be_bytes());
        }
        let movement = [vec![2, 2 << 1], step.repeat(2)].concat();
        store.relative_move(&movement, 777).unwrap();
        let movement = [vec![2, 2 << 1, 0], step.repeat(2)].concat();
        store.relative_move(&movement, 778).unwrap();
        assert_eq!(
            store.nearest([0.0, 64.0, 0.0], 5.0),
            Some((2, [4.0, 64.0, 0.0]))
        );
    }
}
