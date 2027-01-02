//! Clean-room Protocol A signaling & transport establishment (Direct IP, TCP Punch, Relay).

use crate::addr_mangle::decode_mangled_addr;
use crate::framing::ProtocolTcpStream;
use crate::kcp_transport::{KcpSessionGuard, KcpSiblingHandle};
use crate::slnp_transport::{SlnpInputHandle, SlnpSessionGuard};
use crate::kernel::{
    ProtocolConfig, TransportKind, DEFAULT_DIRECT_PORT, DEFAULT_RELAY_PORT, DEFAULT_RENDEZVOUS_PORT,
};
use crate::wire::{
    decode_rendezvous_message, encode_punch_hole_request, encode_request_relay,
    encode_test_nat_request, RendezvousInbound,
};
use rand::RngCore;
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;
use thiserror::Error;
use tokio::net::{lookup_host, TcpSocket, TcpStream};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(6);
const SIGNAL_READ_TIMEOUT: Duration = Duration::from_secs(4);
const PROBE_TIMEOUT: Duration = Duration::from_millis(2500);
const DIRECT_RACE_TIMEOUT: Duration = Duration::from_millis(1800);

/// 443-first Solunar signal port order (defeats enterprise firewalls & fake-SYN proxies via TestNat probe).
const SIGNAL_CANDIDATE_PORTS: [u16; 8] = [443, 8443, 3478, 5349, 21116, 31116, 41116, 8080];
const RELAY_CANDIDATE_PORTS: [u16; 6] = [443, 8443, 3479, 5350, 21117, 31117];

#[derive(Debug, Error)]
pub enum SignalError {
    #[error("failed to connect to {addr}: {detail}")]
    Connect { addr: String, detail: String },
    #[error("rendezvous rejected peer: {0}")]
    PeerRejected(String),
    #[error("rendezvous timed out waiting for peer response")]
    Timeout,
    #[error("relay refused: {0}")]
    RelayRefused(String),
    #[error("framing error: {0}")]
    Framing(#[from] crate::framing::FramingError),
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
}

pub struct EstablishedTransport {
    pub stream: ProtocolTcpStream,
    pub transport: TransportKind,
    pub signed_id_pk: Vec<u8>,
    pub peer_ed25519_pk: Option<[u8; 32]>,
    pub kcp_guard: Option<KcpSessionGuard>,
    pub kcp_sibling: Option<KcpSiblingHandle>,
    pub slnp_guard: Option<SlnpSessionGuard>,
    pub slnp_input: Option<SlnpInputHandle>,
}

fn is_direct_host(target: &str) -> bool {
    if target.parse::<IpAddr>().is_ok() || target.parse::<SocketAddr>().is_ok() {
        return true;
    }
    if target.contains(':') {
        if let Some((host, port)) = target.rsplit_once(':') {
            if port.parse::<u16>().is_ok() && !host.is_empty() {
                return true;
            }
        }
    }
    false
}

fn has_explicit_port(host: &str) -> bool {
    let h = host.trim();
    if h.starts_with('[') {
        h.contains("]:")
    } else {
        h.matches(':').count() == 1
    }
}

fn ensure_port(host: &str, default_port: u16) -> String {
    if has_explicit_port(host) {
        host.to_string()
    } else if host.parse::<std::net::Ipv6Addr>().is_ok() {
        format!("[{host}]:{default_port}")
    } else {
        format!("{host}:{default_port}")
    }
}

fn random_uuid_v4() -> String {
    let mut b = [0u8; 16];
    rand::rngs::OsRng.fill_bytes(&mut b);
    b[6] = (b[6] & 0x0F) | 0x40;
    b[8] = (b[8] & 0x3F) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        b[0], b[1], b[2], b[3],
        b[4], b[5],
        b[6], b[7],
        b[8], b[9],
        b[10], b[11], b[12], b[13], b[14], b[15]
    )
}

