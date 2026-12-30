//! Interoperability wire constants (port probe order, extension field tags, presets).

/// Default signaling ports probed in firewall-friendly order (HTTPS/STUN first).
pub const SIGNAL_PORT_ORDER: &[u16] = &[443, 8443, 3478, 5349, 21116, 31116, 41116, 8080];

/// Default relay ports probed in firewall-friendly order.
pub const RELAY_PORT_ORDER: &[u16] = &[443, 8443, 3479, 5350, 21117, 31117, 41117, 8081];

/// Protobuf unknown/extension field numbers recognized by SolunarDesk endpoints.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExtensionField {
    DirectEndpoints = 20,
    ObservedEgressIp = 21,
    PeerPublicIps = 22,
    ReachableRelayPorts = 23,
    SenderPeerId = 24,
    AdvertisedSignalPorts = 25,
    AdvertisedRelayPorts = 26,
    OptionFpsPacing = 40,
    OptionBitrateCapKbps = 41,
    OptionMuteHostSpeakers = 42,
    OptionHdr10Mode = 43,
    OptionScenePolicy = 44,
    MessageGamepadPayload = 45,
    DelayCaptureMicros = 50,
    DelayEncodeMicros = 51,
    OptionFramePacing = 59,
    OptionAllow8BitFallback = 64,
}

/// Mobile-calibrated stream profile paired with each Desktop 1.0.0 scene policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SceneProfile {
    /// Wire `OptionMessage.image_quality` (`2` = balanced/eco, `3` = balanced, `4` = best).
    pub image_quality: u32,
    /// Target frame rate cap (`60` or `120`).
    pub custom_fps: u32,
    /// Wire `OPTION_FPS_MODE_FIELD` (`1` = VFR, `2` = CFR).
    pub fps_mode: u32,
    /// Wire `OPTION_MAX_BITRATE_KBPS_FIELD` (mobile-tuned ceiling in kbps).
    pub max_bitrate_kbps: u32,
}

/// Viewer-to-host end-to-end streaming scene preset (aligned with Desktop 1.0.0 wire codes).
/// - `1` = Office (办公)
/// - `2` = Cinema / Balanced (电影)
/// - `3` = Editing (剪辑)
/// - `4` = Gaming (游戏)
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScenePreset {
    OfficeEco = 1,
    Balanced = 2,
    Editing444 = 3,
    GamingLowLatency = 4,
}

impl ScenePreset {
    pub fn from_wire(value: u8) -> Option<Self> {
        match value {
            1 => Some(Self::OfficeEco),
            2 => Some(Self::Balanced),
            3 => Some(Self::Editing444),
            4 => Some(Self::GamingLowLatency),
            _ => None,
        }
    }

    /// Returns the mobile-optimized stream parameters aligned with Desktop 1.0.0 scenes:
    /// - Office: VFR · 60fps · 4 Mbps (matches desktop cap, battery-friendly idle VFR)
    /// - Cinema: CFR · 60fps · 25 Mbps (smooth playback, mobile Wi-Fi/5G friendly)
    /// - Editing: VFR · 60fps · 40 Mbps (best quality, VFR saves battery on static timelines)
    /// - Gaming: CFR · 120fps · 50 Mbps (high-refresh low-latency without saturating mobile links)
    pub const fn profile(self) -> SceneProfile {
        match self {
            Self::OfficeEco => SceneProfile {
                image_quality: 2,
                custom_fps: 60,
                fps_mode: 1,
                max_bitrate_kbps: 4_000,
            },
            Self::Balanced => SceneProfile {
                image_quality: 3,
                custom_fps: 60,
                fps_mode: 2,
                max_bitrate_kbps: 25_000,
            },
            Self::Editing444 => SceneProfile {
                image_quality: 4,
                custom_fps: 60,
                fps_mode: 1,
                max_bitrate_kbps: 40_000,
            },
            Self::GamingLowLatency => SceneProfile {
                image_quality: 3,
                custom_fps: 120,
                fps_mode: 2,
                max_bitrate_kbps: 50_000,
            },
        }
    }
}
