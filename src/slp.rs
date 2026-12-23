use std::io;
use std::time::Duration;

use tokio::net::TcpStream;
use tokio::time::Instant;

use crate::protocol::{with_body, write_string, write_varint, Connection, Frame, PayloadReader};
use crate::versions;

const PING_TIMEOUT: Duration = Duration::from_secs(3);

pub struct ServerStatus {
    pub latency_ms: u64,
    pub online: Option<i64>,
    pub max: Option<i64>,
    pub protocol: Option<i32>,
    pub version_name: Option<String>,
}

pub async fn ping(host: &str, port: u16) -> io::Result<ServerStatus> {
    tokio::time::timeout(PING_TIMEOUT, query(host, port))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "status ping timed out"))?
}

async fn query(host: &str, port: u16) -> io::Result<ServerStatus> {
    let mut connection = Connection::new(TcpStream::connect((host, port)).await?);

    let mut handshake = Vec::new();
    write_varint(&mut handshake, versions::PING_PROTOCOL);
    write_string(&mut handshake, host);
    handshake.extend_from_slice(&port.to_be_bytes());
    write_varint(&mut handshake, 1);
    connection.send(0x00, &handshake);
    connection.send(0x00, &[]);
    connection.flush().await?;

    let frame = next(&mut connection).await?;
    let json = with_body(&frame, |body| {
        PayloadReader::new(body).read_string().map(str::to_owned)
    })?;

    let before = Instant::now();
    connection.send(0x01, &1234i64.to_be_bytes());
    connection.flush().await?;
    next(&mut connection).await?;
    let latency_ms = before.elapsed().as_millis() as u64;

    let value: serde_json::Value = serde_json::from_str(&json)?;
    let number = |path: &str| value.pointer(path).and_then(serde_json::Value::as_i64);
    Ok(ServerStatus {
        latency_ms,
        online: number("/players/online"),
        max: number("/players/max"),
        protocol: number("/version/protocol").map(|protocol| protocol as i32),
        version_name: value
            .pointer("/version/name")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned),
    })
}

async fn next(connection: &mut Connection) -> io::Result<Frame> {
    loop {
        if let Some(frame) = connection.next_frame()? {
            return Ok(frame);
        }
        connection.fill().await?;
    }
}
