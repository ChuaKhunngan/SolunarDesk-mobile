//! Zero-dependency clean-room Proto3 wire encoder/decoder for SolunarDesk
//! signaling (`RendezvousMessage`) and session (`Message`) interoperability.

use crate::constants::{ExtensionField, ScenePreset};
use crate::gamepad::ControllerFrame;

pub const WIRE_VARINT: u8 = 0;
pub const WIRE_LEN: u8 = 2;

pub struct WireWriter {
    buf: Vec<u8>,
}

impl WireWriter {
    pub fn new() -> Self {
        Self { buf: Vec::new() }
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.buf
    }

    pub fn push_tag(&mut self, field: u32, wire_type: u8) {
        self.push_varint(((field as u64) << 3) | (wire_type as u64));
    }

    pub fn push_varint(&mut self, mut value: u64) {
        while value >= 0x80 {
            self.buf.push(((value as u8) & 0x7F) | 0x80);
            value >>= 7;
        }
        self.buf.push(value as u8);
    }

    pub fn push_u32(&mut self, field: u32, value: u32) {
        if value != 0 {
            self.push_tag(field, WIRE_VARINT);
            self.push_varint(value as u64);
        }
    }

    pub fn push_bool(&mut self, field: u32, value: bool) {
        if value {
            self.push_tag(field, WIRE_VARINT);
            self.push_varint(1);
        }
    }

    pub fn push_sint32(&mut self, field: u32, value: i32) {
        if value != 0 {
            self.push_tag(field, WIRE_VARINT);
            let zigzag = ((value << 1) ^ (value >> 31)) as u32;
            self.push_varint(zigzag as u64);
        }
    }

    pub fn push_bytes(&mut self, field: u32, data: &[u8]) {
        if !data.is_empty() {
            self.push_tag(field, WIRE_LEN);
            self.push_varint(data.len() as u64);
            self.buf.extend_from_slice(data);
        }
    }

    /// Always writes a length-delimited submessage field even when `data` is empty
    /// (required for proto3 `oneof` submessages whose fields are all default values).
    pub fn push_message(&mut self, field: u32, data: &[u8]) {
        self.push_tag(field, WIRE_LEN);
        self.push_varint(data.len() as u64);
        self.buf.extend_from_slice(data);
    }

    pub fn push_string(&mut self, field: u32, text: &str) {
        self.push_bytes(field, text.as_bytes());
    }
}

impl Default for WireWriter {
    fn default() -> Self {
        Self::new()
    }
}

pub struct WireReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> WireReader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    pub fn is_eof(&self) -> bool {
        self.pos >= self.data.len()
    }

    pub fn read_varint(&mut self) -> Option<u64> {
        let mut out = 0u64;
        let mut shift = 0u32;
        while self.pos < self.data.len() && shift < 64 {
            let byte = self.data[self.pos];
            self.pos += 1;
            out |= ((byte & 0x7F) as u64) << shift;
            if (byte & 0x80) == 0 {
                return Some(out);
            }
            shift += 7;
        }
        None
    }

    pub fn read_tag(&mut self) -> Option<(u32, u8)> {
        let raw = self.read_varint()?;
        Some(((raw >> 3) as u32, (raw & 0x07) as u8))
    }

    pub fn read_bytes(&mut self) -> Option<&'a [u8]> {
        let len = self.read_varint()? as usize;
        if self.pos + len > self.data.len() {
            return None;
        }
        let slice = &self.data[self.pos..self.pos + len];
        self.pos += len;
        Some(slice)
    }

    pub fn skip_field(&mut self, wire_type: u8) -> Option<()> {
        match wire_type {
            0 => {
                self.read_varint()?;
                Some(())
            }
            1 => {
                if self.pos + 8 > self.data.len() {
                    return None;
                }
                self.pos += 8;
                Some(())
            }
            2 => {
                self.read_bytes()?;
                Some(())
            }
            5 => {
                if self.pos + 4 > self.data.len() {
                    return None;
                }
                self.pos += 4;
                Some(())
            }
            _ => None,
        }
    }
}

