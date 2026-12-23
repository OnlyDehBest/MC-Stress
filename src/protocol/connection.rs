use std::cell::RefCell;
use std::io::{self, Write};
use std::time::Duration;

use bytes::{Bytes, BytesMut};
use flate2::write::ZlibEncoder;
use flate2::{Compression, Decompress, FlushDecompress};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use super::{invalid, write_varint, PayloadReader};

const MAX_PACKET: usize = 8 * 1024 * 1024;
const WRITE_TIMEOUT: Duration = Duration::from_secs(15);

thread_local! {
    static INFLATER: RefCell<Decompress> = RefCell::new(Decompress::new(true));
    static SCRATCH: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

pub struct Frame {
    data: Bytes,
    inflated_length: usize,
}

impl Frame {
    pub fn raw(&self) -> &[u8] {
        &self.data
    }

    pub fn packet_id(&self) -> io::Result<i32> {
        if self.inflated_length == 0 {
            return PayloadReader::new(&self.data).read_varint();
        }
        let mut head = [0u8; 5];
        let wanted = self.inflated_length.min(head.len());
        INFLATER.with(|inflater| {
            let mut inflater = inflater.borrow_mut();
            inflater.reset(true);
            inflater
                .decompress(&self.data, &mut head[..wanted], FlushDecompress::None)
                .map_err(|_| invalid("corrupt compressed packet"))?;
            PayloadReader::new(&head[..inflater.total_out() as usize]).read_varint()
        })
    }
}

pub fn with_body<T>(frame: &Frame, handler: impl FnOnce(&[u8]) -> io::Result<T>) -> io::Result<T> {
    if frame.inflated_length == 0 {
        let mut reader = PayloadReader::new(&frame.data);
        reader.read_varint()?;
        return handler(reader.rest());
    }
    SCRATCH.with(|scratch| {
        let mut scratch = scratch.borrow_mut();
        scratch.clear();
        scratch.reserve(frame.inflated_length);
        INFLATER.with(|inflater| {
            let mut inflater = inflater.borrow_mut();
            inflater.reset(true);
            inflater
                .decompress_vec(&frame.data, &mut scratch, FlushDecompress::Finish)
                .map_err(|_| invalid("corrupt compressed packet"))
        })?;
        if scratch.len() != frame.inflated_length {
            return Err(invalid("compressed packet length mismatch"));
        }
        let mut reader = PayloadReader::new(&scratch);
        reader.read_varint()?;
        handler(reader.rest())
    })
}

pub struct FrameDecoder {
    pub inbound: BytesMut,
    pub threshold: i32,
}

impl FrameDecoder {
    pub fn new() -> Self {
        FrameDecoder {
            inbound: BytesMut::new(),
            threshold: -1,
        }
    }

    pub fn next_frame(&mut self) -> io::Result<Option<Frame>> {
        let mut length = 0usize;
        let mut header = 0usize;
        loop {
            let Some(&byte) = self.inbound.get(header) else {
                return Ok(None);
            };
            length |= usize::from(byte & 0x7f) << (7 * header);
            header += 1;
            if byte & 0x80 == 0 {
                break;
            }
            if header == 4 {
                return Err(invalid("packet length too long"));
            }
        }
        if length == 0 || length > MAX_PACKET {
            return Err(invalid("bad packet length"));
        }
        if self.inbound.len() < header + length {
            self.inbound.reserve(header + length - self.inbound.len());
            return Ok(None);
        }
        let _ = self.inbound.split_to(header);
        let mut data = self.inbound.split_to(length).freeze();
        let mut inflated_length = 0;
        if self.threshold >= 0 {
            let mut reader = PayloadReader::new(&data);
            inflated_length = usize::try_from(reader.read_varint()?)
                .ok()
                .filter(|value| *value <= MAX_PACKET)
                .ok_or_else(|| invalid("bad uncompressed length"))?;
            data = data.slice(data.len() - reader.remaining()..);
        }
        Ok(Some(Frame {
            data,
            inflated_length,
        }))
    }
}

pub fn encode_packet(out: &mut Vec<u8>, threshold: i32, packet_id: i32, body: &[u8]) {
    let mut id = Vec::with_capacity(5);
    write_varint(&mut id, packet_id);
    let length = id.len() + body.len();
    if threshold < 0 {
        write_varint(out, length as i32);
        out.extend_from_slice(&id);
        out.extend_from_slice(body);
    } else if length < threshold as usize {
        write_varint(out, length as i32 + 1);
        out.push(0);
        out.extend_from_slice(&id);
        out.extend_from_slice(body);
    } else {
        let mut encoder = ZlibEncoder::new(Vec::with_capacity(length), Compression::fast());
        let compressed = encoder
            .write_all(&id)
            .and_then(|()| encoder.write_all(body))
            .and_then(|()| encoder.finish())
            .unwrap_or_default();
        let mut header = Vec::with_capacity(5);
        write_varint(&mut header, length as i32);
        write_varint(out, (header.len() + compressed.len()) as i32);
        out.extend_from_slice(&header);
        out.extend_from_slice(&compressed);
    }
}

pub struct Connection {
    stream: TcpStream,
    decoder: FrameDecoder,
    outbound: Vec<u8>,
}

impl Connection {
    pub fn new(stream: TcpStream) -> Self {
        stream.set_nodelay(true).ok();
        Connection {
            stream,
            decoder: FrameDecoder::new(),
            outbound: Vec::new(),
        }
    }

    pub fn set_threshold(&mut self, threshold: i32) {
        self.decoder.threshold = threshold;
    }

    pub fn next_frame(&mut self) -> io::Result<Option<Frame>> {
        self.decoder.next_frame()
    }

    pub async fn fill(&mut self) -> io::Result<()> {
        self.decoder.inbound.reserve(4096);
        if self.stream.read_buf(&mut self.decoder.inbound).await? == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "server closed the connection",
            ));
        }
        Ok(())
    }

    pub fn send(&mut self, packet_id: i32, body: &[u8]) {
        if packet_id >= 0 {
            encode_packet(&mut self.outbound, self.decoder.threshold, packet_id, body);
        }
    }

    pub async fn flush(&mut self) -> io::Result<()> {
        if self.outbound.is_empty() {
            return Ok(());
        }
        tokio::time::timeout(WRITE_TIMEOUT, self.stream.write_all(&self.outbound))
            .await
            .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "write timed out"))??;
        self.outbound.clear();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roundtrip(threshold: i32, body: &[u8]) {
        let mut wire = Vec::new();
        encode_packet(&mut wire, threshold, 0x2D, body);
        let mut decoder = FrameDecoder::new();
        decoder.threshold = threshold;
        let (last, head) = wire.split_last().unwrap();
        decoder.inbound.extend_from_slice(head);
        assert!(decoder.next_frame().unwrap().is_none());
        decoder.inbound.extend_from_slice(&[*last]);
        let frame = decoder.next_frame().unwrap().unwrap();
        assert_eq!(frame.packet_id().unwrap(), 0x2D);
        with_body(&frame, |decoded| {
            assert_eq!(decoded, body);
            Ok(())
        })
        .unwrap();
        assert!(decoder.inbound.is_empty());
    }

    #[test]
    fn frames_survive_every_compression_mode() {
        let large: Vec<u8> = (0..20_000u32).map(|i| (i % 251) as u8).collect();
        roundtrip(-1, b"hello");
        roundtrip(256, b"hello");
        roundtrip(256, &large);
    }

    #[test]
    fn oversized_length_is_rejected() {
        let mut decoder = FrameDecoder::new();
        decoder.inbound.extend_from_slice(&[0xff, 0xff, 0xff, 0x7f]);
        assert!(decoder.next_frame().is_err());
    }
}
