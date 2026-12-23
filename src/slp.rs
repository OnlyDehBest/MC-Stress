use std::io;
use std::net::SocketAddr;
use std::time::Duration;

use tokio::net::{TcpStream, ToSocketAddrs};
use tokio::time::Instant;

use crate::protocol::{with_body, write_string, write_varint, Connection, Frame, PayloadReader};

const PING_TIMEOUT: Duration = Duration::from_secs(3);
const PONG_TIMEOUT: Duration = Duration::from_secs(1);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

pub struct ServerStatus {
    pub latency_ms: u64,
    pub online: Option<i64>,
    pub max: Option<i64>,
    pub protocol: Option<i32>,
    pub version_name: Option<String>,
}

pub async fn reachable_address(target: impl ToSocketAddrs) -> io::Result<SocketAddr> {
    tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(target))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "connect timeout"))??
        .peer_addr()
}

pub async fn ping(address: SocketAddr, host: &str, protocol: i32) -> io::Result<ServerStatus> {
    tokio::time::timeout(PING_TIMEOUT, query(address, host, protocol))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "status ping timed out"))?
}

async fn query(address: SocketAddr, host: &str, protocol: i32) -> io::Result<ServerStatus> {
    let mut connection = Connection::new(TcpStream::connect(address).await?);

    let mut handshake = Vec::new();
    write_varint(&mut handshake, protocol);
    write_string(&mut handshake, host);
    handshake.extend_from_slice(&address.port().to_be_bytes());
    write_varint(&mut handshake, 1);
    connection.send(0x00, &handshake);
    connection.send(0x00, &[]);
    let asked = Instant::now();
    connection.flush().await?;

    let frame = next(&mut connection).await?;
    let json = with_body(&frame, |body| {
        PayloadReader::new(body).read_string().map(str::to_owned)
    })?;

    let status_latency = asked.elapsed();
    let before = Instant::now();
    connection.send(0x01, &1234i64.to_be_bytes());
    let pong = tokio::time::timeout(PONG_TIMEOUT, async {
        connection.flush().await?;
        next(&mut connection).await
    })
    .await;
    let latency = match pong {
        Ok(Ok(_)) => before.elapsed(),
        _ => status_latency,
    };
    let latency_ms = latency.as_millis() as u64;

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

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn a_dead_first_address_is_skipped() {
        let dead = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let dead_address = dead.local_addr().unwrap();
        drop(dead);
        let alive = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let alive_address = alive.local_addr().unwrap();
        let found = reachable_address(&[dead_address, alive_address][..])
            .await
            .unwrap();
        assert_eq!(found, alive_address);
    }

    #[tokio::test]
    async fn a_server_that_ignores_the_ping_still_reports_its_version() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut client, _) = listener.accept().await.unwrap();
            client.read_exact(&mut [0; 1]).await.unwrap();
            let json = br#"{"version":{"name":"Fake","protocol":779}}"#;
            let mut packet = vec![json.len() as u8 + 2, 0, json.len() as u8];
            packet.extend_from_slice(json);
            client.write_all(&packet).await.unwrap();
        });
        let status = ping(address, "127.0.0.1", -1).await.unwrap();
        assert_eq!(status.protocol, Some(779));
    }
}
