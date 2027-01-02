//! Clean-room MPL-2.0 RFC 5389 STUN client & concurrent IPv4/IPv6 UDP hole puncher
//! interoperable with SolunarDesk 1.0.0 (`RDP?` / `RDP!` 12-byte punch wire format).

use rand::RngCore;
use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::{lookup_host, UdpSocket};
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tokio::time::{timeout, Instant};

const STUN_MAGIC_COOKIE: u32 = 0x2112_A442;
const STUN_BINDING_REQUEST: u16 = 0x0001;
const STUN_BINDING_RESPONSE: u16 = 0x0101;
const ATTR_MAPPED_ADDRESS: u16 = 0x0001;
const ATTR_XOR_MAPPED_ADDRESS: u16 = 0x0020;

const PUNCH_PROBE: [u8; 4] = *b"RDP?";
const PUNCH_ACK: [u8; 4] = *b"RDP!";
const PUNCH_PACKET_LEN: usize = 12;
const PUNCH_MTU_PROBE: [u8; 4] = *b"RDM?";
const PUNCH_MTU_ACK: [u8; 4] = *b"RDM!";
const PUNCH_MTU_PACKET_LEN: usize = 1200;

const STUN_PROBE_TIMEOUT: Duration = Duration::from_millis(1200);
const STUN_MULTI_DRAIN: Duration = Duration::from_millis(250);
const STUN_RETRANSMIT_INTERVAL: Duration = Duration::from_millis(350);
const STUN_MAX_RETRANSMITS: usize = 2;
const LAN_HEAD_START: Duration = Duration::from_millis(400);
const PHASE1_EXACT_DURATION: Duration = Duration::from_millis(350);
const MTU_VERIFY_FALLBACK_WINDOW: Duration = Duration::from_millis(1200);

const STUN_EXTRA_SAMPLE_SOCKETS: usize = 7;
const HARD_NAT_EXTRA_SOCKETS: usize = 24;

const PUBLIC_DNS_SERVERS: &[&str] = &["223.5.5.5:53", "1.1.1.1:53", "8.8.8.8:53"];

pub const DEFAULT_STUN_SERVERS: &[&str] = &[
    "stun.cloudflare.com:3478",
    "stun.miwifi.com:3478",
    "stun.qq.com:3478",
    "stun.l.google.com:19302",
    "stun.nextcloud.com:443",
];

pub const DEFAULT_STUN_FALLBACK_IPS: &[&str] = &[
    "162.159.207.0:3478",
    "74.125.250.129:19302",
    "46.225.95.169:443",
    "111.206.174.2:3478",
    "43.139.18.234:3478",
];

#[derive(Debug)]
pub struct PreparedUdpPunch {
    pub primary: Arc<UdpSocket>,
    pub extras: Vec<Arc<UdpSocket>>,
    pub candidates_v4: Vec<SocketAddr>,
    pub primary_v6: Option<Arc<UdpSocket>>,
    pub candidates_v6: Vec<SocketAddr>,
    pub port_symmetric: bool,
    pub egress_varies: bool,
}

impl PreparedUdpPunch {
    pub fn all_candidates(&self) -> Vec<SocketAddr> {
        let mut out = Vec::with_capacity(self.candidates_v4.len() + self.candidates_v6.len());
        for &a in &self.candidates_v4 {
            push_unique_addr(&mut out, a);
        }
        for &a in &self.candidates_v6 {
            push_unique_addr(&mut out, a);
        }
        out
    }
}

#[derive(Debug)]
pub struct UdpPunchWin {
    pub socket: Arc<UdpSocket>,
    pub peer: SocketAddr,
    pub is_lan: bool,
    pub is_ipv6: bool,
}

pub fn normalize_ip(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(ip),
        IpAddr::V4(_) => ip,
    }
}

pub fn normalize_socket_addr(addr: SocketAddr) -> SocketAddr {
    SocketAddr::new(normalize_ip(addr.ip()), addr.port())
}

pub fn is_fake_tun_ip(ip: IpAddr) -> bool {
    match normalize_ip(ip) {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            o[0] == 198 && (o[1] == 18 || o[1] == 19)
        }
        IpAddr::V6(_) => false,
    }
}

pub fn is_lan_ip(ip: IpAddr) -> bool {
    match normalize_ip(ip) {
        IpAddr::V4(v4) => {
            !v4.is_unspecified()
                && !v4.is_loopback()
                && !v4.is_broadcast()
                && !v4.is_multicast()
                && (v4.is_private() || v4.is_link_local())
        }
        IpAddr::V6(v6) => (v6.segments()[0] & 0xfe00) == 0xfc00,
    }
}

pub fn is_global_unicast_ipv6(ip: Ipv6Addr) -> bool {
    let segs = ip.segments();
    if ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_multicast()
        || ip.to_ipv4_mapped().is_some()
    {
        return false;
    }
    if (segs[0] & 0xffc0) == 0xfe80 || (segs[0] & 0xfe00) == 0xfc00 {
        return false;
    }
    if (segs[0] & 0xe000) != 0x2000 {
        return false;
    }
    if segs[0] == 0x2001 && (segs[1] == 0x0db8 || segs[1] == 0x0000) {
        return false;
    }
    if segs[0] == 0x2002 {
        return false;
    }
    true
}

fn push_unique_addr(out: &mut Vec<SocketAddr>, addr: SocketAddr) {
    let addr = normalize_socket_addr(addr);
    if addr.port() == 0 || addr.ip().is_unspecified() || is_fake_tun_ip(addr.ip()) {
        return;
    }
    if !out.contains(&addr) {
        out.push(addr);
    }
}