async fn connect_tcp_timeout(
    addr_str: &str,
    bind_local: Option<SocketAddr>,
    timeout: Duration,
    verify_first_byte: bool,
) -> Result<ProtocolTcpStream, SignalError> {
    let resolved: Vec<SocketAddr> = tokio::time::timeout(timeout, lookup_host(addr_str))
        .await
        .map_err(|_| SignalError::Connect {
            addr: addr_str.to_string(),
            detail: "DNS lookup timed out".to_string(),
        })?
        .map_err(|e| SignalError::Connect {
            addr: addr_str.to_string(),
            detail: e.to_string(),
        })?
        .collect();

    if resolved.is_empty() {
        return Err(SignalError::Connect {
            addr: addr_str.to_string(),
            detail: "no addresses resolved".to_string(),
        });
    }

    let mut last_err = String::new();
    for remote in resolved {
        let attempt = async {
            let stream = if let Some(local) = bind_local {
                if local.is_ipv4() == remote.is_ipv4() {
                    let sock = if remote.is_ipv4() {
                        TcpSocket::new_v4()?
                    } else {
                        TcpSocket::new_v6()?
                    };
                    #[cfg(unix)]
                    let _ = sock.set_reuseport(true);
                    let _ = sock.set_reuseaddr(true);
                    sock.bind(local)?;
                    sock.connect(remote).await?
                } else {
                    TcpStream::connect(remote).await?
                }
            } else {
                TcpStream::connect(remote).await?
            };

            if verify_first_byte {
                let mut probe = [0u8; 1];
                let n = stream.peek(&mut probe).await?;
                if n == 0 {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::UnexpectedEof,
                        "peer closed before first handshake byte",
                    ));
                }
            }
            ProtocolTcpStream::from_tcp(stream)
        };

        match tokio::time::timeout(timeout, attempt).await {
            Ok(Ok(stream)) => return Ok(stream),
            Ok(Err(e)) => last_err = e.to_string(),
            Err(_) => last_err = "timed out".to_string(),
        }
    }

    Err(SignalError::Connect {
        addr: addr_str.to_string(),
        detail: last_err,
    })
}

/// Probes a single signal endpoint by verifying a real `TestNatResponse` reply.
async fn probe_signal_port(host: &str, port: u16) -> bool {
    let addr = format!("{host}:{port}");
    let Ok(mut stream) = connect_tcp_timeout(&addr, None, PROBE_TIMEOUT, false).await else {
        return false;
    };
    let req = encode_test_nat_request();
    if tokio::time::timeout(PROBE_TIMEOUT, stream.send_frame(&req))
        .await
        .is_err()
    {
        return false;
    }
    matches!(
        recv_next_signal_msg(&mut stream, PROBE_TIMEOUT).await,
        Ok(Some(RendezvousInbound::TestNatResponse))
    )
}

async fn connect_signal_server(server_spec: &str) -> Result<(ProtocolTcpStream, String), SignalError> {
    if has_explicit_port(server_spec) {
        let stream = connect_tcp_timeout(server_spec, None, CONNECT_TIMEOUT, false).await?;
        return Ok((stream, server_spec.to_string()));
    }

    // Probe candidate ports in parallel and pick the highest-priority port that answers TestNat.
    let mut handles = Vec::with_capacity(SIGNAL_CANDIDATE_PORTS.len());
    for port in SIGNAL_CANDIDATE_PORTS {
        let host = server_spec.to_string();
        handles.push(tokio::spawn(async move {
            (port, probe_signal_port(&host, port).await)
        }));
    }

    let mut chosen_port = None;
    for handle in handles {
        if let Ok((port, ok)) = handle.await {
            if ok && chosen_port.is_none() {
                chosen_port = Some(port);
            }
        }
    }

    let port = chosen_port.unwrap_or(DEFAULT_RENDEZVOUS_PORT);
    let endpoint = format!("{server_spec}:{port}");
    let stream = connect_tcp_timeout(&endpoint, None, CONNECT_TIMEOUT, false).await?;
    Ok((stream, endpoint))
}

async fn resolve_relay_endpoint(relay_host: &str) -> String {
    let trimmed = relay_host.trim();
    if has_explicit_port(trimmed) {
        return trimmed.to_string();
    }
    let mut handles = Vec::with_capacity(RELAY_CANDIDATE_PORTS.len());
    for port in RELAY_CANDIDATE_PORTS {
        let host = trimmed.to_string();
        handles.push(tokio::spawn(async move {
            let addr = format!("{host}:{port}");
            let ok = connect_tcp_timeout(&addr, None, Duration::from_millis(1500), false)
                .await
                .is_ok();
            (port, ok)
        }));
    }
    for handle in handles {
        if let Ok((port, true)) = handle.await {
            return format!("{trimmed}:{port}");
        }
    }
    ensure_port(trimmed, DEFAULT_RELAY_PORT)
}

