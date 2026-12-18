//! Clean-room obfuscated socket address codec for Protocol A signaling.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4};
use std::time::{SystemTime, UNIX_EPOCH};

#[allow(dead_code)]
pub fn encode_mangled_addr(addr: SocketAddr) -> Vec<u8> {
    let normalized = match addr {
        SocketAddr::V6(v6) if !addr.ip().is_loopback() => v6
            .ip()
            .to_ipv4()
            .map(|v4| SocketAddr::new(IpAddr::V4(v4), addr.port()))
            .unwrap_or(addr),
        _ => addr,
    };

    match normalized {
        SocketAddr::V4(v4) => {
            let salt = (SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_micros() as u32) as u128;
            let ip = u32::from_le_bytes(v4.ip().octets()) as u128;
            let port = v4.port() as u128;
            let packed = ((ip + salt) << 49) | (salt << 17) | (port + (salt & 0xFFFF));
            let raw = packed.to_le_bytes();
            let trimmed_len = raw
                .iter()
                .rposition(|&b| b != 0)
                .map(|idx| idx + 1)
                .unwrap_or(0);
            raw[..trimmed_len].to_vec()
        }
        SocketAddr::V6(v6) => {
            let mut out = Vec::with_capacity(18);
            out.extend_from_slice(&v6.ip().octets());
            out.extend_from_slice(&v6.port().to_le_bytes());
            out
        }
    }
}

pub fn decode_mangled_addr(bytes: &[u8]) -> Option<SocketAddr> {
    if bytes.is_empty() {
        return None;
    }
    if bytes.len() > 16 {
        if bytes.len() != 18 {
            return None;
        }
        let ip_bytes: [u8; 16] = bytes[..16].try_into().ok()?;
        let port_bytes: [u8; 2] = bytes[16..18].try_into().ok()?;
        return Some(SocketAddr::new(
            IpAddr::V6(Ipv6Addr::from(ip_bytes)),
            u16::from_le_bytes(port_bytes),
        ));
    }

    let mut padded = [0u8; 16];
    padded[..bytes.len()].copy_from_slice(bytes);
    let packed = u128::from_le_bytes(padded);
    let salt = (packed >> 17) & (u32::MAX as u128);
    let ip_word = ((packed >> 49).wrapping_sub(salt)) as u32;
    let ip = ip_word.to_le_bytes();
    let port = (packed & 0xFF_FFFF).wrapping_sub(salt & 0xFFFF) as u16;
    Some(SocketAddr::V4(SocketAddrV4::new(
        Ipv4Addr::new(ip[0], ip[1], ip[2], ip[3]),
        port,
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_v4_and_v6() {
        let v4: SocketAddr = "192.168.16.32:21116".parse().unwrap();
        assert_eq!(decode_mangled_addr(&encode_mangled_addr(v4)), Some(v4));

        let v6: SocketAddr = "[2001:db8::1]:8080".parse().unwrap();
        assert_eq!(decode_mangled_addr(&encode_mangled_addr(v6)), Some(v6));
    }
}
