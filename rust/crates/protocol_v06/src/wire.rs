//! Clean-room Proto3 wire codec for Protocol A (SolunarDesk 0.6.x).

use crate::kernel::{EncodedFrame, RemoteDisplay, RemotePeerInfo, TransportKind, VideoCodec};
use mobile_wire::proto_codec::{decode_zigzag_i32, WireReader, WireWriter, WIRE_LEN, WIRE_VARINT};

// ---------------------------------------------------------------------------
// RendezvousMessage (Signaling / Relay)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct PunchHoleResponseMsg {
    pub socket_addr: Vec<u8>,
    pub signed_id_pk: Vec<u8>,
    pub failure: u32,
    pub relay_server: String,
    pub is_local: bool,
    pub other_failure: String,
    pub is_udp: bool,
    pub upnp_port: i32,
}

#[derive(Debug, Clone)]
pub struct RelayResponseMsg {
    pub socket_addr: Vec<u8>,
    pub uuid: String,
    pub relay_server: String,
    pub signed_id_pk: Vec<u8>,
    pub refuse_reason: String,
}

#[derive(Debug, Clone)]
pub enum RendezvousInbound {
    PunchHoleResponse(PunchHoleResponseMsg),
    RelayResponse(RelayResponseMsg),
    TestNatResponse,
    KeyExchange,
    Other,
}

pub fn encode_test_nat_request() -> Vec<u8> {
    let mut env = WireWriter::new();
    env.push_tag(20, WIRE_LEN);
    env.push_varint(0);
    env.into_bytes()
}

pub fn encode_punch_hole_request(
    peer_id: &str,
    licence_key: &str,
    version: &str,
    force_relay: bool,
) -> Vec<u8> {
    let mut inner = WireWriter::new();
    inner.push_string(1, peer_id);
    if force_relay {
        // NatType::SYMMETRIC = 2
        inner.push_u32(2, 2);
    }
    inner.push_string(3, licence_key);
    // conn_type = DEFAULT_CONN (0), omitted in proto3
    inner.push_string(6, version);
    inner.push_bool(8, force_relay);

    let mut env = WireWriter::new();
    env.push_bytes(8, &inner.into_bytes());
    env.into_bytes()
}

pub fn encode_request_relay(
    peer_id: &str,
    uuid: &str,
    relay_server: &str,
    secure: bool,
    licence_key: &str,
) -> Vec<u8> {
    let mut inner = WireWriter::new();
    inner.push_string(1, peer_id);
    inner.push_string(2, uuid);
    inner.push_string(4, relay_server);
    inner.push_bool(5, secure);
    inner.push_string(6, licence_key);

    let mut env = WireWriter::new();
    env.push_bytes(18, &inner.into_bytes());
    env.into_bytes()
}

pub fn decode_rendezvous_message(bytes: &[u8]) -> Option<RendezvousInbound> {
    let mut r = WireReader::new(bytes);
    while let Some((field, wt)) = r.read_tag() {
        match (field, wt) {
            (11, WIRE_LEN) => {
                let raw = r.read_bytes()?;
                return Some(RendezvousInbound::PunchHoleResponse(
                    decode_punch_hole_response(raw),
                ));
            }
            (19, WIRE_LEN) => {
                let raw = r.read_bytes()?;
                return Some(RendezvousInbound::RelayResponse(decode_relay_response(raw)));
            }
            (21, WIRE_LEN) => {
                let _ = r.read_bytes()?;
                return Some(RendezvousInbound::TestNatResponse);
            }
            (25, WIRE_LEN) => {
                let _ = r.read_bytes()?;
                return Some(RendezvousInbound::KeyExchange);
            }
            _ => {
                r.skip_field(wt)?;
                return Some(RendezvousInbound::Other);
            }
        }
    }
    None
}