pub fn encode_stun_binding_request(tx_id: [u8; 12]) -> [u8; 20] {
    let mut pkt = [0u8; 20];
    pkt[0..2].copy_from_slice(&STUN_BINDING_REQUEST.to_be_bytes());
    pkt[2..4].copy_from_slice(&0u16.to_be_bytes());
    pkt[4..8].copy_from_slice(&STUN_MAGIC_COOKIE.to_be_bytes());
    pkt[8..20].copy_from_slice(&tx_id);
    pkt
}

pub fn decode_stun_binding_response(raw: &[u8], expected_tx_id: &[u8; 12]) -> Option<SocketAddr> {
    if raw.len() < 20 {
        return None;
    }
    let msg_type = u16::from_be_bytes([raw[0], raw[1]]);
    let msg_len = u16::from_be_bytes([raw[2], raw[3]]) as usize;
    let cookie = u32::from_be_bytes([raw[4], raw[5], raw[6], raw[7]]);
    if msg_type != STUN_BINDING_RESPONSE || cookie != STUN_MAGIC_COOKIE {
        return None;
    }
    if &raw[8..20] != expected_tx_id || raw.len() < 20 + msg_len {
        return None;
    }

    let mut fallback = None;
    let mut off = 20;
    let end = 20 + msg_len;
    while off + 4 <= end {
        let attr_type = u16::from_be_bytes([raw[off], raw[off + 1]]);
        let attr_len = u16::from_be_bytes([raw[off + 2], raw[off + 3]]) as usize;
        off += 4;
        if off + attr_len > end {
            break;
        }
        let val = &raw[off..off + attr_len];
        match attr_type {
            ATTR_XOR_MAPPED_ADDRESS => {
                if let Some(addr) = parse_stun_addr_attr(val, true, expected_tx_id) {
                    return Some(addr);
                }
            }
            ATTR_MAPPED_ADDRESS => {
                if fallback.is_none() {
                    fallback = parse_stun_addr_attr(val, false, expected_tx_id);
                }
            }
            _ => {}
        }
        off += (attr_len + 3) & !3;
    }
    fallback
}

fn parse_stun_addr_attr(val: &[u8], xor: bool, tx_id: &[u8; 12]) -> Option<SocketAddr> {
    if val.len() < 8 {
        return None;
    }
    let family = val[1];
    let raw_port = u16::from_be_bytes([val[2], val[3]]);
    let port = if xor {
        raw_port ^ (STUN_MAGIC_COOKIE >> 16) as u16
    } else {
        raw_port
    };
    match family {
        0x01 => {
            let mut octets = [val[4], val[5], val[6], val[7]];
            if xor {
                let cookie = STUN_MAGIC_COOKIE.to_be_bytes();
                for i in 0..4 {
                    octets[i] ^= cookie[i];
                }
            }
            Some(SocketAddr::new(IpAddr::V4(Ipv4Addr::from(octets)), port))
        }
        0x02 if val.len() >= 20 => {
            let mut octets = [0u8; 16];
            octets.copy_from_slice(&val[4..20]);
            if xor {
                let mut mask = [0u8; 16];
                mask[0..4].copy_from_slice(&STUN_MAGIC_COOKIE.to_be_bytes());
                mask[4..16].copy_from_slice(tx_id);
                for i in 0..16 {
                    octets[i] ^= mask[i];
                }
            }
            Some(SocketAddr::new(IpAddr::V6(Ipv6Addr::from(octets)), port))
        }
        _ => None,
    }
}

pub fn encode_punch_packet(tag: &[u8; 4], tid: u64) -> [u8; PUNCH_PACKET_LEN] {
    let mut pkt = [0u8; PUNCH_PACKET_LEN];
    pkt[..4].copy_from_slice(tag);
    pkt[4..].copy_from_slice(&tid.to_le_bytes());
    pkt
}

pub fn decode_punch_tid(packet: &[u8], tag: &[u8; 4]) -> Option<u64> {
    if packet.len() != PUNCH_PACKET_LEN || packet[..4] != tag[..] {
        return None;
    }
    packet[4..].try_into().ok().map(u64::from_le_bytes)
}

pub fn encode_mtu_punch_packet(tag: &[u8; 4], tid: u64) -> [u8; PUNCH_MTU_PACKET_LEN] {
    let mut pkt = [0u8; PUNCH_MTU_PACKET_LEN];
    pkt[..4].copy_from_slice(tag);
    pkt[4..12].copy_from_slice(&tid.to_le_bytes());
    pkt
}

pub fn decode_mtu_punch_tid(packet: &[u8], tag: &[u8; 4]) -> Option<u64> {
    if packet.len() != PUNCH_MTU_PACKET_LEN || packet[..4] != tag[..] {
        return None;
    }
    packet[4..12].try_into().ok().map(u64::from_le_bytes)
}

fn discover_outbound_lan_v4() -> Option<Ipv4Addr> {
    for target in ["223.5.5.5:53", "1.1.1.1:80", "8.8.8.8:53"] {
        if let Ok(sock) = std::net::UdpSocket::bind("0.0.0.0:0") {
            if sock.connect(target).is_ok() {
                if let Ok(SocketAddr::V4(addr)) = sock.local_addr() {
                    let ip = *addr.ip();
                    if !ip.is_unspecified()
                        && !ip.is_loopback()
                        && !is_fake_tun_ip(IpAddr::V4(ip))
                    {
                        return Some(ip);
                    }
                }
            }
        }
    }
    None
}

