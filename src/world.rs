use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::io;
use std::sync::{Arc, Mutex, OnceLock, Weak};

use crate::protocol::{invalid, skip_nbt, PayloadReader};
use crate::versions::{ProtocolSpec, SPECS};

const HAZARD: u8 = 0x80;
const LIQUID: u8 = 0x40;
const CELLS: usize = 4096;
const PRUNE_AT: usize = 4096;

pub struct BlockTable {
    states: Vec<u8>,
}

impl BlockTable {
    pub fn for_spec(spec: &'static ProtocolSpec) -> &'static BlockTable {
        static TABLES: OnceLock<Vec<OnceLock<BlockTable>>> = OnceLock::new();
        let tables = TABLES.get_or_init(|| SPECS.iter().map(|_| OnceLock::new()).collect());
        let index = SPECS
            .iter()
            .position(|known| known.protocol == spec.protocol)
            .unwrap_or(0);
        tables[index].get_or_init(|| BlockTable::build(spec.blocks))
    }

    fn build(ranges: &[(u16, u16, u8)]) -> BlockTable {
        let size = ranges.last().map_or(0, |range| range.1 as usize + 1);
        let mut states = vec![0u8; size];
        for &(low, high, value) in ranges {
            states[low as usize..=high as usize].fill(value);
        }
        BlockTable { states }
    }

    fn get(&self, state: u16) -> u8 {
        self.states.get(state as usize).copied().unwrap_or(0)
    }
}

#[derive(Clone)]
enum Section {
    Uniform(u16),
    Packed {
        bits: u8,
        palette: Option<Box<[u16]>>,
        data: Box<[u64]>,
    },
    Dense(Box<[u16]>),
}

impl Section {
    fn get(&self, index: usize) -> u16 {
        match self {
            Section::Uniform(state) => *state,
            Section::Dense(states) => states[index],
            Section::Packed {
                bits,
                palette,
                data,
            } => {
                let bits = *bits as usize;
                let per_long = 64 / bits;
                let word = data.get(index / per_long).copied().unwrap_or(0);
                let raw = (word >> ((index % per_long) * bits)) & ((1u64 << bits) - 1);
                match palette {
                    Some(table) => table.get(raw as usize).copied().unwrap_or(0),
                    None => raw as u16,
                }
            }
        }
    }

    fn set(&mut self, index: usize, state: u16) {
        if let Section::Dense(states) = self {
            states[index] = state;
        } else if self.get(index) != state {
            let mut states: Box<[u16]> = (0..CELLS).map(|cell| self.get(cell)).collect();
            states[index] = state;
            *self = Section::Dense(states);
        }
    }
}

#[derive(Clone)]
pub struct Column {
    x: i32,
    z: i32,
    min_y: i32,
    sections: Vec<Arc<Section>>,
}

#[derive(Default)]
pub struct ChunkCache {
    entries: Mutex<HashMap<(u64, usize), Weak<Column>>>,
}

impl ChunkCache {
    pub fn get_or_parse(
        &self,
        raw: &[u8],
        parse: impl FnOnce() -> io::Result<Column>,
    ) -> io::Result<Arc<Column>> {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        raw.hash(&mut hasher);
        let key = (hasher.finish(), raw.len());
        let cached = self.lock().get(&key).and_then(Weak::upgrade);
        if let Some(column) = cached {
            return Ok(column);
        }
        let column = Arc::new(parse()?);
        let mut entries = self.lock();
        if entries.len() >= PRUNE_AT && entries.len().is_power_of_two() {
            entries.retain(|_, weak| weak.strong_count() > 0);
        }
        entries.insert(key, Arc::downgrade(&column));
        Ok(column)
    }