fn decode_punch_hole_response(bytes: &[u8]) -> PunchHoleResponseMsg {
    let mut r = WireReader::new(bytes);
    let mut out = PunchHoleResponseMsg {
        socket_addr: Vec::new(),
        signed_id_pk: Vec::new(),
        failure: 0,
        relay_server: String::new(),
        is_local: false,
        other_failure: String::new(),
        is_udp: false,
        upnp_port: 0,
    };
    while let Some((f, wt)) = r.read_tag() {
        match (f, wt) {
            (1, WIRE_LEN) => {
                if let Some(b) = r.read_bytes() {
                    out.socket_addr = b.to_vec();
                }
            }
            (2, WIRE_LEN) => {
                if let Some(b) = r.read_bytes() {
                    out.signed_id_pk = b.to_vec();
                }
            }
            (3, WIRE_VARINT) => {
                if let Some(v) = r.read_varint() {
                    out.failure = v as u32;
                }
            }
            (4, WIRE_LEN) => {
                if let Some(b) = r.read_bytes() {
                    out.relay_server = String::from_utf8_lossy(b).into_owned();
                }
            }
            (6, WIRE_VARINT) => {
                if let Some(v) = r.read_varint() {
                    out.is_local = v != 0;
                }
            }
            (7, WIRE_LEN) => {
                if let Some(b) = r.read_bytes() {
                    out.other_failure = String::from_utf8_lossy(b).into_owned();
                }
            }
            (9, WIRE_VARINT) => {
                if let Some(v) = r.read_varint() {
                    out.is_udp = v != 0;
                }
            }
            (10, WIRE_VARINT) => {
                if let Some(v) = r.read_varint() {
                    out.upnp_port = v as i32;
                }
            }
            _ => {
                if r.skip_field(wt).is_none() {
                    break;
                }
            }
        }
    }
    out
}