pub fn decode_zigzag_i32(raw: u64) -> i32 {
    let n = raw as u32;
    ((n >> 1) as i32) ^ (-((n & 1) as i32))
}

/// Encodes a `PunchHoleRequest` wrapped inside `RendezvousMessage` (field 8).
pub fn encode_punch_hole_request(
    peer_id: &str,
    client_version: &str,
    udp_port: u16,
    force_relay: bool,
) -> Vec<u8> {
    let mut inner = WireWriter::new();
    inner.push_string(1, peer_id);
    inner.push_string(6, client_version);
    inner.push_u32(7, udp_port as u32);
    inner.push_bool(8, force_relay);

    let mut env = WireWriter::new();
    env.push_bytes(8, &inner.into_bytes());
    env.into_bytes()
}

/// Encodes a `MouseEvent` wrapped inside `Message` (field 10).
pub fn encode_mouse_message(mask: i32, x: i32, y: i32) -> Vec<u8> {
    let mut inner = WireWriter::new();
    if mask != 0 {
        inner.push_tag(1, WIRE_VARINT);
        inner.push_varint(mask as u32 as u64);
    }
    inner.push_sint32(2, x);
    inner.push_sint32(3, y);

    let mut env = WireWriter::new();
    env.push_bytes(10, &inner.into_bytes());
    env.into_bytes()
}

/// Encodes a `KeyEvent` wrapped inside `Message` (field 15).
pub fn encode_key_message(down: bool, press: bool, control_key: u32, unicode: u32) -> Vec<u8> {
    let mut inner = WireWriter::new();
    inner.push_bool(1, down);
    inner.push_bool(2, press);
    inner.push_u32(3, control_key);
    inner.push_u32(5, unicode);

    let mut env = WireWriter::new();
    env.push_bytes(15, &inner.into_bytes());
    env.into_bytes()
}

/// Encodes an `OptionMessage` with SolunarDesk extension fields (40..44) inside `Misc` (field 7) -> `Message` (field 19).
pub fn encode_scene_option_message(
    preset: ScenePreset,
    fps_mode_cfr: bool,
    max_bitrate_kbps: u32,
    mute_host_speakers: bool,
    hdr10: bool,
) -> Vec<u8> {
    let mut opt = WireWriter::new();
    opt.push_u32(
        ExtensionField::OptionFpsPacing as u32,
        if fps_mode_cfr { 2 } else { 1 },
    );
    opt.push_u32(ExtensionField::OptionBitrateCapKbps as u32, max_bitrate_kbps);
    opt.push_u32(
        ExtensionField::OptionMuteHostSpeakers as u32,
        if mute_host_speakers { 2 } else { 1 },
    );
    opt.push_u32(
        ExtensionField::OptionHdr10Mode as u32,
        if hdr10 { 2 } else { 1 },
    );
    opt.push_u32(ExtensionField::OptionScenePolicy as u32, preset as u32);

    let mut misc = WireWriter::new();
    misc.push_bytes(7, &opt.into_bytes());

    let mut env = WireWriter::new();
    env.push_bytes(19, &misc.into_bytes());
    env.into_bytes()
}