    pub fn clear(&self) {
        self.lock().clear();
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<(u64, usize), Weak<Column>>> {
        self.entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

pub fn parse_column(protocol: i32, body: &[u8]) -> io::Result<Column> {
    let mut reader = PayloadReader::new(body);
    let x = reader.read_i32()?;
    let z = reader.read_i32()?;
    if protocol >= 770 {
        for _ in 0..reader.read_varint()? {
            reader.read_varint()?;
            let longs = usize::try_from(reader.read_varint()?).map_err(|_| invalid("heightmap"))?;
            reader.skip(longs.saturating_mul(8))?;
        }
    } else {
        skip_nbt(&mut reader)?;
    }
    let length = usize::try_from(reader.read_varint()?).map_err(|_| invalid("chunk size"))?;
    let mut data = PayloadReader::new(reader.read_bytes(length)?);
    let mut sections = Vec::with_capacity(24);
    while data.remaining() >= 6 {
        data.read_i16()?;
        if protocol >= 775 {
            data.read_i16()?;
        }
        let blocks = read_container(&mut data, protocol, CELLS, 4, 8)?;
        if protocol >= 778 {
            read_container(&mut data, protocol, CELLS, 1, 8)?;
        } else {
            read_container(&mut data, protocol, 64, 1, 3)?;
        }
        sections.push(Arc::new(blocks));
    }
    if sections.is_empty() {
        return Err(invalid("chunk without sections"));
    }
    let min_y = if sections.len() == 16 { 0 } else { -64 };
    Ok(Column {
        x,
        z,
        min_y,
        sections,
    })
}

fn read_container(
    reader: &mut PayloadReader,
    protocol: i32,
    capacity: usize,
    min_indirect: u8,
    max_indirect: u8,
) -> io::Result<Section> {
    let bits = reader.read_u8()?;
    if bits == 0 {
        let state = reader.read_varint()? as u16;
        if protocol < 770 {
            reader.read_varint()?;
        }
        return Ok(Section::Uniform(state));
    }
    if bits > 16 {
        return Err(invalid("bits per entry"));
    }
    let palette = if bits <= max_indirect {
        let count = usize::try_from(reader.read_varint()?)
            .ok()
            .filter(|count| *count <= capacity)
            .ok_or_else(|| invalid("palette size"))?;
        let mut table = Vec::with_capacity(count);
        for _ in 0..count {
            table.push(reader.read_varint()? as u16);
        }
        Some(table.into_boxed_slice())
    } else {
        None
    };
    let bits = if bits <= max_indirect {
        bits.max(min_indirect)
    } else {
        bits
    };
    let longs = if protocol < 770 {
        usize::try_from(reader.read_varint()?).map_err(|_| invalid("data length"))?
    } else {
        capacity.div_ceil(64 / bits as usize)
    };
    let raw = reader.read_bytes(longs.saturating_mul(8))?;
    let data = raw
        .chunks_exact(8)
        .map(|chunk| {
            let mut word = [0u8; 8];
            word.copy_from_slice(chunk);
            u64::from_be_bytes(word)
        })
        .collect();
    Ok(Section::Packed {
        bits,
        palette,
        data,
    })
}

pub struct World {
    chunks: HashMap<(i32, i32), Arc<Column>>,
    table: &'static BlockTable,
}

impl World {
    pub fn new(table: &'static BlockTable) -> World {
        World {
            chunks: HashMap::new(),
            table,
        }
    }

    pub fn insert(&mut self, column: Arc<Column>) {
        self.chunks.insert((column.x, column.z), column);
    }

    pub fn unload(&mut self, chunk_x: i32, chunk_z: i32) {
        self.chunks.remove(&(chunk_x, chunk_z));
    }

    pub fn clear(&mut self) {
        self.chunks.clear();
    }

    pub fn min_y(&self) -> i32 {
        self.chunks
            .values()
            .next()
            .map_or(-64, |column| column.min_y)
    }

    pub fn is_loaded(&self, x: i32, z: i32) -> bool {
        self.chunks.contains_key(&(x >> 4, z >> 4))
    }

    fn block(&self, x: i32, y: i32, z: i32) -> u8 {
        let Some(column) = self.chunks.get(&(x >> 4, z >> 4)) else {
            return 0;
        };
        let Ok(section) = usize::try_from((y - column.min_y) >> 4) else {
            return 0;
        };
        column.sections.get(section).map_or(0, |section| {
            let index = ((y & 15) << 8 | (z & 15) << 4 | (x & 15)) as usize;
            self.table.get(section.get(index))
        })
    }

    pub fn height(&self, x: i32, y: i32, z: i32) -> f64 {
        f64::from(self.block(x, y, z) & !(HAZARD | LIQUID)) / 16.0
    }

    pub fn is_hazard(&self, x: i32, y: i32, z: i32) -> bool {
        self.block(x, y, z) & HAZARD != 0
    }

    pub fn is_liquid(&self, x: i32, y: i32, z: i32) -> bool {
        self.block(x, y, z) & LIQUID != 0
    }

    pub fn set_block(&mut self, x: i32, y: i32, z: i32, state: u16) {
        let Some(column) = self.chunks.get_mut(&(x >> 4, z >> 4)) else {
            return;
        };
        let Ok(section) = usize::try_from((y - column.min_y) >> 4) else {
            return;
        };
        if section >= column.sections.len() {
            return;
        }
        let index = ((y & 15) << 8 | (z & 15) << 4 | (x & 15)) as usize;
        if column.sections[section].get(index) == state {
            return;
        }
        let column = Arc::make_mut(column);
        Arc::make_mut(&mut column.sections[section]).set(index, state);
    }

    #[cfg(test)]
    pub fn flat(floor_y: i32, radius: i32) -> World {
        let table = BlockTable::for_spec(crate::versions::newest());
        let mut world = World::new(table);
        for x in -radius..=radius {
            for z in -radius..=radius {
                let sections = (0..24).map(|_| Arc::new(Section::Uniform(0))).collect();
                world.insert(Arc::new(Column {
                    x,
                    z,
                    min_y: -64,
                    sections,
                }));
            }
        }
        for x in -radius * 16..(radius + 1) * 16 {
            for z in -radius * 16..(radius + 1) * 16 {
                world.set_block(x, floor_y, z, 1);
            }
        }
        world
    }

    #[cfg(test)]
    pub fn flood(&mut self, from: (i32, i32, i32), to: (i32, i32, i32)) {
        let water = crate::versions::newest()
            .blocks
            .iter()
            .find(|range| range.2 & LIQUID != 0)
            .map(|range| range.0)
            .expect("water state");
        for x in from.0..=to.0 {
            for y in from.1..=to.1 {
                for z in from.2..=to.2 {
                    self.set_block(x, y, z, water);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn per_block_biomes_are_consumed_since_26_4() {
        let mut data = Vec::new();
        for state in [5u8, 9] {
            data.extend_from_slice(&[0, 1, 0, 0, 0, state, 1, 2, 0, 1]);
            data.extend_from_slice(&[0; 64 * 8]);
        }
        let mut body = vec![0; 8];
        body.push(0);
        crate::protocol::write_varint(&mut body, data.len() as i32);
        body.extend_from_slice(&data);
        let column = parse_column(779, &body).unwrap();
        let states: Vec<u16> = column
            .sections
            .iter()
            .map(|section| section.get(0))
            .collect();
        assert_eq!(states, [5, 9]);
    }
    use crate::protocol::write_varint;

    fn chunk_body(protocol: i32) -> Vec<u8> {
        let mut sections = Vec::new();
        for index in 0..24 {
            sections.extend_from_slice(&0i16.to_be_bytes());
            if protocol >= 775 {
                sections.extend_from_slice(&0i16.to_be_bytes());
            }
            if index == 0 {
                sections.push(4);
                write_varint(&mut sections, 2);
                write_varint(&mut sections, 0);
                write_varint(&mut sections, 1);
                if protocol < 770 {
                    write_varint(&mut sections, 256);
                }
                for _ in 0..256 {
                    sections.extend_from_slice(&0x1111_1111_1111_1111u64.to_be_bytes());
                }
            } else {
                sections.push(0);
                write_varint(&mut sections, 0);
                if protocol < 770 {
                    write_varint(&mut sections, 0);
                }
            }
            sections.push(0);
            write_varint(&mut sections, 0);
            if protocol < 770 {
                write_varint(&mut sections, 0);
            }
        }
        let mut body = Vec::new();
        body.extend_from_slice(&0i32.to_be_bytes());
        body.extend_from_slice(&0i32.to_be_bytes());
        if protocol >= 770 {
            write_varint(&mut body, 0);
        } else {
            body.extend_from_slice(&[10, 0]);
        }
        write_varint(&mut body, sections.len() as i32);
        body.extend_from_slice(&sections);
        body.push(0);
        body
    }

    #[test]
    fn parses_every_chunk_layout() {
        for protocol in [767, 774, 775] {
            let column = parse_column(protocol, &chunk_body(protocol)).unwrap();
            assert_eq!(column.sections.len(), 24, "protocol {protocol}");
            let mut world = World::new(BlockTable::for_spec(crate::versions::newest()));
            world.insert(Arc::new(column));
            assert_eq!(world.height(3, -64, 5), 1.0, "protocol {protocol}");
            assert_eq!(world.height(3, 0, 5), 0.0, "protocol {protocol}");
        }
    }

    #[test]
    fn identical_chunks_are_parsed_once() {
        let cache = ChunkCache::default();
        let body = chunk_body(775);
        let first = cache
            .get_or_parse(&body, || parse_column(775, &body))
            .unwrap();
        let second = cache
            .get_or_parse(&body, || panic!("parsed twice"))
            .unwrap();
        assert!(Arc::ptr_eq(&first, &second));
    }

    #[test]
    fn block_change_does_not_leak_into_other_bots() {
        let mut mine = World::flat(63, 1);
        let mut theirs = World::new(BlockTable::for_spec(crate::versions::newest()));
        theirs.insert(mine.chunks[&(0, 0)].clone());
        mine.set_block(1, 63, 1, 0);
        assert_eq!(mine.height(1, 63, 1), 0.0);
        assert_eq!(theirs.height(1, 63, 1), 1.0);
    }
}
