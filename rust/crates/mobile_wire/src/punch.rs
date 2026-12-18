//! UDP hole-punching probe/ack datagrams and compact 32-bit NAT port hints.

pub const PROBE_TAG: [u8; 4] = *b"RDP?";
pub const ACK_TAG: [u8; 4] = *b"RDP!";
pub const PUNCH_SIZE: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PunchKind {
    Probe,
    Ack,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PunchDatagram {
    pub kind: PunchKind,
    pub transaction_id: u64,
}

impl PunchDatagram {
    pub fn to_bytes(&self) -> [u8; PUNCH_SIZE] {
        let tag = match self.kind {
            PunchKind::Probe => PROBE_TAG,
            PunchKind::Ack => ACK_TAG,
        };
        let mut out = [0u8; PUNCH_SIZE];
        out[..4].copy_from_slice(&tag);
        out[4..12].copy_from_slice(&self.transaction_id.to_le_bytes());
        out
    }

    pub fn from_bytes(raw: &[u8]) -> Option<Self> {
        if raw.len() != PUNCH_SIZE {
            return None;
        }
        let kind = if raw[..4] == PROBE_TAG {
            PunchKind::Probe
        } else if raw[..4] == ACK_TAG {
            PunchKind::Ack
        } else {
            return None;
        };
        let transaction_id = u64::from_le_bytes(raw[4..12].try_into().ok()?);
        Some(Self {
            kind,
            transaction_id,
        })
    }
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NatShape {
    Unknown = 0,
    Cone = 1,
    Sequential = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PortAllocationHint {
    pub base_port: u16,
    pub step: u8,
    pub offset_count: u8,
    pub shape: NatShape,
}

impl PortAllocationHint {
    pub fn encode_i32(self) -> i32 {
        let packed = (self.base_port as u32)
            | ((self.step as u32) << 16)
            | (((self.offset_count as u32) & 0x1F) << 24)
            | (((self.shape as u32) & 0x03) << 29);
        packed as i32
    }

    pub fn decode_i32(raw: i32) -> Self {
        let bits = raw as u32;
        let shape = match (bits >> 29) & 0x03 {
            1 => NatShape::Cone,
            2 => NatShape::Sequential,
            _ => NatShape::Unknown,
        };
        Self {
            base_port: (bits & 0xFFFF) as u16,
            step: ((bits >> 16) & 0xFF) as u8,
            offset_count: ((bits >> 24) & 0x1F) as u8,
            shape,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn punch_roundtrip() {
        let pkt = PunchDatagram {
            kind: PunchKind::Probe,
            transaction_id: 0xAABB_CCDD_1122_3344,
        };
        assert_eq!(PunchDatagram::from_bytes(&pkt.to_bytes()), Some(pkt));
    }

    #[test]
    fn port_hint_roundtrip() {
        let hint = PortAllocationHint {
            base_port: 49152,
            step: 2,
            offset_count: 6,
            shape: NatShape::Sequential,
        };
        assert_eq!(PortAllocationHint::decode_i32(hint.encode_i32()), hint);
    }
}