/// Encodes a 16-byte `ControllerFrame` on `Message` extension field 45.
pub fn encode_gamepad_message(frame: &ControllerFrame) -> Vec<u8> {
    let mut env = WireWriter::new();
    env.push_bytes(
        ExtensionField::MessageGamepadPayload as u32,
        &frame.to_bytes(),
    );
    env.into_bytes()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VideoCodec {
    H264,
    H265,
    Av1,
    Vp9,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodedVideoPacket {
    pub codec: VideoCodec,
    pub display_index: i32,
    pub data: Vec<u8>,
    pub key_frame: bool,
    pub pts: i64,
}

/// Extracts encoded video access units from a top-level `Message` carrying `VideoFrame` (field 6).
pub fn extract_video_frames(message_bytes: &[u8]) -> Vec<DecodedVideoPacket> {
    let mut reader = WireReader::new(message_bytes);
    while let Some((field, wt)) = reader.read_tag() {
        if field == 6 && wt == WIRE_LEN {
            if let Some(vf_bytes) = reader.read_bytes() {
                return parse_video_frame(vf_bytes);
            }
        } else if reader.skip_field(wt).is_none() {
            break;
        }
    }
    Vec::new()
}

fn parse_video_frame(vf_bytes: &[u8]) -> Vec<DecodedVideoPacket> {
    let mut reader = WireReader::new(vf_bytes);
    let mut display_index = 0i32;
    let mut raw_groups: Vec<(VideoCodec, &[u8])> = Vec::new();

    while let Some((field, wt)) = reader.read_tag() {
        match (field, wt) {
            (6, WIRE_LEN) => {
                if let Some(b) = reader.read_bytes() {
                    raw_groups.push((VideoCodec::Vp9, b));
                }
            }
            (10, WIRE_LEN) => {
                if let Some(b) = reader.read_bytes() {
                    raw_groups.push((VideoCodec::H264, b));
                }
            }
            (11, WIRE_LEN) => {
                if let Some(b) = reader.read_bytes() {
                    raw_groups.push((VideoCodec::H265, b));
                }
            }
            (13, WIRE_LEN) => {
                if let Some(b) = reader.read_bytes() {
                    raw_groups.push((VideoCodec::Av1, b));
                }
            }
            (14, WIRE_VARINT) => {
                if let Some(v) = reader.read_varint() {
                    display_index = v as i32;
                }
            }
            _ => {
                if reader.skip_field(wt).is_none() {
                    break;
                }
            }
        }
    }

    let mut packets = Vec::new();
    for (codec, group) in raw_groups {
        let mut gr = WireReader::new(group);
        while let Some((f, wt)) = gr.read_tag() {
            if f == 1 && wt == WIRE_LEN {
                if let Some(frame_bytes) = gr.read_bytes() {
                    if let Some((data, key_frame, pts)) = parse_single_encoded_frame(frame_bytes) {
                        packets.push(DecodedVideoPacket {
                            codec,
                            display_index,
                            data,
                            key_frame,
                            pts,
                        });
                    }
                }
            } else if gr.skip_field(wt).is_none() {
                break;
            }
        }
    }
    packets
}

fn parse_single_encoded_frame(bytes: &[u8]) -> Option<(Vec<u8>, bool, i64)> {
    let mut r = WireReader::new(bytes);
    let mut data = Vec::new();
    let mut key = false;
    let mut pts = 0i64;
    while let Some((f, wt)) = r.read_tag() {
        match (f, wt) {
            (1, WIRE_LEN) => data = r.read_bytes()?.to_vec(),
            (2, WIRE_VARINT) => key = r.read_varint()? != 0,
            (3, WIRE_VARINT) => pts = r.read_varint()? as i64,
            _ => r.skip_field(wt)?,
        }
    }
    Some((data, key, pts))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mouse_and_scene_encoding_non_empty() {
        let mouse = encode_mouse_message(0x01, -42, 128);
        assert!(!mouse.is_empty());
        let scene = encode_scene_option_message(ScenePreset::GamingLowLatency, true, 60_000, true, false);
        assert!(!scene.is_empty());
    }

    #[test]
    fn extract_hevc_video_frame_roundtrip() {
        let mut frame = WireWriter::new();
        frame.push_bytes(1, &[0x00, 0x00, 0x00, 0x01, 0x40]);
        frame.push_bool(2, true);
        frame.push_tag(3, WIRE_VARINT);
        frame.push_varint(90_000);

        let mut frames = WireWriter::new();
        frames.push_bytes(1, &frame.into_bytes());

        let mut vf = WireWriter::new();
        vf.push_bytes(11, &frames.into_bytes());
        vf.push_u32(14, 1);

        let mut msg = WireWriter::new();
        msg.push_bytes(6, &vf.into_bytes());

        let extracted = extract_video_frames(&msg.into_bytes());
        assert_eq!(extracted.len(), 1);
        assert_eq!(extracted[0].codec, VideoCodec::H265);
        assert_eq!(extracted[0].display_index, 1);
        assert!(extracted[0].key_frame);
        assert_eq!(extracted[0].pts, 90_000);
    }
}
