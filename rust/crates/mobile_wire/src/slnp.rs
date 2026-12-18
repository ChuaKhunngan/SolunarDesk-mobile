//! Clean-room SLNP v1 binary datagram framing (24-byte header + SACK payloads).

pub const MAGIC_BYTES: [u8; 4] = *b"SLNP";
pub const PROTOCOL_VER: u8 = 1;
pub const HEADER_SIZE: usize = 24;
pub const MAX_BODY_SIZE: usize = 1320;

pub const CAP_EXTENDED_SACK: u8 = 0x01;
pub const CAP_AUDIO_CHANNEL: u8 = 0x02;
pub const CAP_DEFAULT_MOBILE: u8 = CAP_EXTENDED_SACK | CAP_AUDIO_CHANNEL;
pub const FLAG_SACK_1024: u8 = 0x01;

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lane {
    Primary = 0,
    Input = 1,
    Audio = 2,
}

impl Lane {
    pub fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Primary),
            1 => Some(Self::Input),
            2 => Some(Self::Audio),
            _ => None,
        }
    }
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DatagramKind {
    Hello = 0x01,
    HelloAck = 0x02,
    Data = 0x10,
    Fec = 0x11,
    Ack = 0x20,
    Nack = 0x21,
    Ping = 0x30,
    Pong = 0x31,
    LaneOpen = 0x40,
    LaneOpenAck = 0x41,
}

impl DatagramKind {
    pub fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0x01 => Some(Self::Hello),
            0x02 => Some(Self::HelloAck),
            0x10 => Some(Self::Data),
            0x11 => Some(Self::Fec),
            0x20 => Some(Self::Ack),
            0x21 => Some(Self::Nack),
            0x30 => Some(Self::Ping),
            0x31 => Some(Self::Pong),
            0x40 => Some(Self::LaneOpen),
            0x41 => Some(Self::LaneOpenAck),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DatagramHeader {
    pub kind: DatagramKind,
    pub lane: Lane,
    pub flags: u8,
    pub sequence: u32,
    pub message_id: u32,
    pub fragment_index: u16,
    pub fragment_total: u16,
    pub timestamp_us: u32,
}

impl DatagramHeader {
    pub fn serialize(&self, body: &[u8]) -> Vec<u8> {
        let mut packet = Vec::with_capacity(HEADER_SIZE + body.len());
        packet.extend_from_slice(&MAGIC_BYTES);
        packet.push(PROTOCOL_VER);
        packet.push(self.kind as u8);
        packet.push(self.lane as u8);
        packet.push(self.flags);
        packet.extend_from_slice(&self.sequence.to_le_bytes());
        packet.extend_from_slice(&self.message_id.to_le_bytes());
        packet.extend_from_slice(&self.fragment_index.to_le_bytes());
        packet.extend_from_slice(&self.fragment_total.to_le_bytes());
        packet.extend_from_slice(&self.timestamp_us.to_le_bytes());
        packet.extend_from_slice(body);
        packet
    }

