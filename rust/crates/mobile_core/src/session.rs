//! Thread-safe mobile viewer session state machine and telemetry store.
//!
//! Strictly consumes `protocol_v06::kernel` through its decoupled
//! `ProtocolSessionHandle` (`KernelEvent` / `KernelCommand`) boundary.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use mobile_wire::{ControllerFrame, ScenePreset};
use protocol_v06::kernel::{
    EncodedFrame, KernelCommand, KernelEvent, KernelState, ProtocolConfig, RemoteDisplay,
    TransportKind as ProtoTransport, VideoCodec, DEFAULT_SIGNAL_SERVER,
};
use tokio::runtime::Runtime;
use tokio::sync::mpsc;

use crate::slnp_client::SlnpPacketizer;
use crate::transport::{KeyInput, PointerInput, TransportKind};

const MAX_VIDEO_QUEUE_FRAMES: usize = 8;
const MAX_AUDIO_QUEUE_FRAMES: usize = 32;

fn shared_runtime() -> &'static Runtime {
    static RT: OnceLock<Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .thread_name("sd-mobile-core")
            .build()
            .expect("failed to start mobile_core tokio runtime")
    })
}

/// Queries real-time online peer IDs over Solunar Signal v2 on the shared Tokio runtime.
pub fn query_online_peers_blocking(signal_server: &str, ids: &[String]) -> Vec<String> {
    if ids.is_empty() {
        return Vec::new();
    }
    let srv = signal_server.to_string();
    let list = ids.to_vec();
    shared_runtime()
        .block_on(async move { protocol_v06::query_online_peers(&srv, &list).await })
        .unwrap_or_default()
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionPhase {
    Idle = 0,
    Signaling = 1,
    Negotiating = 2,
    Connected = 3,
    Reconnecting = 4,
    Disconnected = 5,
}

#[derive(Clone, Debug)]
pub struct ConnectSpec {
    pub target_id_or_host: String,
    pub password: String,
    pub signal_server: String,
    pub scene: ScenePreset,
    pub direct_ip_only: bool,
    pub preferred_codec: u8,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TelemetrySnapshot {
    pub phase: u8,
    pub transport: u8,
    pub scene: u8,
    pub secured: u8,
    pub rtt_ms: f32,
    pub fps: f32,
    pub bitrate_mbps: f32,
    pub packet_loss_pct: f32,
    pub display_width: u32,
    pub display_height: u32,
    pub display_count: u8,
    pub current_display: i8,
}

impl Default for TelemetrySnapshot {
    fn default() -> Self {
        Self {
            phase: SessionPhase::Idle as u8,
            transport: TransportKind::SlnpDirect as u8,
            scene: ScenePreset::Balanced as u8,
            secured: 0,
            rtt_ms: 0.0,
            fps: 0.0,
            bitrate_mbps: 0.0,
            packet_loss_pct: 0.0,
            display_width: 0,
            display_height: 0,
            display_count: 0,
            current_display: 0,
        }
    }
}

struct LiveSessionState {
    phase: SessionPhase,
    transport_kind: TransportKind,
    scene: ScenePreset,
    secured: bool,
    rtt_ms: f32,
    fps: f32,
    bitrate_mbps: f32,
    displays: Vec<RemoteDisplay>,
    current_display: i32,
    remote_hostname: String,
    remote_platform: String,
    last_error: String,
    pending_clipboard: Option<String>,
    pending_notices: VecDeque<String>,
    video_queue: VecDeque<EncodedFrame>,
    audio_sample_rate: u32,
    audio_channels: u32,
    audio_queue: VecDeque<Vec<u8>>,
    window_start: Instant,
    window_frames: u32,
    window_bytes: usize,
    last_buttons: u8,
    pointer_events: u64,
    key_events: u64,
    gamepad_events: u64,
    _packetizer: SlnpPacketizer,
}

impl LiveSessionState {
    fn new(scene: ScenePreset, direct_ip_only: bool) -> Self {
        Self {
            phase: SessionPhase::Signaling,
            transport_kind: if direct_ip_only {
                TransportKind::TcpDirect
            } else {
                TransportKind::Relay
            },
            scene,
            secured: false,
            rtt_ms: 0.0,
            fps: 0.0,
            bitrate_mbps: 0.0,
            displays: Vec::new(),
            current_display: 0,
            remote_hostname: String::new(),
            remote_platform: String::new(),
            last_error: String::new(),
            pending_clipboard: None,
            pending_notices: VecDeque::with_capacity(8),
            video_queue: VecDeque::with_capacity(MAX_VIDEO_QUEUE_FRAMES),
            audio_sample_rate: 48_000,
            audio_channels: 2,
            audio_queue: VecDeque::with_capacity(MAX_AUDIO_QUEUE_FRAMES),
            window_start: Instant::now(),
            window_frames: 0,
            window_bytes: 0,
            last_buttons: 0,
            pointer_events: 0,
            key_events: 0,
            gamepad_events: 0,
            _packetizer: SlnpPacketizer::new(),
        }
    }

    fn active_display(&self) -> Option<&RemoteDisplay> {
        self.displays
            .get(self.current_display.max(0) as usize)
            .or_else(|| self.displays.first())
    }

    fn push_video_frame(&mut self, frame: EncodedFrame) {
        self.window_frames = self.window_frames.saturating_add(1);
        self.window_bytes = self.window_bytes.saturating_add(frame.data.len());
        let elapsed = self.window_start.elapsed().as_secs_f32();
        if elapsed >= 0.5 {
            self.fps = self.window_frames as f32 / elapsed;
            self.bitrate_mbps = (self.window_bytes as f32 * 8.0) / (elapsed * 1_000_000.0);
            self.window_start = Instant::now();
            self.window_frames = 0;
            self.window_bytes = 0;
        }

        if frame.keyframe && !self.video_queue.is_empty() {
            // Fresh IDR keyframe supersedes any queued stale frames for minimal latency.
            self.video_queue.clear();
        } else if self.video_queue.len() >= MAX_VIDEO_QUEUE_FRAMES {
            // Drop oldest non-keyframe first to preserve decode continuity under backpressure.
            if let Some(pos) = self.video_queue.iter().position(|f| !f.keyframe) {
                self.video_queue.remove(pos);
            } else {
                self.video_queue.pop_front();
            }
        }
        self.video_queue.push_back(frame);
    }

    fn push_audio_frame(&mut self, data: Vec<u8>) {
        if data.is_empty() {
            return;
        }
        if self.audio_queue.len() >= MAX_AUDIO_QUEUE_FRAMES {
            self.audio_queue.pop_front();
        }
        self.audio_queue.push_back(data);
    }

    fn telemetry(&self) -> TelemetrySnapshot {
        let (display_width, display_height) = self
            .active_display()
            .map(|d| (d.width.max(0) as u32, d.height.max(0) as u32))
            .unwrap_or((0, 0));

        TelemetrySnapshot {
            phase: self.phase as u8,
            transport: self.transport_kind as u8,
            scene: self.scene as u8,
            secured: u8::from(self.secured),
            rtt_ms: self.rtt_ms,
            fps: self.fps,
            bitrate_mbps: self.bitrate_mbps,
            packet_loss_pct: 0.0,
            display_width,
            display_height,
            display_count: self.displays.len().min(u8::MAX as usize) as u8,
            current_display: self.current_display.clamp(i8::MIN as i32, i8::MAX as i32) as i8,
        }
    }
}

pub struct ManagedSession {
    state: Arc<Mutex<LiveSessionState>>,
    cmd_tx: Option<mpsc::UnboundedSender<KernelCommand>>,
}

impl ManagedSession {
    fn spawn_live(spec: ConnectSpec) -> Self {
        let state = Arc::new(Mutex::new(LiveSessionState::new(
            spec.scene,
            spec.direct_ip_only,
        )));

        let mut cfg = ProtocolConfig::new(&spec.target_id_or_host, &spec.password);
        if !spec.signal_server.trim().is_empty() {
            cfg.signal_server = spec.signal_server.trim().to_string();
        } else {
            cfg.signal_server = DEFAULT_SIGNAL_SERVER.to_string();
        }
        cfg.preferred_codec = match spec.preferred_codec {
            2 => VideoCodec::H265,
            3 => VideoCodec::Av1,
            _ => VideoCodec::H264,
        };
        let profile = spec.scene.profile();
        cfg.max_fps = profile.custom_fps;
        cfg.image_quality = profile.image_quality;
        cfg.scene_policy = spec.scene as u32;
        cfg.fps_mode = profile.fps_mode;
        cfg.max_bitrate_kbps = profile.max_bitrate_kbps;

        let rt = shared_runtime();
        let handle = {
            let _guard = rt.enter();
            protocol_v06::spawn_session(cfg)
        };
        let cmd_tx = handle.cmd_tx;
        let mut evt_rx = handle.evt_rx;
        let state_bg = Arc::clone(&state);

        rt.spawn(async move {
            while let Some(evt) = evt_rx.recv().await {
                let mut guard = state_bg.lock().expect("session state poisoned");
                match evt {
                    KernelEvent::StateChanged(ks) => {
                        guard.phase = match ks {
                            KernelState::Connecting => SessionPhase::Signaling,
                            KernelState::Handshaking | KernelState::Authenticating => {
                                SessionPhase::Negotiating
                            }
                            KernelState::Streaming => SessionPhase::Connected,
                            KernelState::Disconnected => SessionPhase::Disconnected,
                        };
                    }
                    KernelEvent::Connected(info) => {
                        guard.phase = SessionPhase::Connected;
                        guard.secured = info.secured;
                        guard.transport_kind = match info.transport {
                            ProtoTransport::DirectUdpKcp => TransportKind::SlnpDirect,
                            ProtoTransport::DirectIp | ProtoTransport::DirectTcp => {
                                TransportKind::TcpDirect
                            }
                            ProtoTransport::Relay => TransportKind::Relay,
                        };
                        guard.remote_hostname = info.hostname;
                        guard.remote_platform = info.platform;
                        guard.displays = info.displays;
                        guard.current_display = info.current_display;
                        guard.last_error.clear();
                    }
                    KernelEvent::VideoFrame(frame) => {
                        if frame.display == guard.current_display {
                            guard.push_video_frame(frame);
                        }
                    }
                    KernelEvent::AudioFormat {
                        sample_rate,
                        channels,
                    } => {
                        if sample_rate > 0 {
                            guard.audio_sample_rate = sample_rate;
                        }
                        if channels > 0 {
                            guard.audio_channels = channels;
                        }
                    }
                    KernelEvent::AudioFrame(data) => {
                        guard.push_audio_frame(data);
                    }
                    KernelEvent::Clipboard(text) => {
                        if !text.is_empty() {
                            guard.pending_clipboard = Some(text);
                        }
                    }
                    KernelEvent::DelayTelemetry { rtt_ms } => {
                        guard.rtt_ms = rtt_ms as f32;
                    }
                    KernelEvent::BackNotification {
                        privacy_state,
                        block_input_state,
                    } => {
                        let code = match (privacy_state, block_input_state) {
                            (2, _) => Some("prv_other"),
                            (3, _) => Some("prv_unsupported"),
                            (4, _) => Some("prv_on"),
                            (5, _) => Some("prv_denied"),
                            (6 | 7, _) => Some("prv_failed"),
                            (8, _) => Some("prv_off"),
                            (9, _) => Some("prv_off_peer"),
                            (10 | 11, _) => Some("prv_off_failed"),
                            (_, 2) => Some("blk_on"),
                            (_, 3) => Some("blk_failed"),
                            (_, 4) => Some("blk_off"),
                            (_, 5) => Some("blk_off_failed"),
                            _ => None,
                        };
                        if let Some(c) = code {
                            if guard.pending_notices.len() >= 8 {
                                guard.pending_notices.pop_front();
                            }
                            guard.pending_notices.push_back(c.to_owned());
                        }
                    }
                    KernelEvent::CloseReason(reason) => {
                        guard.last_error = reason;
                        guard.phase = SessionPhase::Disconnected;
                    }
                    KernelEvent::Error(err) => {
                        guard.last_error = err;
                        guard.phase = SessionPhase::Disconnected;
                    }
                }
            }
            let mut guard = state_bg.lock().expect("session state poisoned");
            guard.phase = SessionPhase::Disconnected;
        });

        Self {
            state,
            cmd_tx: Some(cmd_tx),
        }
    }

    #[cfg(test)]
    fn new_offline_stub(spec: ConnectSpec) -> Self {
        let mut st = LiveSessionState::new(spec.scene, spec.direct_ip_only);
        st.phase = SessionPhase::Connected;
        st.remote_hostname = "studio-host".into();
        st.remote_platform = "macOS".into();
        st.displays.push(RemoteDisplay {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
            name: "0".into(),
            online: true,
            cursor_embedded: false,
        });
        Self {
            state: Arc::new(Mutex::new(st)),
            cmd_tx: None,
        }
    }

    fn close(&self) {
        if let Some(tx) = &self.cmd_tx {
            let _ = tx.send(KernelCommand::Close);
        }
        if let Ok(mut guard) = self.state.lock() {
            guard.phase = SessionPhase::Disconnected;
            guard.video_queue.clear();
            guard.audio_queue.clear();
        }
    }
}

pub struct SessionRegistry {
    next_id: AtomicU64,
    sessions: Mutex<HashMap<u64, ManagedSession>>,
}

impl SessionRegistry {
    pub fn global() -> &'static Self {
        static INSTANCE: OnceLock<SessionRegistry> = OnceLock::new();
        INSTANCE.get_or_init(|| Self {
            next_id: AtomicU64::new(1),
            sessions: Mutex::new(HashMap::new()),
        })
    }

    pub fn open(&self, spec: ConnectSpec) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let session = ManagedSession::spawn_live(spec);
        let mut map = self.sessions.lock().expect("session registry poisoned");
        map.insert(id, session);
        id
    }

    #[cfg(test)]
    pub fn open_offline_stub(&self, spec: ConnectSpec) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let session = ManagedSession::new_offline_stub(spec);
        let mut map = self.sessions.lock().expect("session registry poisoned");
        map.insert(id, session);
        id
    }

    pub fn close(&self, id: u64) -> bool {
        let session = {
            let mut map = self.sessions.lock().expect("session registry poisoned");
            map.remove(&id)
        };
        if let Some(s) = session {
            s.close();
            true
        } else {
            false
        }
    }

    pub fn set_scene(&self, id: u64, preset: ScenePreset) -> bool {
        let map = self.sessions.lock().expect("session registry poisoned");
        let Some(session) = map.get(&id) else {
            return false;
        };
        let display = {
            let mut guard = session.state.lock().expect("session state poisoned");
            guard.scene = preset;
            guard.current_display
        };
        let profile = preset.profile();
        if let Some(tx) = &session.cmd_tx {
            let _ = tx.send(KernelCommand::UpdateOptions {
                image_quality: Some(profile.image_quality),
                custom_fps: Some(profile.custom_fps),
                disable_audio: None,
                scene_policy: Some(preset as u32),
                fps_mode: Some(profile.fps_mode),
                max_bitrate_kbps: Some(profile.max_bitrate_kbps),
                lock_after_session_end: None,
                block_input: None,
                mute_remote_speakers: None,
            });
            let _ = tx.send(KernelCommand::RefreshVideo(Some(display)));
        }
        true
    }

    pub fn set_audio_muted(&self, id: u64, muted: bool) -> bool {
        let map = self.sessions.lock().expect("session registry poisoned");
        let Some(session) = map.get(&id) else {
            return false;
        };
        if let Some(tx) = &session.cmd_tx {
            let _ = tx.send(KernelCommand::UpdateOptions {
                image_quality: None,
                custom_fps: None,
                disable_audio: Some(muted),
                scene_policy: None,
                fps_mode: None,
                max_bitrate_kbps: None,
                lock_after_session_end: None,
                block_input: None,
                mute_remote_speakers: None,
            });
        }
        true
    }

    pub fn set_privacy_mode(&self, id: u64, on: bool) -> bool {
        let map = self.sessions.lock().expect("session registry poisoned");
        let Some(session) = map.get(&id) else {
            return false;
        };
        if let Some(tx) = &session.cmd_tx {
            let _ = tx.send(KernelCommand::TogglePrivacyMode(on));
        }
        true
    }

    pub fn set_lock_after_end(&self, id: u64, enabled: bool) -> bool {
        let map = self.sessions.lock().expect("session registry poisoned");
        let Some(session) = map.get(&id) else {
            return false;
        };
        if let Some(tx) = &session.cmd_tx {
            let _ = tx.send(KernelCommand::UpdateOptions {
                image_quality: None,
                custom_fps: None,
                disable_audio: None,
                scene_policy: None,
                fps_mode: None,
                max_bitrate_kbps: None,
                lock_after_session_end: Some(enabled),
                block_input: None,
                mute_remote_speakers: None,
            });
        }
        true
    }

    pub fn set_block_input(&self, id: u64, enabled: bool) -> bool {
        let map = self.sessions.lock().expect("session registry poisoned");
        let Some(session) = map.get(&id) else {
            return false;
        };
        if let Some(tx) = &session.cmd_tx {
            let _ = tx.send(KernelCommand::UpdateOptions {
                image_quality: None,
                custom_fps: None,
                disable_audio: None,
                scene_policy: None,
                fps_mode: None,
                max_bitrate_kbps: None,
                lock_after_session_end: None,
                block_input: Some(enabled),
                mute_remote_speakers: None,
            });
        }
        true
    }

    pub fn set_mute_remote_speakers(&self, id: u64, muted: bool) -> bool {
        let map = self.sessions.lock().expect("session registry poisoned");
        let Some(session) = map.get(&id) else {
            return false;
        };
        if let Some(tx) = &session.cmd_tx {
            let _ = tx.send(KernelCommand::UpdateOptions {
                image_quality: None,
                custom_fps: None,
                disable_audio: None,
                scene_policy: None,
                fps_mode: None,
                max_bitrate_kbps: None,
                lock_after_session_end: None,
                block_input: None,
                mute_remote_speakers: Some(muted),
            });
        }
        true
    }

    pub fn restart_remote_device(&self, id: u64) -> bool {
        let map = self.sessions.lock().expect("session registry poisoned");
        let Some(session) = map.get(&id) else {
            return false;
        };
        if let Some(tx) = &session.cmd_tx {
            let _ = tx.send(KernelCommand::RestartRemoteDevice);
        }
        true
    }

    pub fn poll_notice(&self, id: u64) -> Option<String> {
        let map = self.sessions.lock().expect("session registry poisoned");
        let session = map.get(&id)?;
        let mut guard = session.state.lock().ok()?;
        guard.pending_notices.pop_front()
    }

    pub fn send_clipboard(&self, id: u64, text: &str) -> bool {
        if text.is_empty() || text.len() > 262_144 {
            return false;
        }
        let map = self.sessions.lock().expect("session registry poisoned");
        let Some(session) = map.get(&id) else {
            return false;
        };
        if let Some(tx) = &session.cmd_tx {
            let _ = tx.send(KernelCommand::SendClipboard(text.to_owned()));
        }
        true
    }

    pub fn poll_clipboard(&self, id: u64) -> Option<String> {
        let map = self.sessions.lock().expect("session registry poisoned");
        let session = map.get(&id)?;
        let mut guard = session.state.lock().ok()?;
        guard.pending_clipboard.take()
    }

    pub fn switch_display(&self, id: u64, display_idx: i32) -> bool {
        let map = self.sessions.lock().expect("session registry poisoned");
        let Some(session) = map.get(&id) else {
            return false;
        };
        {
            let mut guard = session.state.lock().expect("session state poisoned");
            guard.current_display = display_idx;
            guard.video_queue.clear();
        }
        if let Some(tx) = &session.cmd_tx {
            let _ = tx.send(KernelCommand::SwitchDisplay(display_idx));
        }
        true
    }

    pub fn refresh_video(&self, id: u64) -> bool {
        let map = self.sessions.lock().expect("session registry poisoned");
        let Some(session) = map.get(&id) else {
            return false;
        };
        let display = session
            .state
            .lock()
            .map(|g| g.current_display)
            .unwrap_or(0);
        if let Some(tx) = &session.cmd_tx {
            let _ = tx.send(KernelCommand::RefreshVideo(Some(display)));
        }
        true
    }

    pub fn record_pointer(&self, id: u64, input: PointerInput) -> bool {
        let map = self.sessions.lock().expect("session registry poisoned");
        let Some(session) = map.get(&id) else {
            return false;
        };
        let (x, y, prev_buttons) = {
            let mut guard = session.state.lock().expect("session state poisoned");
            guard.pointer_events += 1;
            let (ox, oy, w, h) = guard
                .active_display()
                .map(|d| (d.x, d.y, d.width.max(1), d.height.max(1)))
                .unwrap_or((0, 0, 1920, 1080));
            let px = ox + (input.norm_x.clamp(0.0, 1.0) * w as f32).round() as i32;
            let py = oy + (input.norm_y.clamp(0.0, 1.0) * h as f32).round() as i32;
            let prev = guard.last_buttons;
            guard.last_buttons = input.buttons;
            (px, py, prev)
        };

        if let Some(tx) = &session.cmd_tx {
            if input.wheel_y != 0 {
                let _ = tx.send(KernelCommand::Mouse {
                    mask: 3, // wheel
                    x: 0,
                    y: input.wheel_y as i32,
                    modifiers: Vec::new(),
                });
            } else {
                let pressed = input.buttons & !prev_buttons;
                let released = prev_buttons & !input.buttons;
                if pressed != 0 {
                    // Protocol A MOUSE_TYPE_DOWN ignores (x, y) on desktop hosts;
                    // always move the cursor to (x, y) first so direct-touch taps land accurately.
                    let _ = tx.send(KernelCommand::Mouse {
                        mask: 0,
                        x,
                        y,
                        modifiers: Vec::new(),
                    });
                    let _ = tx.send(KernelCommand::Mouse {
                        mask: ((pressed as i32) << 3) | 1,
                        x,
                        y,
                        modifiers: Vec::new(),
                    });
                } else if released != 0 {
                    let _ = tx.send(KernelCommand::Mouse {
                        mask: 0,
                        x,
                        y,
                        modifiers: Vec::new(),
                    });
                    let _ = tx.send(KernelCommand::Mouse {
                        mask: ((released as i32) << 3) | 2,
                        x,
                        y,
                        modifiers: Vec::new(),
                    });
                } else {
                    let _ = tx.send(KernelCommand::Mouse {
                        mask: 0,
                        x,
                        y,
                        modifiers: Vec::new(),
                    });
                }
            }
        }
        true
    }

    pub fn record_key(&self, id: u64, input: KeyInput) -> bool {
        let map = self.sessions.lock().expect("session registry poisoned");
        let Some(session) = map.get(&id) else {
            return false;
        };
        {
            let mut guard = session.state.lock().expect("session state poisoned");
            guard.key_events += 1;
        }
        if let Some(tx) = &session.cmd_tx {
            let mut mods = Vec::new();
            if (input.modifiers & 0x01) != 0 {
                mods.push(4); // ControlKey::Control
            }
            if (input.modifiers & 0x02) != 0 {
                mods.push(1); // ControlKey::Alt
            }
            if (input.modifiers & 0x04) != 0 {
                mods.push(29); // ControlKey::Shift
            }
            if (input.modifiers & 0x08) != 0 {
                mods.push(23); // ControlKey::Meta
            }
            let shift_down = (input.modifiers & 0x04) != 0;
            let (control_key, chr) = match vk_to_control_key(input.key_code) {
                Some(ck) => (Some(ck), None),
                None => {
                    let normalized = if !shift_down
                        && (0x41..=0x5A).contains(&input.key_code)
                    {
                        input.key_code + 32
                    } else {
                        input.key_code
                    };
                    (None, Some(normalized))
                }
            };
            let _ = tx.send(KernelCommand::Key {
                down: input.pressed,
                press: false,
                control_key,
                chr,
                unicode: None,
                seq: None,
                modifiers: mods,
            });
        }
        true
    }

    pub fn record_text(&self, id: u64, text: &str) -> bool {
        if text.is_empty() {
            return false;
        }
        let map = self.sessions.lock().expect("session registry poisoned");
        let Some(session) = map.get(&id) else {
            return false;
        };
        {
            let mut guard = session.state.lock().expect("session state poisoned");
            guard.key_events += 1;
        }
        if let Some(tx) = &session.cmd_tx {
            let _ = tx.send(KernelCommand::Key {
                down: false,
                press: true,
                control_key: None,
                chr: None,
                unicode: None,
                seq: Some(text.to_owned()),
                modifiers: Vec::new(),
            });
        }
        true
    }

    pub fn record_gamepad(&self, id: u64, frame: ControllerFrame) -> bool {
        let map = self.sessions.lock().expect("session registry poisoned");
        let Some(session) = map.get(&id) else {
            return false;
        };
        {
            let mut guard = session.state.lock().expect("session state poisoned");
            guard.gamepad_events += 1;
        }
        if let Some(tx) = &session.cmd_tx {
            let _ = tx.send(KernelCommand::Gamepad(frame.to_bytes()));
        }
        true
    }

    pub fn peek_video_codec(&self, id: u64) -> Option<VideoCodec> {
        let map = self.sessions.lock().expect("session registry poisoned");
        let session = map.get(&id)?;
        let guard = session.state.lock().expect("session state poisoned");
        guard.video_queue.front().map(|f| f.codec)
    }

    pub fn poll_video_frame(&self, id: u64) -> Option<EncodedFrame> {
        let map = self.sessions.lock().expect("session registry poisoned");
        let session = map.get(&id)?;
        let mut guard = session.state.lock().expect("session state poisoned");
        guard.video_queue.pop_front()
    }

    pub fn poll_audio_frame(&self, id: u64) -> Option<(u32, u32, Vec<u8>)> {
        let map = self.sessions.lock().expect("session registry poisoned");
        let session = map.get(&id)?;
        let mut guard = session.state.lock().expect("session state poisoned");
        let data = guard.audio_queue.pop_front()?;
        Some((guard.audio_sample_rate, guard.audio_channels, data))
    }

    pub fn peer_meta(&self, id: u64) -> Option<(String, String)> {
        let map = self.sessions.lock().expect("session registry poisoned");
        let session = map.get(&id)?;
        let guard = session.state.lock().expect("session state poisoned");
        if guard.remote_hostname.is_empty() && guard.remote_platform.is_empty() {
            None
        } else {
            Some((guard.remote_hostname.clone(), guard.remote_platform.clone()))
        }
    }

    pub fn last_error(&self, id: u64) -> Option<String> {
        let map = self.sessions.lock().expect("session registry poisoned");
        let session = map.get(&id)?;
        let guard = session.state.lock().expect("session state poisoned");
        if guard.last_error.is_empty() {
            None
        } else {
            Some(guard.last_error.clone())
        }
    }

    pub fn telemetry(&self, id: u64) -> Option<TelemetrySnapshot> {
        let map = self.sessions.lock().expect("session registry poisoned");
        map.get(&id)
            .map(|s| s.state.lock().expect("session state poisoned").telemetry())
    }
}

