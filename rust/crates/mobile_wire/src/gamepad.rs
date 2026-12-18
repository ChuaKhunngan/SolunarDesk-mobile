//! Compact 16-byte little-endian gamepad state payload for Priority-0 input lane.

pub const CONTROLLER_FRAME_SIZE: usize = 16;
pub const BIT_CONNECTED: u8 = 0x01;
pub const BIT_DUALSENSE: u8 = 0x02;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ControllerFrame {
    pub slot: u8,
    pub flags: u8,
    pub button_mask: u16,
    pub left_trigger: u8,
    pub right_trigger: u8,
    pub left_stick_x: i16,
    pub left_stick_y: i16,
    pub right_stick_x: i16,
    pub right_stick_y: i16,
    pub reserved: u16,
}

impl ControllerFrame {
    pub fn to_bytes(&self) -> [u8; CONTROLLER_FRAME_SIZE] {
        let mut out = [0u8; CONTROLLER_FRAME_SIZE];
        out[0] = self.slot & 0x03;
        out[1] = self.flags;
        out[2..4].copy_from_slice(&self.button_mask.to_le_bytes());
        out[4] = self.left_trigger;
        out[5] = self.right_trigger;
        out[6..8].copy_from_slice(&self.left_stick_x.to_le_bytes());
        out[8..10].copy_from_slice(&self.left_stick_y.to_le_bytes());
        out[10..12].copy_from_slice(&self.right_stick_x.to_le_bytes());
        out[12..14].copy_from_slice(&self.right_stick_y.to_le_bytes());
        out[14..16].copy_from_slice(&self.reserved.to_le_bytes());
        out
    }

    pub fn from_bytes(raw: &[u8]) -> Option<Self> {
        if raw.len() != CONTROLLER_FRAME_SIZE {
            return None;
        }
        Some(Self {
            slot: raw[0] & 0x03,
            flags: raw[1],
            button_mask: u16::from_le_bytes([raw[2], raw[3]]),
            left_trigger: raw[4],
            right_trigger: raw[5],
            left_stick_x: i16::from_le_bytes([raw[6], raw[7]]),
            left_stick_y: i16::from_le_bytes([raw[8], raw[9]]),
            right_stick_x: i16::from_le_bytes([raw[10], raw[11]]),
            right_stick_y: i16::from_le_bytes([raw[12], raw[13]]),
            reserved: u16::from_le_bytes([raw[14], raw[15]]),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controller_frame_roundtrip() {
        let frame = ControllerFrame {
            slot: 1,
            flags: BIT_CONNECTED | BIT_DUALSENSE,
            button_mask: 0x0F0F,
            left_trigger: 90,
            right_trigger: 220,
            left_stick_x: -12000,
            left_stick_y: 24000,
            right_stick_x: 3200,
            right_stick_y: -32000,
            reserved: 0,
        };
        assert_eq!(ControllerFrame::from_bytes(&frame.to_bytes()), Some(frame));
    }
}