async fn recv_next_signal_msg(
    sock: &mut ProtocolTcpStream,
    timeout: Duration,
) -> Result<Option<RendezvousInbound>, SignalError> {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Ok(None);
        }
        let Some(raw) = sock.recv_frame_timeout(remaining).await? else {
            return Ok(None);
        };
        if raw.is_empty() {
            continue;
        }
        if let Some(msg) = decode_rendezvous_message(&raw) {
            if matches!(msg, RendezvousInbound::KeyExchange) {
                continue;
            }
            return Ok(Some(msg));
        }
    }
}

async fn open_relay_data_stream(
    peer_id: &str,
    uuid: &str,
    relay_server: &str,
    signal_key: &str,
) -> Result<ProtocolTcpStream, SignalError> {
    let addr = resolve_relay_endpoint(relay_server).await;
    let mut conn = connect_tcp_timeout(&addr, None, CONNECT_TIMEOUT, false).await?;
    let req = encode_request_relay(peer_id, uuid, "", false, signal_key);
    conn.send_frame(&req).await?;
    Ok(conn)
}

async fn request_and_open_relay(
    peer_id: &str,
    relay_server: &str,
    signal_endpoint: &str,
    secure: bool,
    signal_key: &str,
) -> Result<ProtocolTcpStream, SignalError> {
    let uuid = random_uuid_v4();
    let mut sig = connect_tcp_timeout(signal_endpoint, None, CONNECT_TIMEOUT, false).await?;
    let req = encode_request_relay(peer_id, &uuid, relay_server, secure, "");
    sig.send_frame(&req).await?;

    if let Some(RendezvousInbound::RelayResponse(rr)) =
        recv_next_signal_msg(&mut sig, SIGNAL_READ_TIMEOUT).await?
    {
        if !rr.refuse_reason.is_empty() {
            return Err(SignalError::RelayRefused(rr.refuse_reason));
        }
    }
    drop(sig);
    open_relay_data_stream(peer_id, &uuid, relay_server, signal_key).await
}