fn discover_outbound_global_v6() -> Option<Ipv6Addr> {
    for target in ["[2606:4700:4700::1111]:53", "[2400:3200::1]:53"] {
        if let Ok(sock) = std::net::UdpSocket::bind("[::]:0") {
            if sock.connect(target).is_ok() {
                if let Ok(SocketAddr::V6(addr)) = sock.local_addr() {
                    let ip = *addr.ip();
                    if is_global_unicast_ipv6(ip) {
                        return Some(ip);
                    }
                }
            }
        }
    }
    None
}

/// Builds a minimal RFC 1035 UDP DNS A-record query for `host`.
pub(crate) fn encode_dns_a_query(tx_id: u16, host: &str) -> Option<Vec<u8>> {
    let mut pkt = Vec::with_capacity(64);
    pkt.extend_from_slice(&tx_id.to_be_bytes());
    pkt.extend_from_slice(&0x0100u16.to_be_bytes()); // standard query, RD=1
    pkt.extend_from_slice(&1u16.to_be_bytes()); // QDCOUNT=1
    pkt.extend_from_slice(&0u16.to_be_bytes()); // ANCOUNT=0
    pkt.extend_from_slice(&0u16.to_be_bytes()); // NSCOUNT=0
    pkt.extend_from_slice(&0u16.to_be_bytes()); // ARCOUNT=0
    for label in host.trim_end_matches('.').split('.') {
        let bytes = label.as_bytes();
        if bytes.is_empty() || bytes.len() > 63 {
            return None;
        }
        pkt.push(bytes.len() as u8);
        pkt.extend_from_slice(bytes);
    }
    pkt.push(0); // root label
    pkt.extend_from_slice(&1u16.to_be_bytes()); // QTYPE=A
    pkt.extend_from_slice(&1u16.to_be_bytes()); // QCLASS=IN
    Some(pkt)
}

/// Parses IPv4 A records from a raw RFC 1035 UDP DNS response, ignoring Fake-IPs (`198.18.0.0/15`).
pub(crate) fn decode_dns_a_response(raw: &[u8], expected_tx_id: u16) -> Vec<Ipv4Addr> {
    if raw.len() < 12 {
        return Vec::new();
    }
    let tx_id = u16::from_be_bytes([raw[0], raw[1]]);
    let flags = u16::from_be_bytes([raw[2], raw[3]]);
    if tx_id != expected_tx_id || (flags & 0x8000) == 0 || (flags & 0x000F) != 0 {
        return Vec::new();
    }
    let qdcount = u16::from_be_bytes([raw[4], raw[5]]) as usize;
    let ancount = u16::from_be_bytes([raw[6], raw[7]]) as usize;

    fn skip_name(buf: &[u8], mut off: usize) -> Option<usize> {
        let mut hops = 0usize;
        while off < buf.len() && hops < 64 {
            let len = buf[off];
            if len == 0 {
                return Some(off + 1);
            }
            if (len & 0xC0) == 0xC0 {
                if off + 1 >= buf.len() {
                    return None;
                }
                return Some(off + 2);
            }
            off += 1 + (len as usize);
            hops += 1;
        }
        None
    }

    let mut off = 12usize;
    for _ in 0..qdcount {
        let Some(next) = skip_name(raw, off) else {
            return Vec::new();
        };
        off = next + 4;
        if off > raw.len() {
            return Vec::new();
        }
    }

    let mut ips = Vec::new();
    for _ in 0..ancount {
        let Some(next) = skip_name(raw, off) else {
            break;
        };
        off = next;
        if off + 10 > raw.len() {
            break;
        }
        let rtype = u16::from_be_bytes([raw[off], raw[off + 1]]);
        let rclass = u16::from_be_bytes([raw[off + 2], raw[off + 3]]);
        let rdlen = u16::from_be_bytes([raw[off + 8], raw[off + 9]]) as usize;
        off += 10;
        if off + rdlen > raw.len() {
            break;
        }
        if rtype == 1 && rclass == 1 && rdlen == 4 {
            let ip = Ipv4Addr::new(raw[off], raw[off + 1], raw[off + 2], raw[off + 3]);
            if !ip.is_unspecified() && !is_fake_tun_ip(IpAddr::V4(ip)) && !ips.contains(&ip) {
                ips.push(ip);
            }
        }
        off += rdlen;
    }
    ips
}

/// Resolves `host` via direct UDP A-record queries to public DNS servers (`223.5.5.5`, `1.1.1.1`, `8.8.8.8`),
/// bypassing TUN proxy Fake-IP DNS hijackers (`198.18.0.0/15`).
async fn resolve_a_via_public_dns(host: &str) -> Vec<Ipv4Addr> {
    let mut tx_bytes = [0u8; 2];
    rand::rngs::OsRng.fill_bytes(&mut tx_bytes);
    let tx_id = u16::from_be_bytes(tx_bytes);
    let Some(query) = encode_dns_a_query(tx_id, host) else {
        return Vec::new();
    };
    let Ok(sock) = UdpSocket::bind("0.0.0.0:0").await else {
        return Vec::new();
    };
    for &dns in PUBLIC_DNS_SERVERS {
        let _ = sock.send_to(&query, dns).await;
    }
    let mut buf = [0u8; 512];
    let deadline = Instant::now() + Duration::from_millis(350);
    while let Some(rem) = deadline.checked_duration_since(Instant::now()) {
        if rem.is_zero() {
            break;
        }
        let Ok(Ok((n, _))) = timeout(rem, sock.recv_from(&mut buf)).await else {
            break;
        };
        let ips = decode_dns_a_response(&buf[..n], tx_id);
        if !ips.is_empty() {
            return ips;
        }
    }
    Vec::new()
}