    pub fn parse(bytes: &[u8]) -> Option<(Self, &[u8])> {
        if bytes.len() < HEADER_SIZE || bytes[..4] != MAGIC_BYTES || bytes[4] != PROTOCOL_VER {
            return None;
        }
        let kind = DatagramKind::from_u8(bytes[5])?;
        let lane = Lane::from_u8(bytes[6])?;
        let header = Self {
            kind,
            lane,
            flags: bytes[7],
            sequence: u32::from_le_bytes(bytes[8..12].try_into().ok()?),
            message_id: u32::from_le_bytes(bytes[12..16].try_into().ok()?),
            fragment_index: u16::from_le_bytes(bytes[16..18].try_into().ok()?),
            fragment_total: u16::from_le_bytes(bytes[18..20].try_into().ok()?),
            timestamp_us: u32::from_le_bytes(bytes[20..24].try_into().ok()?),
        };
        Some((header, &bytes[HEADER_SIZE..]))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectiveAck {
    pub cumulative_seq: u32,
    pub bitmap: [u64; 16],
    pub echoed_ts_us: u32,
    pub receive_kbps: u32,
}

impl SelectiveAck {
    pub fn to_compact_bytes(&self) -> [u8; 44] {
        let mut buf = [0u8; 44];
        buf[0..4].copy_from_slice(&self.cumulative_seq.to_le_bytes());
        for (idx, word) in self.bitmap.iter().take(4).enumerate() {
            let start = 4 + idx * 8;
            buf[start..start + 8].copy_from_slice(&word.to_le_bytes());
        }
        buf[36..40].copy_from_slice(&self.echoed_ts_us.to_le_bytes());
        buf[40..44].copy_from_slice(&self.receive_kbps.to_le_bytes());
        buf
    }

    pub fn to_extended_bytes(&self) -> [u8; 140] {
        let mut buf = [0u8; 140];
        buf[0..4].copy_from_slice(&self.cumulative_seq.to_le_bytes());
        for (idx, word) in self.bitmap.iter().enumerate() {
            let start = 4 + idx * 8;
            buf[start..start + 8].copy_from_slice(&word.to_le_bytes());
        }
        buf[132..136].copy_from_slice(&self.echoed_ts_us.to_le_bytes());
        buf[136..140].copy_from_slice(&self.receive_kbps.to_le_bytes());
        buf
    }

    pub fn from_bytes(raw: &[u8]) -> Option<Self> {
        let mut bitmap = [0u64; 16];
        if raw.len() >= 140 {
            for (idx, slot) in bitmap.iter_mut().enumerate() {
                let start = 4 + idx * 8;
                *slot = u64::from_le_bytes(raw[start..start + 8].try_into().ok()?);
            }
            return Some(Self {
                cumulative_seq: u32::from_le_bytes(raw[0..4].try_into().ok()?),
                bitmap,
                echoed_ts_us: u32::from_le_bytes(raw[132..136].try_into().ok()?),
                receive_kbps: u32::from_le_bytes(raw[136..140].try_into().ok()?),
            });
        }
        if raw.len() >= 44 {
            for (idx, slot) in bitmap.iter_mut().take(4).enumerate() {
                let start = 4 + idx * 8;
                *slot = u64::from_le_bytes(raw[start..start + 8].try_into().ok()?);
            }
            return Some(Self {
                cumulative_seq: u32::from_le_bytes(raw[0..4].try_into().ok()?),
                bitmap,
                echoed_ts_us: u32::from_le_bytes(raw[36..40].try_into().ok()?),
                receive_kbps: u32::from_le_bytes(raw[40..44].try_into().ok()?),
            });
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_roundtrip() {
        let hdr = DatagramHeader {
            kind: DatagramKind::Data,
            lane: Lane::Input,
            flags: CAP_DEFAULT_MOBILE,
            sequence: 1024,
            message_id: 77,
            fragment_index: 0,
            fragment_total: 1,
            timestamp_us: 123_456,
        };
        let encoded = hdr.serialize(b"ping-body");
        let (decoded, body) = DatagramHeader::parse(&encoded).expect("valid header");
        assert_eq!(decoded, hdr);
        assert_eq!(body, b"ping-body");
    }

    #[test]
    fn sack_compact_and_extended_roundtrip() {
        let mut bitmap = [0u64; 16];
        bitmap[0] = 0xA5A5_00FF;
        bitmap[15] = 1 << 62;
        let sack = SelectiveAck {
            cumulative_seq: 9001,
            bitmap,
            echoed_ts_us: 45_000,
            receive_kbps: 120_000,
        };
        assert_eq!(
            SelectiveAck::from_bytes(&sack.to_extended_bytes()),
            Some(sack)
        );
        let compact = SelectiveAck::from_bytes(&sack.to_compact_bytes()).expect("compact sack");
        assert_eq!(compact.cumulative_seq, 9001);
        assert_eq!(compact.bitmap[0], 0xA5A5_00FF);
        assert_eq!(compact.bitmap[15], 0);
    }
}