/// Establishes the underlying session TCP stream via Direct IP, Signal v2 (1.0.x), or Legacy Rendezvous (0.6.x).
pub async fn establish_transport(cfg: &ProtocolConfig) -> Result<EstablishedTransport, SignalError> {
    if is_direct_host(&cfg.target) {
        let addr = ensure_port(&cfg.target, DEFAULT_DIRECT_PORT);
        let stream = connect_tcp_timeout(&addr, None, CONNECT_TIMEOUT, false).await?;
        return Ok(EstablishedTransport {
            stream,
            transport: TransportKind::DirectIp,
            signed_id_pk: Vec::new(),
            peer_ed25519_pk: None,
            kcp_guard: None,
            kcp_sibling: None,
            slnp_guard: None,
            slnp_input: None,
        });
    }

    let explicit_v2 = !cfg.signal_server.trim().is_empty()
        && crate::signal_v2::is_signal_v2_endpoint(&cfg.signal_server);
    let default_try_v2 = cfg.signal_server.trim().is_empty()
        || cfg.signal_server.trim() == crate::kernel::DEFAULT_SIGNAL_SERVER;
    let mut v2_err: Option<SignalError> = None;

    if explicit_v2 || default_try_v2 {
        let v2_addr = if explicit_v2 {
            cfg.signal_server.as_str()
        } else {
            ""
        };
        // Never send the legacy 0.6.x hbbs public key (`DEFAULT_SIGNAL_KEY`) as a
        // Signal v2 access secret (`0x0b`); public Signal v2 uses open `0x01` registration.
        let v2_access_key = if cfg.signal_key.trim() == crate::kernel::DEFAULT_SIGNAL_KEY {
            ""
        } else {
            cfg.signal_key.trim()
        };
        match crate::signal_v2::try_establish_signal_v2(
            &cfg.target,
            v2_addr,
            v2_access_key,
            cfg.force_relay,
        )
        .await
        {
            Ok(Some(est)) => return Ok(est),
            Ok(None) => {
                if explicit_v2 {
                    return Err(SignalError::PeerRejected(
                        "Remote desktop is offline on Signal v2".to_string(),
                    ));
                }
            }
            Err(err) => {
                let is_definitive_v2_err = explicit_v2
                    || matches!(
                        &err,
                        SignalError::PeerRejected(_) | SignalError::RelayRefused(_)
                    )
                    || matches!(&err, SignalError::Connect { addr, .. } if addr == &cfg.target);
                if is_definitive_v2_err {
                    return Err(err);
                }
                v2_err = Some(err);
            }
        }
    }

    let legacy_server = if cfg.signal_server.trim().is_empty() {
        crate::kernel::DEFAULT_SIGNAL_SERVER
    } else {
        cfg.signal_server.as_str()
    };
    let (mut sig_sock, signal_endpoint) = match connect_signal_server(legacy_server).await {
        Ok(v) => v,
        Err(legacy_err) => return Err(v2_err.unwrap_or(legacy_err)),
    };
    let local_punch_addr = sig_sock.local_addr();

    let punch_req = encode_punch_hole_request(&cfg.target, &cfg.signal_key, "1.0.1", cfg.force_relay);

    for attempt in 1..=3 {
        sig_sock.send_frame(&punch_req).await?;
        let wait = Duration::from_millis((attempt as u64) * 3000);
        let Some(msg) = recv_next_signal_msg(&mut sig_sock, wait).await? else {
            continue;
        };

        match msg {
            RendezvousInbound::RelayResponse(rr) => {
                if !rr.refuse_reason.is_empty() {
                    return Err(SignalError::RelayRefused(rr.refuse_reason));
                }
                let relay_host = if rr.relay_server.is_empty() {
                    legacy_server.to_string()
                } else {
                    rr.relay_server
                };
                drop(sig_sock);
                let stream =
                    open_relay_data_stream(&cfg.target, &rr.uuid, &relay_host, &cfg.signal_key)
                        .await?;
                return Ok(EstablishedTransport {
                    stream,
                    transport: TransportKind::Relay,
                    signed_id_pk: rr.signed_id_pk,
                    peer_ed25519_pk: None,
                    kcp_guard: None,
                    kcp_sibling: None,
                    slnp_guard: None,
                    slnp_input: None,
                });
            }
            RendezvousInbound::PunchHoleResponse(ph) => {
                if ph.socket_addr.is_empty() {
                    if !ph.other_failure.is_empty() {
                        return Err(SignalError::PeerRejected(ph.other_failure));
                    }
                    let reason = match ph.failure {
                        0 => "ID does not exist",
                        2 => "Remote desktop is offline",
                        3 => "Signal key mismatch",
                        4 => "Signal key overuse",
                        _ => "Unknown rendezvous failure",
                    };
                    return Err(SignalError::PeerRejected(reason.to_string()));
                }

                let peer_addr = decode_mangled_addr(&ph.socket_addr);
                let relay_host = if ph.relay_server.is_empty() {
                    legacy_server.to_string()
                } else {
                    ph.relay_server
                };
                let secure = !ph.signed_id_pk.is_empty();
                drop(sig_sock);

                if !cfg.force_relay {
                    if let Some(target_addr) = peer_addr {
                        if target_addr.port() > 0 {
                            let target_str = target_addr.to_string();
                            if let Ok(direct_stream) = connect_tcp_timeout(
                                &target_str,
                                Some(local_punch_addr),
                                DIRECT_RACE_TIMEOUT,
                                secure,
                            )
                            .await
                            {
                                return Ok(EstablishedTransport {
                                    stream: direct_stream,
                                    transport: TransportKind::DirectTcp,
                                    signed_id_pk: ph.signed_id_pk,
                                    peer_ed25519_pk: None,
                                    kcp_guard: None,
                                    kcp_sibling: None,
                                    slnp_guard: None,
                                    slnp_input: None,
                                });
                            }
                        }
                    }
                }

                let relay_stream = request_and_open_relay(
                    &cfg.target,
                    &relay_host,
                    &signal_endpoint,
                    secure,
                    &cfg.signal_key,
                )
                .await?;
                return Ok(EstablishedTransport {
                    stream: relay_stream,
                    transport: TransportKind::Relay,
                    signed_id_pk: ph.signed_id_pk,
                    peer_ed25519_pk: None,
                    kcp_guard: None,
                    kcp_sibling: None,
                    slnp_guard: None,
                    slnp_input: None,
                });
            }
            _ => {}
        }
    }

    Err(v2_err.unwrap_or(SignalError::Timeout))
}
