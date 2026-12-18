//! Pure-Rust SolunarDesk signaling client (`solunar-signal` 443-first probing).

use std::net::SocketAddr;
use std::time::Duration;

use mobile_wire::{encode_punch_hole_request, SIGNAL_PORT_ORDER};
use tokio::net::{TcpStream, UdpSocket};
use tokio::time::timeout;

#[derive(Clone, Debug)]
pub struct SignalProbeResult {
    pub endpoint: SocketAddr,
    pub rtt_ms: f32,
}

/// Probes candidate ports (443-first) on a `solunar-signal` host and returns
/// the fastest reachable TCP signaling endpoint.
pub async fn probe_signal_tcp(host: &str, per_port_timeout: Duration) -> Option<SignalProbeResult> {
    let trimmed = host.trim();
    if trimmed.is_empty() {
        return None;
    }

    // If caller passed explicit host:port, try it directly first.
    if trimmed.contains(':') {
        let started = std::time::Instant::now();
        if let Ok(Ok(stream)) = timeout(per_port_timeout, TcpStream::connect(trimmed)).await {
            if let Ok(addr) = stream.peer_addr() {
                return Some(SignalProbeResult {
                    endpoint: addr,
                    rtt_ms: started.elapsed().as_secs_f32() * 1000.0,
                });
            }
        }
        return None;
    }

    for &port in SIGNAL_PORT_ORDER {
        let target = format!("{trimmed}:{port}");
        let started = std::time::Instant::now();
        if let Ok(Ok(stream)) = timeout(per_port_timeout, TcpStream::connect(&target)).await {
            if let Ok(addr) = stream.peer_addr() {
                return Some(SignalProbeResult {
                    endpoint: addr,
                    rtt_ms: started.elapsed().as_secs_f32() * 1000.0,
                });
            }
        }
    }
    None
}

/// Sends a single UDP `PunchHoleRequest` datagram to a `solunar-signal` endpoint.
pub async fn send_udp_punch_request(
    signal_addr: SocketAddr,
    peer_id: &str,
    client_version: &str,
    local_udp_port: u16,
    force_relay: bool,
) -> std::io::Result<usize> {
    let socket = UdpSocket::bind("0.0.0.0:0").await?;
    let payload = encode_punch_hole_request(peer_id, client_version, local_udp_port, force_relay);
    socket.send_to(&payload, signal_addr).await
}