async fn resolve_stun_servers() -> Vec<SocketAddr> {
    let mut resolved = Vec::new();
    let mut set = JoinSet::new();
    for &entry in DEFAULT_STUN_SERVERS {
        set.spawn(async move {
            let mut out = Vec::new();
            if let Ok(Ok(addrs)) = timeout(Duration::from_millis(350), lookup_host(entry)).await {
                for sa in addrs {
                    if sa.is_ipv4() && !sa.ip().is_unspecified() && !is_fake_tun_ip(sa.ip()) {
                        out.push(sa);
                    }
                }
            }
            // If OS DNS returned only Fake-IPs (198.18.0.0/15) or timed out, bypass via raw UDP DNS.
            if out.is_empty() {
                if let Some((host, port_s)) = entry.rsplit_once(':') {
                    if let Ok(port) = port_s.parse::<u16>() {
                        for ip in resolve_a_via_public_dns(host).await {
                            out.push(SocketAddr::new(IpAddr::V4(ip), port));
                        }
                    }
                }
            }
            out
        });
    }
    while let Some(Ok(addrs)) = set.join_next().await {
        for sa in addrs {
            if !resolved.contains(&sa) {
                resolved.push(sa);
            }
        }
    }
    // Always append verified numeric fallback STUN IPs in case OS DNS returned Fake-IPs.
    for &fb in DEFAULT_STUN_FALLBACK_IPS {
        if let Ok(sa) = fb.parse::<SocketAddr>() {
            if !resolved.contains(&sa) {
                resolved.push(sa);
            }
        }
    }
    resolved.truncate(8);
    resolved
}

async fn probe_socket_stun(
    socket: &UdpSocket,
    servers: &[SocketAddr],
    wait: Duration,
) -> Vec<SocketAddr> {
    if servers.is_empty() {
        return Vec::new();
    }
    let mut tx_id = [0u8; 12];
    rand::rngs::OsRng.fill_bytes(&mut tx_id);
    let req = encode_stun_binding_request(tx_id);

    let mut sent = 0usize;
    for &srv in servers {
        if !is_fake_tun_ip(srv.ip()) && socket.send_to(&req, srv).await.is_ok() {
            sent += 1;
        }
    }
    if sent == 0 {
        return Vec::new();
    }

    let mut out = Vec::new();
    let mut buf = [0u8; 512];
    let mut deadline = Instant::now() + wait;
    let mut retransmits = 0usize;
    let mut next_retransmit = Instant::now() + STUN_RETRANSMIT_INTERVAL;

    while let Some(rem) = deadline.checked_duration_since(Instant::now()) {
        if rem.is_zero() {
            break;
        }
        let step_wait = if out.is_empty() && retransmits < STUN_MAX_RETRANSMITS {
            next_retransmit
                .saturating_duration_since(Instant::now())
                .min(rem)
        } else {
            rem
        };
        match timeout(step_wait, socket.recv_from(&mut buf)).await {
            Ok(Ok((n, _))) => {
                if let Some(mapped) = decode_stun_binding_response(&buf[..n], &tx_id) {
                    if !mapped.ip().is_unspecified() && !is_fake_tun_ip(mapped.ip()) {
                        if out.is_empty() {
                            let drain = Instant::now() + STUN_MULTI_DRAIN;
                            if drain < deadline {
                                deadline = drain;
                            }
                        }
                        if !out.contains(&mapped) {
                            out.push(mapped);
                            if out.len() >= sent {
                                break;
                            }
                        }
                    }
                }
            }
            Ok(Err(_)) => break,
            Err(_) => {
                if out.is_empty() && retransmits < STUN_MAX_RETRANSMITS {
                    retransmits += 1;
                    for &srv in servers {
                        if !is_fake_tun_ip(srv.ip()) {
                            let _ = socket.send_to(&req, srv).await;
                        }
                    }
                    next_retransmit = Instant::now() + STUN_RETRANSMIT_INTERVAL;
                } else {
                    break;
                }
            }
        }
    }
    out
}

