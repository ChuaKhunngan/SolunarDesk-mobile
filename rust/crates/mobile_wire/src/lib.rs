//! Independent clean-room wire framing layer for SolunarDesk Mobile.

pub mod constants;
pub mod gamepad;
pub mod proto_codec;
pub mod punch;
pub mod slnp;

pub use constants::{ExtensionField, ScenePreset, RELAY_PORT_ORDER, SIGNAL_PORT_ORDER};
pub use gamepad::ControllerFrame;
pub use proto_codec::{
    encode_gamepad_message, encode_key_message, encode_mouse_message, encode_punch_hole_request,
    encode_scene_option_message, extract_video_frames, DecodedVideoPacket, VideoCodec,
};
pub use punch::{NatShape, PortAllocationHint, PunchDatagram, PunchKind};
pub use slnp::{DatagramHeader, DatagramKind, Lane, SelectiveAck};
