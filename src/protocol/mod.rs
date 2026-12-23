mod connection;
mod nbt;

use std::io;

pub use connection::{with_body, Connection, Frame};
pub use nbt::{read_text_component, skip_nbt};

pub fn write_varint(buffer: &mut Vec<u8>, value: i32) {
    let mut remaining = value as u32;
    loop {
        let byte = (remaining & 0x7f) as u8;
        remaining >>= 7;
        if remaining == 0 {
            buffer.push(byte);
            return;
        }
        buffer.push(byte | 0x80);
    }
}

pub fn write_string(buffer: &mut Vec<u8>, value: &str) {
    write_varint(buffer, value.len() as i32);
    buffer.extend_from_slice(value.as_bytes());
}

pub fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

pub struct PayloadReader<'a> {
    bytes: &'a [u8],
}

impl<'a> PayloadReader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        PayloadReader { bytes }
    }

    pub fn rest(&self) -> &'a [u8] {
        self.bytes
    }

    pub fn remaining(&self) -> usize {
        self.bytes.len()
    }

    pub fn read_bytes(&mut self, amount: usize) -> io::Result<&'a [u8]> {
        if amount > self.bytes.len() {
            return Err(invalid("packet truncated"));
        }
        let (head, tail) = self.bytes.split_at(amount);
        self.bytes = tail;
        Ok(head)
    }

    pub fn skip(&mut self, amount: usize) -> io::Result<()> {
        self.read_bytes(amount).map(drop)
    }

    fn array<const N: usize>(&mut self) -> io::Result<[u8; N]> {
        let mut out = [0; N];
        out.copy_from_slice(self.read_bytes(N)?);
        Ok(out)
    }

    pub fn read_u8(&mut self) -> io::Result<u8> {
        Ok(self.array::<1>()?[0])
    }

    pub fn read_i16(&mut self) -> io::Result<i16> {
        Ok(i16::from_be_bytes(self.array()?))
    }

    pub fn read_i32(&mut self) -> io::Result<i32> {
        Ok(i32::from_be_bytes(self.array()?))
    }

    pub fn read_i64(&mut self) -> io::Result<i64> {
        Ok(i64::from_be_bytes(self.array()?))
    }

    pub fn read_f32(&mut self) -> io::Result<f32> {
        Ok(f32::from_be_bytes(self.array()?))
    }

    pub fn read_f64(&mut self) -> io::Result<f64> {
        Ok(f64::from_be_bytes(self.array()?))
    }

    pub fn read_varlong(&mut self) -> io::Result<i64> {
        let mut value = 0u64;
        for shift in (0..70).step_by(7) {
            let byte = self.read_u8()?;
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Ok(value as i64);
            }
        }
        Err(invalid("varlong too long"))
    }

    pub fn read_varint(&mut self) -> io::Result<i32> {
        let mut value = 0u32;
        for shift in (0..35).step_by(7) {
            let byte = self.read_u8()?;
            value |= u32::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Ok(value as i32);
            }
        }
        Err(invalid("varint too long"))
    }

    pub fn read_string(&mut self) -> io::Result<&'a str> {
        let length = usize::try_from(self.read_varint()?).map_err(|_| invalid("bad string"))?;
        std::str::from_utf8(self.read_bytes(length)?).map_err(|_| invalid("bad utf-8"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn varint_roundtrip() {
        for value in [0, 1, 127, 128, 255, 2_097_151, i32::MAX, -1] {
            let mut buffer = Vec::new();
            write_varint(&mut buffer, value);
            assert_eq!(PayloadReader::new(&buffer).read_varint().unwrap(), value);
        }
    }

    #[test]
    fn truncated_input_is_an_error() {
        assert!(PayloadReader::new(&[0x80]).read_varint().is_err());
        assert!(PayloadReader::new(&[1, 2]).read_i32().is_err());
    }
}
