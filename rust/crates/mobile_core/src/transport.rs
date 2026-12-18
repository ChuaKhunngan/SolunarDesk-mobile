//! Transport abstraction layer for SLNP UDP, Direct TCP, and Relay links.

use mobile_wire::ScenePreset;

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransportKind {
    SlnpDirect = 1,
    TcpDirect = 2,
    Relay = 3,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointerInput {
    pub norm_x: f32,
    pub norm_y: f32,
    pub buttons: u8,
    pub wheel_y: i16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyInput {
    pub key_code: u32,
    pub pressed: bool,
    pub modifiers: u8,
}

/// Minimal transport interface implemented by Phase-2 live sockets and Phase-1 loopback.
pub trait ViewerTransport: Send + Sync {
    fn kind(&self) -> TransportKind;
    fn send_pointer(&self, input: PointerInput) -> Result<(), String>;
    fn send_key(&self, input: KeyInput) -> Result<(), String>;
    fn apply_scene_preset(&self, preset: ScenePreset) -> Result<(), String>;
    fn close(&self);
}