/// Binds primary IPv4 (+ optional global IPv6) UDP sockets, probes public STUN
/// servers to discover reflexive WAN candidates & NAT symmetry, and prepares
/// extra sockets for symmetric/multi-egress NAT traversal.
pub async fn prepare_udp_punch(is_local_signal: bool) -> Option<PreparedUdpPunch> {
    let mut primary = Arc::new(UdpSocket::bind("0.0.0.0:0").await.ok()?);
    let mut local_port = primary.local_addr().ok()?.port();

    let mut candidates_v4 = Vec::new();
    let lan_v4 = discover_outbound_lan_v4();
    if let Some(lan_ip) = lan_v4 {
        push_unique_addr(&mut candidates_v4, SocketAddr::new(IpAddr::V4(lan_ip), local_port));
    }

    let mut primary_v6 = None;
    let mut candidates_v6 = Vec::new();
    let mut extras = Vec::new();
    let mut port_symmetric = false;
    let mut egress_varies = false;

    if !is_local_signal {
        if let Some(v6_ip) = discover_outbound_global_v6() {
            if let Ok(sock_v6) = UdpSocket::bind("[::]:0").await {
                if let Ok(local_v6) = sock_v6.local_addr() {
                    push_unique_addr(
                        &mut candidates_v6,
                        SocketAddr::new(IpAddr::V6(v6_ip), local_v6.port()),
                    );
                    primary_v6 = Some(Arc::new(sock_v6));
                }
            }
        }

        for _ in 0..STUN_EXTRA_SAMPLE_SOCKETS {
            if let Ok(s) = UdpSocket::bind("0.0.0.0:0").await {
                extras.push(Arc::new(s));
            }
        }

        let stun_servers = resolve_stun_servers().await;
        if !stun_servers.is_empty() {
            let mut set = JoinSet::new();
            let servers_arc = Arc::new(stun_servers);
            {
                let s = primary.clone();
                let srvs = servers_arc.clone();
                set.spawn(async move { (0usize, probe_socket_stun(&s, &srvs, STUN_PROBE_TIMEOUT).await) });
            }
            for (idx, sock) in extras.iter().enumerate() {
                let s = sock.clone();
                let srvs = servers_arc.clone();
                // Stagger extra STUN sample sockets so CGNAT/router UDP burst limiters
                // don't drop the primary socket's STUN probe.
                let delay_ms = 15 * (idx as u64 + 1);
                set.spawn(async move {
                    tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                    (idx + 1, probe_socket_stun(&s, &srvs, STUN_PROBE_TIMEOUT).await)
                });
            }

            let mut primary_ports = HashSet::new();
            let mut public_ips = Vec::new();
            let mut primary_mapped_port = 0u16;
            let mut extra_mapped: Vec<(usize, Vec<SocketAddr>)> = Vec::new();

            while let Some(Ok((idx, addrs))) = set.join_next().await {
                for &addr in &addrs {
                    if !is_lan_ip(addr.ip()) && !public_ips.contains(&addr.ip()) {
                        public_ips.push(addr.ip());
                    }
                }
                if idx == 0 {
                    for addr in addrs {
                        if primary_mapped_port == 0 {
                            primary_mapped_port = addr.port();
                        }
                        primary_ports.insert(addr.port());
                        push_unique_addr(&mut candidates_v4, addr);
                    }
                } else if !addrs.is_empty() {
                    extra_mapped.push((idx - 1, addrs));
                }
            }

            // If the primary socket's STUN probe was dropped while an extra socket
            // obtained a valid public reflexive mapping, promote that extra socket.
            if primary_mapped_port == 0 {
                if let Some((best_idx, best_addrs)) = extra_mapped
                    .into_iter()
                    .find(|(_, addrs)| addrs.iter().any(|a| !is_lan_ip(a.ip()) && a.port() > 0))
                {
                    std::mem::swap(&mut primary, &mut extras[best_idx]);
                    if let Ok(la) = primary.local_addr() {
                        local_port = la.port();
                        if let Some(lan_ip) = lan_v4 {
                            push_unique_addr(
                                &mut candidates_v4,
                                SocketAddr::new(IpAddr::V4(lan_ip), local_port),
                            );
                        }
                    }
                    for addr in best_addrs {
                        if primary_mapped_port == 0 && addr.port() > 0 {
                            primary_mapped_port = addr.port();
                        }
                        primary_ports.insert(addr.port());
                        push_unique_addr(&mut candidates_v4, addr);
                    }
                }
            }

            port_symmetric = primary_ports.len() > 1;
            egress_varies = public_ips.len() > 1;

            // Under port-preserving multi-egress NAT, advertise every discovered egress IP
            // paired with the primary socket's mapped port so the host can open pinholes.
            if egress_varies {
                let port = if primary_mapped_port > 0 {
                    primary_mapped_port
                } else {
                    local_port
                };
                for ip in &public_ips {
                    push_unique_addr(&mut candidates_v4, SocketAddr::new(*ip, port));
                }
            }

            // Spawn birthday-paradox extra sockets only under true port-symmetric NAT,
            // avoiding unnecessary UDP burst floods before SLNP handshake on cone NATs.
            if port_symmetric {
                for _ in 0..HARD_NAT_EXTRA_SOCKETS {
                    if let Ok(s) = UdpSocket::bind("0.0.0.0:0").await {
                        extras.push(Arc::new(s));
                    }
                }
            }
        }
    }

    Some(PreparedUdpPunch {
        primary,
        extras,
        candidates_v4,
        primary_v6,
        candidates_v6,
        port_symmetric,
        egress_varies,
    })
}

fn split_targets(addrs: &[SocketAddr]) -> (Vec<SocketAddr>, Vec<SocketAddr>) {
    let mut v4 = Vec::new();
    let mut v6 = Vec::new();
    for &raw in addrs {
        let a = normalize_socket_addr(raw);
        if a.port() == 0 || a.ip().is_unspecified() || is_fake_tun_ip(a.ip()) {
            continue;
        }
        if a.is_ipv4() {
            if !v4.contains(&a) {
                v4.push(a);
            }
        } else if !v6.contains(&a) {
            v6.push(a);
        }
    }
    (v4, v6)
}