/// Maps mobile key codes (sent by Flutter's virtual keyboard / HUD and Android
/// `HardwareInputBridge`) to Protocol A `ControlKey` wire enum values.
///
/// Printable ASCII (`0x21..=0x7E`) is NEVER mapped here so lowercase letters
/// (`'p'..'z'`), punctuation (`'-'`, `'.'`, `','`, `'\''`, `'['`, `'\\'`), and
/// shortcut combinations (`Ctrl+V/Z/S/X`) always pass through as `chr`.
/// Non-ASCII-safe control keys (`PageUp..Delete`, `Meta`, `F1..F12`) use the
/// collision-free `0xE000 | vk` Private Use Area namespace.
fn vk_to_control_key(vk: u32) -> Option<u32> {
    let ck = match vk {
        0x08 => 2,  // Backspace
        0x09 => 31, // Tab
        0x0D => 27, // Return
        0x10 => 29, // Shift
        0x11 => 4,  // Control
        0x12 => 1,  // Alt
        0x14 => 3,  // CapsLock
        0x1B => 8,  // Escape
        0x20 => 30, // Space
        0xE021 => 26, // PageUp
        0xE022 => 25, // PageDown
        0xE023 => 7,  // End
        0xE024 => 21, // Home
        0xE025 => 22, // LeftArrow
        0xE026 => 32, // UpArrow
        0xE027 => 28, // RightArrow
        0xE028 => 6,  // DownArrow
        0xE02C => 57, // PrintScreen / Snapshot
        0xE02D => 58, // Insert
        0xE02E => 5,  // Delete
        0xE05B | 0xE05C => 23, // Meta (Win/Cmd)
        0xE070 => 9,  // F1
        0xE071 => 13, // F2
        0xE072 => 14, // F3
        0xE073 => 15, // F4
        0xE074 => 16, // F5
        0xE075 => 17, // F6
        0xE076 => 18, // F7
        0xE077 => 19, // F8
        0xE078 => 20, // F9
        0xE079 => 10, // F10
        0xE07A => 11, // F11
        0xE07B => 12, // F12
        0xF100 => 100, // Ctrl+Alt+Del
        0xF101 => 101, // LockScreen
        _ => return None,
    };
    Some(ck)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vk_maps_to_protocol_a_control_keys_without_ascii_collision() {
        assert_eq!(vk_to_control_key(0x11), Some(4)); // Control
        assert_eq!(vk_to_control_key(0x12), Some(1)); // Alt
        assert_eq!(vk_to_control_key(0x10), Some(29)); // Shift
        assert_eq!(vk_to_control_key(0xE05B), Some(23)); // Meta
        assert_eq!(vk_to_control_key(0x1B), Some(8)); // Escape
        assert_eq!(vk_to_control_key(0x20), Some(30)); // Space
        assert_eq!(vk_to_control_key(0xE074), Some(16)); // F5
        assert_eq!(vk_to_control_key(0xE02E), Some(5)); // Delete
        assert_eq!(vk_to_control_key(0xF100), Some(100)); // Ctrl+Alt+Del
        assert_eq!(vk_to_control_key(0xF101), Some(101)); // LockScreen
        // Every printable ASCII character (0x21..=0x7E) must remain `chr`
        for ch in 0x21u32..=0x7Eu32 {
            assert_eq!(vk_to_control_key(ch), None, "ASCII 0x{ch:02X} collided with ControlKey");
        }
    }

    #[test]
    fn session_lifecycle_and_scene_switch() {
        let reg = SessionRegistry::global();
        let id = reg.open_offline_stub(ConnectSpec {
            target_id_or_host: "192.168.1.20".into(),
            password: "secret".into(),
            signal_server: "192.168.1.10:21116".into(),
            scene: ScenePreset::Balanced,
            direct_ip_only: true,
            preferred_codec: 1,
        });
        let snap = reg.telemetry(id).expect("active session");
        assert_eq!(snap.phase, SessionPhase::Connected as u8);
        assert_eq!(snap.scene, ScenePreset::Balanced as u8);
        assert_eq!(snap.display_width, 1920);
        assert_eq!(snap.display_height, 1080);
        assert_eq!(
            reg.peer_meta(id),
            Some(("studio-host".into(), "macOS".into()))
        );

        assert!(reg.set_scene(id, ScenePreset::GamingLowLatency));
        let updated = reg.telemetry(id).expect("updated session");
        assert_eq!(updated.scene, ScenePreset::GamingLowLatency as u8);
        assert!(reg.record_text(id, "hello"));
        assert!(reg.record_gamepad(id, ControllerFrame::default()));
        assert!(reg.close(id));
        assert!(reg.telemetry(id).is_none());
    }
}
