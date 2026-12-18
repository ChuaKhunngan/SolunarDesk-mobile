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
}

/// Viewer-to-host end-to-end streaming scene preset.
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
}