fn decode_relay_response(bytes: &[u8]) -> RelayResponseMsg {
    let mut r = WireReader::new(bytes);
    let mut out = RelayResponseMsg {
        socket_addr: Vec::new(),
        uuid: String::new(),
        relay_server: String::new(),
        signed_id_pk: Vec::new(),
        refuse_reason: String::new(),
    };
    while let Some((f, wt)) = r.read_tag() {
        match (f, wt) {
            (1, WIRE_LEN) => {
                if let Some(b) = r.read_bytes() {
                    out.socket_addr = b.to_vec();
                }
            }
            (2, WIRE_LEN) => {
                if let Some(b) = r.read_bytes() {
                    out.uuid = String::from_utf8_lossy(b).into_owned();
                }
            }
            (3, WIRE_LEN) => {
                if let Some(b) = r.read_bytes() {
                    out.relay_server = String::from_utf8_lossy(b).into_owned();
                }
            }
            (5, WIRE_LEN) => {
                if let Some(b) = r.read_bytes() {
                    out.signed_id_pk = b.to_vec();
                }
            }
            (6, WIRE_LEN) => {
                if let Some(b) = r.read_bytes() {
                    out.refuse_reason = String::from_utf8_lossy(b).into_owned();
                }
            }
            _ => {
                if r.skip_field(wt).is_none() {
                    break;
                }
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// IdPk (Signed identity payload)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct IdPkMsg {
    pub id: String,
    pub pk: Vec<u8>,
    pub dtls_fingerprint: String,
    pub kx_version: u32,
}

pub fn decode_id_pk_proto(bytes: &[u8]) -> Option<IdPkMsg> {
    let mut r = WireReader::new(bytes);
    let mut out = IdPkMsg {
        id: String::new(),
        pk: Vec::new(),
        dtls_fingerprint: String::new(),
        kx_version: 0,
    };
    while let Some((f, wt)) = r.read_tag() {
        match (f, wt) {
            (1, WIRE_LEN) => out.id = String::from_utf8_lossy(r.read_bytes()?).into_owned(),
            (2, WIRE_LEN) => out.pk = r.read_bytes()?.to_vec(),
            (3, WIRE_LEN) => {
                out.dtls_fingerprint = String::from_utf8_lossy(r.read_bytes()?).into_owned()
            }
            (4, WIRE_VARINT) => out.kx_version = r.read_varint()? as u32,
            _ => r.skip_field(wt)?,
        }
    }
    Some(out)
}

// ---------------------------------------------------------------------------
// Session Message (Peer <-> Viewer)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct HashMsg {
    pub salt: String,
    pub challenge: String,
}

#[derive(Debug, Clone)]
pub struct TestDelayMsg {
    pub time: i64,
    pub from_client: bool,
    pub last_delay: u32,
    pub target_bitrate: u32,
}

#[derive(Debug, Clone)]
pub enum LoginResultMsg {
    Error(String),
    PeerInfo(RemotePeerInfo),
}

#[derive(Debug, Clone)]
pub enum SessionInbound {
    SignedId(Vec<u8>),
    Hash(HashMsg),
    LoginResponse(LoginResultMsg),
    VideoFrames(Vec<EncodedFrame>),
    AudioFormat { sample_rate: u32, channels: u32 },
    AudioFrame(Vec<u8>),
    Clipboard(String),
    TestDelay(TestDelayMsg),
    CloseReason(String),
    Ignored,
}

pub fn encode_public_key_message(
    asymmetric_pk: &[u8],
    symmetric_sealed: &[u8],
    kx_version: u32,
) -> Vec<u8> {
    let mut inner = WireWriter::new();
    inner.push_bytes(1, asymmetric_pk);
    inner.push_bytes(2, symmetric_sealed);
    inner.push_u32(3, kx_version);

    let mut env = WireWriter::new();
    env.push_bytes(4, &inner.into_bytes());
    env.into_bytes()
}

#[allow(clippy::too_many_arguments)]
pub fn encode_login_request(
    peer_id: &str,
    password_hash: &[u8],
    my_id: &str,
    my_name: &str,
    session_id: u64,
    version: &str,
    preferred_codec: VideoCodec,
    max_fps: u32,
    image_quality: u32,
    scene_policy: u32,
    fps_mode: u32,
    max_bitrate_kbps: u32,
    disable_audio: bool,
) -> Vec<u8> {
    let mut dec = WireWriter::new();
    dec.push_u32(1, 1); // ability_vp9
    dec.push_u32(2, 1); // ability_h264
    dec.push_u32(3, 1); // ability_h265
    let prefer_num = match preferred_codec {
        VideoCodec::Vp9 => 1,
        VideoCodec::H264 => 2,
        VideoCodec::H265 => 3,
        VideoCodec::Vp8 => 4,
        VideoCodec::Av1 => 5,
    };
    dec.push_u32(4, prefer_num);
    dec.push_u32(6, 1); // ability_av1

    let mut opt = WireWriter::new();
    if image_quality > 0 {
        opt.push_u32(1, image_quality);
    }
    opt.push_u32(3, 2); // show_remote_cursor = Yes
    if disable_audio {
        opt.push_u32(7, 2); // disable_audio = Yes
    }
    opt.push_bytes(10, &dec.into_bytes());
    if max_fps > 0 {
        opt.push_u32(11, max_fps);
    }
    if fps_mode > 0 {
        opt.push_u32(40, fps_mode); // OPTION_FPS_MODE_FIELD (1=VFR, 2=CFR)
    }
    if max_bitrate_kbps > 0 {
        opt.push_u32(41, max_bitrate_kbps); // OPTION_MAX_BITRATE_KBPS_FIELD
    }
    if scene_policy > 0 {
        opt.push_u32(44, scene_policy); // OPTION_SCENE_POLICY_FIELD
    }
    opt.push_u32(59, 1); // OPTION_FRAME_PACING_FIELD = OFF (lowest latency on mobile)
    opt.push_u32(64, 2); // OPTION_ALLOW_8BIT_FALLBACK_FIELD = allow 8-bit NV12 for mobile HW decode

    let mut lr = WireWriter::new();
    lr.push_string(1, peer_id);
    lr.push_bytes(2, password_hash);
    lr.push_string(4, my_id);
    lr.push_string(5, my_name);
    lr.push_bytes(6, &opt.into_bytes());
    if session_id != 0 {
        lr.push_tag(10, WIRE_VARINT);
        lr.push_varint(session_id);
    }
    lr.push_string(11, version);
    lr.push_string(13, "Android");

    let mut env = WireWriter::new();
    env.push_bytes(7, &lr.into_bytes());
    env.into_bytes()
}

pub fn encode_test_delay_message(msg: &TestDelayMsg) -> Vec<u8> {
    let mut inner = WireWriter::new();
    if msg.time != 0 {
        inner.push_tag(1, WIRE_VARINT);
        inner.push_varint(msg.time as u64);
    }
    inner.push_bool(2, msg.from_client);
    inner.push_u32(3, msg.last_delay);
    inner.push_u32(4, msg.target_bitrate);

    let mut env = WireWriter::new();
    env.push_message(5, &inner.into_bytes());
    env.into_bytes()
}

pub fn encode_mouse_event(mask: i32, x: i32, y: i32, modifiers: &[u32]) -> Vec<u8> {
    let mut inner = WireWriter::new();
    if mask != 0 {
        inner.push_tag(1, WIRE_VARINT);
        inner.push_varint(mask as u32 as u64);
    }
    inner.push_sint32(2, x);
    inner.push_sint32(3, y);
    for &m in modifiers {
        inner.push_u32(4, m);
    }
    let mut env = WireWriter::new();
    env.push_message(10, &inner.into_bytes());
    env.into_bytes()
}

pub fn encode_key_event(
    down: bool,
    press: bool,
    control_key: Option<u32>,
    chr: Option<u32>,
    unicode: Option<u32>,
    seq: Option<&str>,
    modifiers: &[u32],
) -> Vec<u8> {
    let mut inner = WireWriter::new();
    inner.push_bool(1, down);
    inner.push_bool(2, press);
    if let Some(ck) = control_key {
        inner.push_u32(3, ck);
    } else if let Some(c) = chr {
        inner.push_u32(4, c);
    } else if let Some(u) = unicode {
        inner.push_u32(5, u);
    } else if let Some(s) = seq {
        inner.push_string(6, s);
    }
    for &m in modifiers {
        inner.push_u32(8, m);
    }
    let mut env = WireWriter::new();
    env.push_message(15, &inner.into_bytes());
    env.into_bytes()
}

pub fn encode_refresh_video(display: Option<i32>) -> Vec<u8> {
    let mut misc = WireWriter::new();
    match display {
        Some(idx) => {
            misc.push_tag(31, WIRE_VARINT);
            misc.push_varint(idx as u32 as u64);
        }
        None => {
            misc.push_bool(10, true);
        }
    }
    let mut env = WireWriter::new();
    env.push_message(19, &misc.into_bytes());
    env.into_bytes()
}

pub fn encode_switch_display(display: i32) -> Vec<u8> {
    let mut sw = WireWriter::new();
    sw.push_tag(1, WIRE_VARINT);
    sw.push_varint(display as u32 as u64);

    let mut misc = WireWriter::new();
    misc.push_message(5, &sw.into_bytes());

    let mut env = WireWriter::new();
    env.push_message(19, &misc.into_bytes());
    env.into_bytes()
}

pub fn encode_gamepad_payload(payload: &[u8; 16]) -> Vec<u8> {
    let mut env = WireWriter::new();
    env.push_bytes(45, payload);
    env.into_bytes()
}

pub fn encode_option_message(
    image_quality: Option<u32>,
    custom_fps: Option<u32>,
    disable_audio: Option<bool>,
    scene_policy: Option<u32>,
    fps_mode: Option<u32>,
    max_bitrate_kbps: Option<u32>,
) -> Vec<u8> {
    let mut opt = WireWriter::new();
    if let Some(q) = image_quality {
        opt.push_u32(1, q);
    }
    if let Some(mute) = disable_audio {
        opt.push_u32(7, if mute { 2 } else { 1 });
    }
    if let Some(fps) = custom_fps {
        opt.push_u32(11, fps);
    }
    if let Some(mode) = fps_mode {
        opt.push_u32(40, mode);
    }
    if let Some(kbps) = max_bitrate_kbps {
        opt.push_u32(41, kbps);
    }
    if let Some(scene) = scene_policy {
        opt.push_u32(44, scene);
        opt.push_u32(59, 1); // mobile: lowest latency (no ClientPhasePacer)
        opt.push_u32(64, 2); // mobile: allow 8-bit NV12 for HW MediaCodec
    }
    let mut misc = WireWriter::new();
    misc.push_message(7, &opt.into_bytes());

    let mut env = WireWriter::new();
    env.push_message(19, &misc.into_bytes());
    env.into_bytes()
}

pub fn encode_clipboard_text(text: &str) -> Vec<u8> {
    let mut cb = WireWriter::new();
    cb.push_bytes(2, text.as_bytes());

    let mut env = WireWriter::new();
    env.push_message(16, &cb.into_bytes());
    env.into_bytes()
}

pub fn decode_session_message(
    bytes: &[u8],
    transport: TransportKind,
    secured: bool,
) -> Option<SessionInbound> {
    let mut r = WireReader::new(bytes);
    while let Some((field, wt)) = r.read_tag() {
        match (field, wt) {
            (3, WIRE_LEN) => {
                let raw = r.read_bytes()?;
                let mut sr = WireReader::new(raw);
                while let Some((sf, swt)) = sr.read_tag() {
                    if sf == 1 && swt == WIRE_LEN {
                        return Some(SessionInbound::SignedId(sr.read_bytes()?.to_vec()));
                    }
                    sr.skip_field(swt)?;
                }
                return Some(SessionInbound::SignedId(Vec::new()));
            }
            (5, WIRE_LEN) => {
                let raw = r.read_bytes()?;
                return Some(SessionInbound::TestDelay(decode_test_delay(raw)));
            }
            (6, WIRE_LEN) => {
                let raw = r.read_bytes()?;
                return Some(SessionInbound::VideoFrames(decode_video_frame(raw)));
            }
            (8, WIRE_LEN) => {
                let raw = r.read_bytes()?;
                if let Some(lr) = decode_login_response(raw, transport, secured) {
                    return Some(SessionInbound::LoginResponse(lr));
                }
            }
            (9, WIRE_LEN) => {
                let raw = r.read_bytes()?;
                return Some(SessionInbound::Hash(decode_hash(raw)));
            }
            (11, WIRE_LEN) => {
                let raw = r.read_bytes()?;
                let mut ar = WireReader::new(raw);
                while let Some((af, awt)) = ar.read_tag() {
                    if af == 1 && awt == WIRE_LEN {
                        return Some(SessionInbound::AudioFrame(ar.read_bytes()?.to_vec()));
                    }
                    ar.skip_field(awt)?;
                }
                return Some(SessionInbound::AudioFrame(Vec::new()));
            }
            (16, WIRE_LEN) => {
                let raw = r.read_bytes()?;
                if let Some(text) = decode_clipboard(raw) {
                    return Some(SessionInbound::Clipboard(text));
                }
                return Some(SessionInbound::Ignored);
            }
            (19, WIRE_LEN) => {
                let raw = r.read_bytes()?;
                if let Some(m) = decode_misc(raw) {
                    return Some(m);
                }
                return Some(SessionInbound::Ignored);
            }
            (28, WIRE_LEN) => {
                let raw = r.read_bytes()?;
                let mut mr = WireReader::new(raw);
                while let Some((mf, mwt)) = mr.read_tag() {
                    if mf == 1 && mwt == WIRE_LEN {
                        if let Some(item) = mr.read_bytes() {
                            if let Some(text) = decode_clipboard(item) {
                                return Some(SessionInbound::Clipboard(text));
                            }
                        }
                    } else if mr.skip_field(mwt).is_none() {
                        break;
                    }
                }
                return Some(SessionInbound::Ignored);
            }
            _ => {
                r.skip_field(wt)?;
                return Some(SessionInbound::Ignored);
            }
        }
    }
    None
}

fn decode_hash(bytes: &[u8]) -> HashMsg {
    let mut r = WireReader::new(bytes);
    let mut out = HashMsg {
        salt: String::new(),
        challenge: String::new(),
    };
    while let Some((f, wt)) = r.read_tag() {
        match (f, wt) {
            (1, WIRE_LEN) => {
                if let Some(b) = r.read_bytes() {
                    out.salt = String::from_utf8_lossy(b).into_owned();
                }
            }
            (2, WIRE_LEN) => {
                if let Some(b) = r.read_bytes() {
                    out.challenge = String::from_utf8_lossy(b).into_owned();
                }
            }
            _ => {
                if r.skip_field(wt).is_none() {
                    break;
                }
            }
        }
    }
    out
}

fn decode_test_delay(bytes: &[u8]) -> TestDelayMsg {
    let mut r = WireReader::new(bytes);
    let mut out = TestDelayMsg {
        time: 0,
        from_client: false,
        last_delay: 0,
        target_bitrate: 0,
    };
    while let Some((f, wt)) = r.read_tag() {
        match (f, wt) {
            (1, WIRE_VARINT) => {
                if let Some(v) = r.read_varint() {
                    out.time = v as i64;
                }
            }
            (2, WIRE_VARINT) => {
                if let Some(v) = r.read_varint() {
                    out.from_client = v != 0;
                }
            }
            (3, WIRE_VARINT) => {
                if let Some(v) = r.read_varint() {
                    out.last_delay = v as u32;
                }
            }
            (4, WIRE_VARINT) => {
                if let Some(v) = r.read_varint() {
                    out.target_bitrate = v as u32;
                }
            }
            _ => {
                if r.skip_field(wt).is_none() {
                    break;
                }
            }
        }
    }
    out
}

fn decode_login_response(
    bytes: &[u8],
    transport: TransportKind,
    secured: bool,
) -> Option<LoginResultMsg> {
    let mut r = WireReader::new(bytes);
    while let Some((f, wt)) = r.read_tag() {
        match (f, wt) {
            (1, WIRE_LEN) => {
                let err = String::from_utf8_lossy(r.read_bytes()?).into_owned();
                return Some(LoginResultMsg::Error(err));
            }
            (2, WIRE_LEN) => {
                let pi_bytes = r.read_bytes()?;
                return Some(LoginResultMsg::PeerInfo(decode_peer_info(
                    pi_bytes, transport, secured,
                )));
            }
            _ => {
                r.skip_field(wt)?;
            }
        }
    }
    None
}

fn decode_peer_info(bytes: &[u8], transport: TransportKind, secured: bool) -> RemotePeerInfo {
    let mut r = WireReader::new(bytes);
    let mut out = RemotePeerInfo {
        username: String::new(),
        hostname: String::new(),
        platform: String::new(),
        version: String::new(),
        displays: Vec::new(),
        current_display: 0,
        transport,
        secured,
    };
    while let Some((f, wt)) = r.read_tag() {
        match (f, wt) {
            (1, WIRE_LEN) => {
                if let Some(b) = r.read_bytes() {
                    out.username = String::from_utf8_lossy(b).into_owned();
                }
            }
            (2, WIRE_LEN) => {
                if let Some(b) = r.read_bytes() {
                    out.hostname = String::from_utf8_lossy(b).into_owned();
                }
            }
            (3, WIRE_LEN) => {
                if let Some(b) = r.read_bytes() {
                    out.platform = String::from_utf8_lossy(b).into_owned();
                }
            }
            (4, WIRE_LEN) => {
                if let Some(b) = r.read_bytes() {
                    out.displays.push(decode_display_info(b));
                }
            }
            (5, WIRE_VARINT) => {
                if let Some(v) = r.read_varint() {
                    out.current_display = v as i32;
                }
            }
            (7, WIRE_LEN) => {
                if let Some(b) = r.read_bytes() {
                    out.version = String::from_utf8_lossy(b).into_owned();
                }
            }
            _ => {
                if r.skip_field(wt).is_none() {
                    break;
                }
            }
        }
    }
    out
}

fn decode_display_info(bytes: &[u8]) -> RemoteDisplay {
    let mut r = WireReader::new(bytes);
    let mut out = RemoteDisplay {
        x: 0,
        y: 0,
        width: 0,
        height: 0,
        name: String::new(),
        online: false,
        cursor_embedded: false,
    };
    while let Some((f, wt)) = r.read_tag() {
        match (f, wt) {
            (1, WIRE_VARINT) => {
                if let Some(v) = r.read_varint() {
                    out.x = decode_zigzag_i32(v);
                }
            }
            (2, WIRE_VARINT) => {
                if let Some(v) = r.read_varint() {
                    out.y = decode_zigzag_i32(v);
                }
            }
            (3, WIRE_VARINT) => {
                if let Some(v) = r.read_varint() {
                    out.width = v as i32;
                }
            }
            (4, WIRE_VARINT) => {
                if let Some(v) = r.read_varint() {
                    out.height = v as i32;
                }
            }
            (5, WIRE_LEN) => {
                if let Some(b) = r.read_bytes() {
                    out.name = String::from_utf8_lossy(b).into_owned();
                }
            }
            (6, WIRE_VARINT) => {
                if let Some(v) = r.read_varint() {
                    out.online = v != 0;
                }
            }
            (7, WIRE_VARINT) => {
                if let Some(v) = r.read_varint() {
                    out.cursor_embedded = v != 0;
                }
            }
            _ => {
                if r.skip_field(wt).is_none() {
                    break;
                }
            }
        }
    }
    out
}

fn decode_video_frame(bytes: &[u8]) -> Vec<EncodedFrame> {
    let mut r = WireReader::new(bytes);
    let mut display = 0i32;
    let mut groups: Vec<(VideoCodec, &[u8])> = Vec::new();
    while let Some((f, wt)) = r.read_tag() {
        match (f, wt) {
            (6, WIRE_LEN) => {
                if let Some(b) = r.read_bytes() {
                    groups.push((VideoCodec::Vp9, b));
                }
            }
            (10, WIRE_LEN) => {
                if let Some(b) = r.read_bytes() {
                    groups.push((VideoCodec::H264, b));
                }
            }
            (11, WIRE_LEN) => {
                if let Some(b) = r.read_bytes() {
                    groups.push((VideoCodec::H265, b));
                }
            }
            (12, WIRE_LEN) => {
                if let Some(b) = r.read_bytes() {
                    groups.push((VideoCodec::Vp8, b));
                }
            }
            (13, WIRE_LEN) => {
                if let Some(b) = r.read_bytes() {
                    groups.push((VideoCodec::Av1, b));
                }
            }
            (14, WIRE_VARINT) => {
                if let Some(v) = r.read_varint() {
                    display = v as i32;
                }
            }
            _ => {
                if r.skip_field(wt).is_none() {
                    break;
                }
            }
        }
    }

    let mut out = Vec::new();
    for (codec, grp) in groups {
        let mut gr = WireReader::new(grp);
        while let Some((f, wt)) = gr.read_tag() {
            if f == 1 && wt == WIRE_LEN {
                if let Some(frame_raw) = gr.read_bytes() {
                    if let Some((data, keyframe, pts)) = decode_encoded_video_frame(frame_raw) {
                        out.push(EncodedFrame {
                            codec,
                            display,
                            keyframe,
                            pts,
                            data,
                        });
                    }
                }
            } else if gr.skip_field(wt).is_none() {
                break;
            }
        }
    }
    out
}

fn decode_encoded_video_frame(bytes: &[u8]) -> Option<(Vec<u8>, bool, i64)> {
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

fn decode_misc(bytes: &[u8]) -> Option<SessionInbound> {
    let mut r = WireReader::new(bytes);
    while let Some((f, wt)) = r.read_tag() {
        match (f, wt) {
            (8, WIRE_LEN) => {
                let af = r.read_bytes()?;
                let mut ar = WireReader::new(af);
                let mut sample_rate = 48_000;
                let mut channels = 2;
                while let Some((af_f, af_wt)) = ar.read_tag() {
                    match (af_f, af_wt) {
                        (1, WIRE_VARINT) => sample_rate = ar.read_varint()? as u32,
                        (2, WIRE_VARINT) => channels = ar.read_varint()? as u32,
                        _ => ar.skip_field(af_wt)?,
                    }
                }
                return Some(SessionInbound::AudioFormat {
                    sample_rate,
                    channels,
                });
            }
            (9, WIRE_LEN) => {
                let reason = String::from_utf8_lossy(r.read_bytes()?).into_owned();
                return Some(SessionInbound::CloseReason(reason));
            }
            _ => {
                r.skip_field(wt)?;
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_test_delay_encodes_oneof_tag_and_roundtrips() {
        let msg = TestDelayMsg {
            time: 0,
            from_client: false,
            last_delay: 0,
            target_bitrate: 0,
        };
        let encoded = encode_test_delay_message(&msg);
        assert_eq!(encoded, vec![0x2A, 0x00]);
        let decoded = decode_session_message(&encoded, TransportKind::Relay, true);
        assert!(matches!(decoded, Some(SessionInbound::TestDelay(_))));
    }

    #[test]
    fn clipboard_text_roundtrips() {
        let encoded = encode_clipboard_text("hello solunar 中文");
        let decoded = decode_session_message(&encoded, TransportKind::DirectIp, false);
        assert!(matches!(decoded, Some(SessionInbound::Clipboard(ref s)) if s == "hello solunar 中文"));
    }

    #[test]
    fn option_message_encodes_misc_wrapper() {
        let encoded = encode_option_message(Some(4), Some(120), Some(true), Some(4), Some(2), Some(50_000));
        assert!(!encoded.is_empty());
        assert_eq!(encoded[0], (19 << 3) | 2);
    }
}

fn decode_clipboard(bytes: &[u8]) -> Option<String> {
    let mut r = WireReader::new(bytes);
    let mut compress = false;
    let mut format: u32 = 0;
    let mut content: Option<&[u8]> = None;
    while let Some((f, wt)) = r.read_tag() {
        match (f, wt) {
            (1, WIRE_VARINT) => compress = r.read_varint()? != 0,
            (2, WIRE_LEN) => content = Some(r.read_bytes()?),
            (5, WIRE_VARINT) => format = r.read_varint()? as u32,
            _ => {
                if r.skip_field(wt).is_none() {
                    break;
                }
            }
        }
    }
    if compress || format != 0 {
        return None;
    }
    let raw = content?;
    if raw.is_empty() {
        return None;
    }
    std::str::from_utf8(raw).ok().map(|s| s.to_owned())
}
