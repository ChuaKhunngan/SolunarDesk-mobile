//! Strictly decoupled kernel boundary for Protocol A (SolunarDesk 0.6.x).
//!
//! Upper layers (mobile_core, FFI, Flutter UI, MediaCodec) only talk through these
//! protocol-agnostic event/command types so Protocol A can be replaced without touching
//! rendering, touch input, or SLNP transport.

use tokio::sync::mpsc;

pub const DEFAULT_SIGNAL_SERVER: &str = "solunar.chuakhunngan.uk";
pub const DEFAULT_SIGNAL_KEY: &str = "jdeTgPo1Kc5kT9vcsGNOlRwhOdVXD3yNntLQelAkiKk=";
pub const DEFAULT_RENDEZVOUS_PORT: u16 = 21116;
pub const DEFAULT_RELAY_PORT: u16 = 21117;
pub const DEFAULT_DIRECT_PORT: u16 = 21118;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoCodec {
    H264,
    H265,
    Av1,
    Vp9,
    Vp8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportKind {
    DirectIp,
    DirectTcp,
    DirectUdpKcp,
    Relay,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KernelState {
    Connecting,
    Handshaking,
    Authenticating,
    Streaming,
    Disconnected,
}

#[derive(Debug, Clone)]
pub struct ProtocolConfig {
    /// Device ID (e.g. "178777368") or direct host/IP (e.g. "127.0.0.1" or "192.168.1.5:21118").
    pub target: String,
    pub password: String,
    pub signal_server: String,
    pub signal_key: String,
    pub force_relay: bool,
    pub client_id: String,
    pub client_name: String,
    pub preferred_codec: VideoCodec,
    pub max_fps: u32,
    pub image_quality: u32,
    pub scene_policy: u32,
    pub fps_mode: u32,
    pub max_bitrate_kbps: u32,
    pub disable_audio: bool,
    pub lock_after_session_end: bool,
    pub mute_remote_speakers: bool,
}

impl ProtocolConfig {
    pub fn new(target: impl Into<String>, password: impl Into<String>) -> Self {
        let normalized_target: String = target
            .into()
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        Self {
            target: normalized_target,
            password: password.into(),
            signal_server: DEFAULT_SIGNAL_SERVER.to_string(),
            signal_key: DEFAULT_SIGNAL_KEY.to_string(),
            force_relay: false,
            client_id: "sd-mobile-01".to_string(),
            client_name: "SolunarDesk Mobile".to_string(),
            preferred_codec: VideoCodec::H264,
            max_fps: 60,
            image_quality: 3,
            scene_policy: 2,
            fps_mode: 2,
            max_bitrate_kbps: 25_000,
            disable_audio: false,
            lock_after_session_end: false,
            mute_remote_speakers: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct RemoteDisplay {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub name: String,
    pub online: bool,
    pub cursor_embedded: bool,
}

#[derive(Debug, Clone)]
pub struct RemotePeerInfo {
    pub username: String,
    pub hostname: String,
    pub platform: String,
    pub version: String,
    pub displays: Vec<RemoteDisplay>,
    pub current_display: i32,
    pub transport: TransportKind,
    pub secured: bool,
}

#[derive(Debug, Clone)]
pub struct EncodedFrame {
    pub codec: VideoCodec,
    pub display: i32,
    pub keyframe: bool,
    pub pts: i64,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone)]
pub enum KernelEvent {
    StateChanged(KernelState),
    Connected(RemotePeerInfo),
    VideoFrame(EncodedFrame),
    AudioFormat { sample_rate: u32, channels: u32 },
    AudioFrame(Vec<u8>),
    Clipboard(String),
    DelayTelemetry { rtt_ms: u32 },
    BackNotification {
        privacy_state: u8,
        block_input_state: u8,
    },
    CloseReason(String),
    Error(String),
}

#[derive(Debug, Clone)]
pub enum KernelCommand {
    Mouse {
        mask: i32,
        x: i32,
        y: i32,
        modifiers: Vec<u32>,
    },
    Key {
        down: bool,
        press: bool,
        control_key: Option<u32>,
        chr: Option<u32>,
        unicode: Option<u32>,
        seq: Option<String>,
        modifiers: Vec<u32>,
    },
    Gamepad([u8; 16]),
    UpdateOptions {
        image_quality: Option<u32>,
        custom_fps: Option<u32>,
        disable_audio: Option<bool>,
        scene_policy: Option<u32>,
        fps_mode: Option<u32>,
        max_bitrate_kbps: Option<u32>,
        lock_after_session_end: Option<bool>,
        block_input: Option<bool>,
        mute_remote_speakers: Option<bool>,
    },
    TogglePrivacyMode(bool),
    RestartRemoteDevice,
    SendClipboard(String),
    RefreshVideo(Option<i32>),
    SwitchDisplay(i32),
    Close,
}

pub struct ProtocolSessionHandle {
    pub cmd_tx: mpsc::UnboundedSender<KernelCommand>,
    pub evt_rx: mpsc::UnboundedReceiver<KernelEvent>,
}