fn build_predicted_ports(exact: &[SocketAddr], port_symmetric: bool) -> Vec<SocketAddr> {
    if port_symmetric {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut pub_ips = Vec::new();
    for &a in exact {
        if !is_lan_ip(a.ip()) && !a.ip().is_loopback() {
            if !pub_ips.contains(&a.ip()) {
                pub_ips.push(a.ip());
            }
            // Sequential NAT port spray (+1..=+12)
            for delta in 1u16..=12 {
                let p = a.port().saturating_add(delta);
                if p != a.port() {
                    let cand = SocketAddr::new(a.ip(), p);
                    if !exact.contains(&cand) && !out.contains(&cand) && out.len() < 24 {
                        out.push(cand);
                    }
                }
            }
        }
    }
    // Birthday-paradox dispersion across ephemeral range for multi-egress / hard NAT
    if pub_ips.len() > 1 {
        let mut seed = [0u8; 8];
        rand::rngs::OsRng.fill_bytes(&mut seed);
        let mut state = u64::from_le_bytes(seed);
        for i in 0..16usize {
            state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = state;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^= z >> 31;
            let port = 10000u16 + (z % 55000) as u16;
            let cand = SocketAddr::new(pub_ips[i % pub_ips.len()], port);
            if !exact.contains(&cand) && !out.contains(&cand) {
                out.push(cand);
            }
        }
    }
    out
}

async fn punch_family(
    primary: Arc<UdpSocket>,
    extras: Vec<Arc<UdpSocket>>,
    targets: Vec<SocketAddr>,
    port_symmetric: bool,
    is_ipv6: bool,
) -> Option<UdpPunchWin> {
    if targets.is_empty() {
        return None;
    }

    let mut lan = Vec::new();
    let mut exact = Vec::new();
    for addr in targets {
        if is_lan_ip(addr.ip()) || addr.ip().is_loopback() {
            if !lan.contains(&addr) {
                lan.push(addr);
            }
        } else if !exact.contains(&addr) {
            exact.push(addr);
        }
    }
    let predicted = if is_ipv6 {
        Vec::new()
    } else {
        build_predicted_ports(&exact, port_symmetric)
    };

    let mut sockets = Vec::with_capacity(1 + extras.len());
    sockets.push(primary);
    sockets.extend(extras);

    // Drain any stale STUN packets sitting on the sockets before starting the punch.
    let mut drain_buf = [0u8; 512];
    for s in &sockets {
        while s.try_recv_from(&mut drain_buf).is_ok() {}
    }

    let mut tid_bytes = [0u8; 8];
    rand::rngs::OsRng.fill_bytes(&mut tid_bytes);
    let tid = u64::from_le_bytes(tid_bytes);
    let probe = encode_punch_packet(&PUNCH_PROBE, tid);
    let mtu_probe = encode_mtu_punch_packet(&PUNCH_MTU_PROBE, tid);

    let (rx_tx, mut rx_rx) = mpsc::channel::<(usize, Vec<u8>, SocketAddr)>(64);
    let mut recv_tasks = JoinSet::new();
    for (idx, sock) in sockets.iter().cloned().enumerate() {
        let tx = rx_tx.clone();
        recv_tasks.spawn(async move {
            let mut buf = [0u8; 1500];
            while let Ok((n, from)) = sock.recv_from(&mut buf).await {
                if tx.send((idx, buf[..n].to_vec(), from)).await.is_err() {
                    break;
                }
            }
        });
    }
    drop(rx_tx);

    let pub_ip_count: usize = exact
        .iter()
        .map(|a| a.ip())
        .collect::<HashSet<_>>()
        .len();
    let deadline_dur = if pub_ip_count > 1 {
        Duration::from_secs(6)
    } else {
        Duration::from_secs(3)
    };
    let head = if lan.is_empty() {
        Duration::ZERO
    } else {
        LAN_HEAD_START
    };

    let started = Instant::now();
    let deadline = started + deadline_dur;
    let mut next_probe = started;
    let mut retry = if sockets.len() > 8 {
        Duration::from_millis(60)
    } else {
        Duration::from_millis(30)
    };
    let max_interval = Duration::from_millis(220);
    let mut seen_peers: Vec<SocketAddr> = Vec::new();
    let mut mtu_pending: Vec<(usize, SocketAddr)> = Vec::new();
    let mut first_small_ack_at: Option<Instant> = None;

    let result = loop {
        let effective_deadline = first_small_ack_at
            .map(|t| (t + MTU_VERIFY_FALLBACK_WINDOW).min(deadline))
            .unwrap_or(deadline);
        if Instant::now() >= effective_deadline {
            break mtu_pending.first().map(|&(idx, peer)| UdpPunchWin {
                socket: sockets[idx].clone(),
                peer,
                is_lan: is_lan_ip(peer.ip()) || peer.ip().is_loopback(),
                is_ipv6,
            });
        }
        tokio::select! {
            _ = tokio::time::sleep_until(effective_deadline) => {
                break mtu_pending.first().map(|&(idx, peer)| UdpPunchWin {
                    socket: sockets[idx].clone(),
                    peer,
                    is_lan: is_lan_ip(peer.ip()) || peer.ip().is_loopback(),
                    is_ipv6,
                });
            }
            _ = tokio::time::sleep_until(next_probe) => {
                let elapsed = started.elapsed();
                let public_ok = elapsed >= head;
                let spray_ok = elapsed >= head + PHASE1_EXACT_DURATION;
                let mut dests: Vec<SocketAddr> = Vec::with_capacity(lan.len() + exact.len() + predicted.len() + seen_peers.len());
                dests.extend_from_slice(&lan);
                if public_ok {
                    dests.extend_from_slice(&exact);
                }
                if spray_ok {
                    dests.extend_from_slice(&predicted);
                }
                for &p in &seen_peers {
                    if !dests.contains(&p) {
                        dests.push(p);
                    }
                }
                for sock in &sockets {
                    for &dest in &dests {
                        let _ = sock.send_to(&probe, dest).await;
                    }
                }
                for &(idx, peer) in &mtu_pending {
                    let _ = sockets[idx].send_to(&mtu_probe, peer).await;
                }
                retry = std::cmp::min(retry.mul_f64(1.5), max_interval);
                next_probe = Instant::now() + retry;
            }
            Some((idx, bytes, raw_from)) = rx_rx.recv() => {
                let from = normalize_socket_addr(raw_from);
                if decode_mtu_punch_tid(&bytes, &PUNCH_MTU_ACK) == Some(tid) {
                    let win_sock = sockets[idx].clone();
                    break Some(UdpPunchWin {
                        socket: win_sock,
                        peer: from,
                        is_lan: is_lan_ip(from.ip()) || from.ip().is_loopback(),
                        is_ipv6,
                    });
                } else if let Some(peer_tid) = decode_mtu_punch_tid(&bytes, &PUNCH_MTU_PROBE) {
                    if !seen_peers.contains(&from) && seen_peers.len() < 8 {
                        seen_peers.push(from);
                    }
                    let sock = &sockets[idx];
                    let _ = sock.send_to(&encode_mtu_punch_packet(&PUNCH_MTU_ACK, peer_tid), from).await;
                } else if decode_punch_tid(&bytes, &PUNCH_ACK) == Some(tid) {
                    let is_lan = is_lan_ip(from.ip()) || from.ip().is_loopback();
                    if is_lan {
                        let win_sock = sockets[idx].clone();
                        break Some(UdpPunchWin {
                            socket: win_sock,
                            peer: from,
                            is_lan: true,
                            is_ipv6,
                        });
                    }
                    if !mtu_pending.iter().any(|&(i, p)| i == idx && p == from) {
                        mtu_pending.push((idx, from));
                    }
                    first_small_ack_at.get_or_insert_with(Instant::now);
                    let _ = sockets[idx].send_to(&mtu_probe, from).await;
                } else if let Some(peer_tid) = decode_punch_tid(&bytes, &PUNCH_PROBE) {
                    if !seen_peers.contains(&from) && seen_peers.len() < 8 {
                        seen_peers.push(from);
                    }
                    let sock = &sockets[idx];
                    let _ = sock.send_to(&encode_punch_packet(&PUNCH_ACK, peer_tid), from).await;
                    let _ = sock.send_to(&probe, from).await;
                }
            }
        }
    };

    recv_tasks.abort_all();
    result
}

/// Races IPv4 and IPv6 UDP hole punching concurrently against the host's advertised
/// UDP candidates and returns the first socket+peer pair that completes `RDP?`/`RDP!`.
pub async fn punch_udp_candidates(
    prepared: PreparedUdpPunch,
    peer_udp_candidates: &[SocketAddr],
) -> Option<UdpPunchWin> {
    let (v4_targets, v6_targets) = split_targets(peer_udp_candidates);
    let PreparedUdpPunch {
        primary,
        extras,
        primary_v6,
        port_symmetric,
        ..
    } = prepared;

    match (!v4_targets.is_empty(), primary_v6, !v6_targets.is_empty()) {
        (true, Some(sock_v6), true) => {
            let v4_fut = punch_family(primary, extras, v4_targets, port_symmetric, false);
            let v6_fut = punch_family(sock_v6, Vec::new(), v6_targets, false, true);
            tokio::pin!(v4_fut);
            tokio::pin!(v6_fut);
            let mut v4_done = false;
            let mut v6_done = false;
            while !v4_done || !v6_done {
                tokio::select! {
                    res = &mut v4_fut, if !v4_done => {
                        v4_done = true;
                        if let Some(win) = res {
                            return Some(win);
                        }
                    }
                    res = &mut v6_fut, if !v6_done => {
                        v6_done = true;
                        if let Some(win) = res {
                            return Some(win);
                        }
                    }
                }
            }
            None
        }
        (true, _, _) => punch_family(primary, extras, v4_targets, port_symmetric, false).await,
        (false, Some(sock_v6), true) => {
            punch_family(sock_v6, Vec::new(), v6_targets, false, true).await
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mock_stun_xor_response(tx_id: [u8; 12], mapped: SocketAddr) -> Vec<u8> {
        let mut out = Vec::with_capacity(32);
        let attr_len: u16 = match mapped.ip() {
            IpAddr::V4(_) => 8,
            IpAddr::V6(_) => 20,
        };
        out.extend_from_slice(&STUN_BINDING_RESPONSE.to_be_bytes());
        out.extend_from_slice(&(4 + attr_len).to_be_bytes());
        out.extend_from_slice(&STUN_MAGIC_COOKIE.to_be_bytes());
        out.extend_from_slice(&tx_id);
        out.extend_from_slice(&ATTR_XOR_MAPPED_ADDRESS.to_be_bytes());
        out.extend_from_slice(&attr_len.to_be_bytes());
        out.push(0);
        match mapped.ip() {
            IpAddr::V4(v4) => {
                out.push(0x01);
                let xp = mapped.port() ^ (STUN_MAGIC_COOKIE >> 16) as u16;
                out.extend_from_slice(&xp.to_be_bytes());
                let c = STUN_MAGIC_COOKIE.to_be_bytes();
                for i in 0..4 {
                    out.push(v4.octets()[i] ^ c[i]);
                }
            }
            IpAddr::V6(v6) => {
                out.push(0x02);
                let xp = mapped.port() ^ (STUN_MAGIC_COOKIE >> 16) as u16;
                out.extend_from_slice(&xp.to_be_bytes());
                let mut mask = [0u8; 16];
                mask[0..4].copy_from_slice(&STUN_MAGIC_COOKIE.to_be_bytes());
                mask[4..16].copy_from_slice(&tx_id);
                for i in 0..16 {
                    out.push(v6.octets()[i] ^ mask[i]);
                }
            }
        }
        out
    }

    #[test]
    fn stun_xor_mapped_v4_v6_roundtrip() {
        let tx = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
        let v4: SocketAddr = "203.0.113.42:54321".parse().unwrap();
        let raw_v4 = mock_stun_xor_response(tx, v4);
        assert_eq!(decode_stun_binding_response(&raw_v4, &tx), Some(v4));
        assert_eq!(decode_stun_binding_response(&raw_v4, &[0u8; 12]), None);

        let v6: SocketAddr = "[2001:db8::9]:42424".parse().unwrap();
        let raw_v6 = mock_stun_xor_response(tx, v6);
        assert_eq!(decode_stun_binding_response(&raw_v6, &tx), Some(v6));
    }

    #[test]
    fn punch_packet_encode_decode_roundtrip() {
        let tid = 0x1122_3344_5566_7788;
        let pkt = encode_punch_packet(&PUNCH_PROBE, tid);
        assert_eq!(decode_punch_tid(&pkt, &PUNCH_PROBE), Some(tid));
        assert_eq!(decode_punch_tid(&pkt, &PUNCH_ACK), None);

        let mtu_pkt = encode_mtu_punch_packet(&PUNCH_MTU_PROBE, tid);
        assert_eq!(mtu_pkt.len(), PUNCH_MTU_PACKET_LEN);
        assert_eq!(decode_mtu_punch_tid(&mtu_pkt, &PUNCH_MTU_PROBE), Some(tid));
        assert_eq!(decode_mtu_punch_tid(&mtu_pkt, &PUNCH_MTU_ACK), None);
        assert_eq!(decode_punch_tid(&mtu_pkt, &PUNCH_PROBE), None);
    }

    #[tokio::test]
    async fn loopback_udp_punch_succeeds() {
        let host = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
        let host_addr = host.local_addr().unwrap();
        let ctrl = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
        let ctrl_addr = ctrl.local_addr().unwrap();

        let host_task = tokio::spawn(async move {
            let mut buf = [0u8; 64];
            let (n, from) = host.recv_from(&mut buf).await.unwrap();
            let tid = decode_punch_tid(&buf[..n], &PUNCH_PROBE).unwrap();
            host.send_to(&encode_punch_packet(&PUNCH_ACK, tid), from)
                .await
                .unwrap();
            from
        });

        let prepared = PreparedUdpPunch {
            primary: ctrl,
            extras: Vec::new(),
            candidates_v4: vec![ctrl_addr],
            primary_v6: None,
            candidates_v6: Vec::new(),
            port_symmetric: false,
            egress_varies: false,
        };
        let win = punch_udp_candidates(prepared, &[host_addr]).await.unwrap();
        assert_eq!(win.peer, host_addr);
        assert!(win.is_lan);
        assert!(!win.is_ipv6);
        assert_eq!(host_task.await.unwrap(), ctrl_addr);
    }

    #[test]
    fn raw_dns_a_query_and_fake_ip_filtering() {
        let tx = 0xABCD;
        let query = encode_dns_a_query(tx, "stun.cloudflare.com").unwrap();
        assert_eq!(&query[0..2], &tx.to_be_bytes());
        assert_eq!(&query[4..6], &1u16.to_be_bytes());

        // Construct a synthetic RFC 1035 response with 2 A answers: Fake-IP 198.18.0.5 + real 162.159.207.0
        let mut resp = Vec::new();
        resp.extend_from_slice(&tx.to_be_bytes());
        resp.extend_from_slice(&0x8180u16.to_be_bytes()); // response, no error
        resp.extend_from_slice(&1u16.to_be_bytes()); // QDCOUNT=1
        resp.extend_from_slice(&2u16.to_be_bytes()); // ANCOUNT=2
        resp.extend_from_slice(&0u16.to_be_bytes()); // NSCOUNT=0
        resp.extend_from_slice(&0u16.to_be_bytes()); // ARCOUNT=0
        // Question section copied from query[12..]
        resp.extend_from_slice(&query[12..]);
        // Answer 1: compressed pointer 0xC00C, A, IN, TTL=60, RDLEN=4, 198.18.0.5 (Fake-IP)
        resp.extend_from_slice(&[0xC0, 0x0C, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 198, 18, 0, 5]);
        // Answer 2: compressed pointer 0xC00C, A, IN, TTL=60, RDLEN=4, 162.159.207.0 (real)
        resp.extend_from_slice(&[0xC0, 0x0C, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 162, 159, 207, 0]);

        let ips = decode_dns_a_response(&resp, tx);
        assert_eq!(ips, vec![Ipv4Addr::new(162, 159, 207, 0)]);
        assert!(decode_dns_a_response(&resp, tx.wrapping_add(1)).is_empty());
    }

    #[tokio::test]
    async fn stun_probe_recovers_via_retransmit() {
        let srv = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let srv_addr = srv.local_addr().unwrap();
        let cli = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let expected: SocketAddr = "203.0.113.88:55443".parse().unwrap();

        let srv_task = tokio::spawn(async move {
            let mut buf = [0u8; 256];
            // Drop the first request to simulate initial UDP packet loss.
            let _ = srv.recv_from(&mut buf).await.unwrap();
            // Answer the first retransmission.
            let (n, from) = srv.recv_from(&mut buf).await.unwrap();
            assert!(n >= 20);
            let tx_id: [u8; 12] = buf[8..20].try_into().unwrap();
            let resp = mock_stun_xor_response(tx_id, expected);
            srv.send_to(&resp, from).await.unwrap();
        });

        let got = probe_socket_stun(&cli, &[srv_addr], STUN_PROBE_TIMEOUT).await;
        assert_eq!(got, vec![expected]);
        srv_task.await.unwrap();
    }
}
