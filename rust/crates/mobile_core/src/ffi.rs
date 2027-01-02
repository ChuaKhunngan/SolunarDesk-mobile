//! Clean C-ABI FFI surface for Dart `dart:ffi` bindings on Android.

use std::ffi::CStr;
use std::os::raw::c_char;

use mobile_wire::{ControllerFrame, ScenePreset};
use protocol_v06::kernel::VideoCodec;

use crate::session::{ConnectSpec, SessionRegistry, TelemetrySnapshot};
use crate::transport::{KeyInput, PointerInput};

#[repr(C)]
pub struct NativeVideoFrame {
    /// 1=H264, 2=H265, 3=AV1, 4=VP9, 5=VP8
    pub codec: u8,
    pub keyframe: u8,
    pub display: i16,
    pub pts: i64,
    pub data_ptr: *mut u8,
    pub data_len: usize,
}

#[repr(C)]
pub struct NativeAudioFrame {
    pub sample_rate: u32,
    pub channels: u32,
    pub data_ptr: *mut u8,
    pub data_len: usize,
}

#[no_mangle]
pub extern "C" fn sm_core_version() -> u32 {
    0x0100_0100 // v1.0.1 aligned with SolunarDesk Desktop 1.0.1
}

/// Opens a viewer session and returns a non-zero session handle (0 on invalid input).
///
/// # Safety
/// `target_utf8`, `password_utf8`, and `signal_utf8` must be valid NUL-terminated C strings or null.
#[no_mangle]
pub unsafe extern "C" fn sm_session_open(
    target_utf8: *const c_char,
    password_utf8: *const c_char,
    signal_utf8: *const c_char,
    scene_wire: u8,
    direct_ip_only: bool,
) -> u64 {
    sm_session_open_ex(
        target_utf8,
        password_utf8,
        signal_utf8,
        scene_wire,
        direct_ip_only,
        1,
    )
}

/// Extended session opener allowing platform-probed codec selection (1=H264, 2=H265, 3=AV1).
///
/// # Safety
/// `target_utf8`, `password_utf8`, and `signal_utf8` must be valid NUL-terminated C strings or null.
#[no_mangle]
pub unsafe extern "C" fn sm_session_open_ex(
    target_utf8: *const c_char,
    password_utf8: *const c_char,
    signal_utf8: *const c_char,
    scene_wire: u8,
    direct_ip_only: bool,
    preferred_codec: u8,
) -> u64 {
    if target_utf8.is_null() {
        return 0;
    }
    let target = match CStr::from_ptr(target_utf8).to_str() {
        Ok(s) if !s.trim().is_empty() => s.trim().to_owned(),
        _ => return 0,
    };
    let password = if password_utf8.is_null() {
        String::new()
    } else {
        CStr::from_ptr(password_utf8)
            .to_str()
            .unwrap_or_default()
            .to_owned()
    };
    let signal = if signal_utf8.is_null() {
        String::new()
    } else {
        CStr::from_ptr(signal_utf8)
            .to_str()
            .unwrap_or_default()
            .trim()
            .to_owned()
    };
    let scene = ScenePreset::from_wire(scene_wire).unwrap_or(ScenePreset::Balanced);
    SessionRegistry::global().open(ConnectSpec {
        target_id_or_host: target,
        password,
        signal_server: signal,
        scene,
        direct_ip_only,
        preferred_codec,
    })
}

#[no_mangle]
pub extern "C" fn sm_session_close(handle: u64) -> bool {
    SessionRegistry::global().close(handle)
}

#[no_mangle]
pub extern "C" fn sm_session_set_scene(handle: u64, scene_wire: u8) -> bool {
    let Some(preset) = ScenePreset::from_wire(scene_wire) else {
        return false;
    };
    SessionRegistry::global().set_scene(handle, preset)
}

#[no_mangle]
pub extern "C" fn sm_session_set_audio_muted(handle: u64, muted: bool) -> bool {
    SessionRegistry::global().set_audio_muted(handle, muted)
}

#[no_mangle]
pub extern "C" fn sm_session_set_privacy_mode(handle: u64, on: bool) -> bool {
    SessionRegistry::global().set_privacy_mode(handle, on)
}

#[no_mangle]
pub extern "C" fn sm_session_set_lock_after_end(handle: u64, enabled: bool) -> bool {
    SessionRegistry::global().set_lock_after_end(handle, enabled)
}

#[no_mangle]
pub extern "C" fn sm_session_set_block_input(handle: u64, enabled: bool) -> bool {
    SessionRegistry::global().set_block_input(handle, enabled)
}

#[no_mangle]
pub extern "C" fn sm_session_set_mute_remote_speakers(handle: u64, muted: bool) -> bool {
    SessionRegistry::global().set_mute_remote_speakers(handle, muted)
}

#[no_mangle]
pub extern "C" fn sm_session_restart_remote(handle: u64) -> bool {
    SessionRegistry::global().restart_remote_device(handle)
}

/// Pops the latest remote status notice code (e.g. `"prv_on"`, `"prv_off_peer"`, `"blk_failed"`)
/// into `buf` (NUL-terminated) and returns byte length.
///
/// # Safety
/// `buf` must point to at least `buf_len` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn sm_session_poll_notice(
    handle: u64,
    buf: *mut u8,
    buf_len: usize,
) -> usize {
    if buf.is_null() || buf_len == 0 {
        return 0;
    }
    let Some(notice) = SessionRegistry::global().poll_notice(handle) else {
        *buf = 0;
        return 0;
    };
    let bytes = notice.as_bytes();
    let copy_len = bytes.len().min(buf_len - 1);
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), buf, copy_len);
    *buf.add(copy_len) = 0;
    copy_len
}

/// Sends UTF-8 clipboard text to the remote host.
///
/// # Safety
/// `text_utf8` must be a valid NUL-terminated UTF-8 C string.
#[no_mangle]
pub unsafe extern "C" fn sm_session_send_clipboard(
    handle: u64,
    text_utf8: *const c_char,
) -> bool {
    if text_utf8.is_null() {
        return false;
    }
    let Ok(text) = CStr::from_ptr(text_utf8).to_str() else {
        return false;
    };
    SessionRegistry::global().send_clipboard(handle, text)
}

/// Pops the latest remote clipboard UTF-8 text into `buf` (NUL-terminated) and returns byte length.
///
/// # Safety
/// `buf` must point to at least `buf_len` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn sm_session_poll_clipboard(
    handle: u64,
    buf: *mut u8,
    buf_len: usize,
) -> usize {
    if buf.is_null() || buf_len == 0 {
        return 0;
    }
    let Some(text) = SessionRegistry::global().poll_clipboard(handle) else {
        *buf = 0;
        return 0;
    };
    let bytes = text.as_bytes();
    let copy_len = bytes.len().min(buf_len - 1);
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), buf, copy_len);
    *buf.add(copy_len) = 0;
    copy_len
}

#[no_mangle]
pub extern "C" fn sm_session_switch_display(handle: u64, display_idx: i32) -> bool {
    SessionRegistry::global().switch_display(handle, display_idx)
}

#[no_mangle]
pub extern "C" fn sm_session_refresh_video(handle: u64) -> bool {
    SessionRegistry::global().refresh_video(handle)
}

#[no_mangle]
pub extern "C" fn sm_session_send_pointer(
    handle: u64,
    norm_x: f32,
    norm_y: f32,
    buttons: u8,
    wheel_y: i16,
) -> bool {
    SessionRegistry::global().record_pointer(
        handle,
        PointerInput {
            norm_x,
            norm_y,
            buttons,
            wheel_y,
        },
    )
}

#[no_mangle]
pub extern "C" fn sm_session_send_key(
    handle: u64,
    key_code: u32,
    pressed: bool,
    modifiers: u8,
) -> bool {
    SessionRegistry::global().record_key(
        handle,
        KeyInput {
            key_code,
            pressed,
            modifiers,
        },
    )
}

/// Sends a UTF-8 text sequence (from mobile soft keyboard / IME) to the remote host.
///
/// # Safety
/// `text_utf8` must be a valid NUL-terminated UTF-8 C string.
#[no_mangle]
pub unsafe extern "C" fn sm_session_send_text(
    handle: u64,
    text_utf8: *const c_char,
) -> bool {
    if text_utf8.is_null() {
        return false;
    }
    let Ok(text) = CStr::from_ptr(text_utf8).to_str() else {
        return false;
    };
    SessionRegistry::global().record_text(handle, text)
}

#[no_mangle]
pub extern "C" fn sm_session_send_gamepad(
    handle: u64,
    slot: u8,
    flags: u8,
    buttons: u16,
    left_trigger: u8,
    right_trigger: u8,
    lx: i16,
    ly: i16,
    rx: i16,
    ry: i16,
) -> bool {
    SessionRegistry::global().record_gamepad(
        handle,
        ControllerFrame {
            slot,
            flags,
            button_mask: buttons,
            left_trigger,
            right_trigger,
            left_stick_x: lx,
            left_stick_y: ly,
            right_stick_x: rx,
            right_stick_y: ry,
            reserved: 0,
        },
    )
}

/// Pops the next encoded video frame from the session's bounded queue.
/// Caller must release `data_ptr` via `sm_video_frame_free(data_ptr, data_len)`.
///
/// # Safety
/// `out_frame` must be a valid writable pointer to `NativeVideoFrame`.
#[no_mangle]
pub unsafe extern "C" fn sm_session_poll_video(
    handle: u64,
    out_frame: *mut NativeVideoFrame,
) -> bool {
    if out_frame.is_null() {
        return false;
    }
    let Some(frame) = SessionRegistry::global().poll_video_frame(handle) else {
        return false;
    };
    let codec = match frame.codec {
        VideoCodec::H264 => 1,
        VideoCodec::H265 => 2,
        VideoCodec::Av1 => 3,
        VideoCodec::Vp9 => 4,
        VideoCodec::Vp8 => 5,
    };
    let boxed: Box<[u8]> = frame.data.into_boxed_slice();
    let len = boxed.len();
    let ptr = Box::into_raw(boxed) as *mut u8;
    *out_frame = NativeVideoFrame {
        codec,
        keyframe: u8::from(frame.keyframe),
        display: frame.display.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
        pts: frame.pts,
        data_ptr: ptr,
        data_len: len,
    };
    true
}

/// Frees a video frame buffer previously returned by `sm_session_poll_video`.
///
/// # Safety
/// `data_ptr` and `data_len` must come from a prior `sm_session_poll_video` call.
#[no_mangle]
pub unsafe extern "C" fn sm_video_frame_free(data_ptr: *mut u8, data_len: usize) {
    if data_ptr.is_null() {
        return;
    }
    let slice = std::ptr::slice_from_raw_parts_mut(data_ptr, data_len);
    drop(Box::from_raw(slice));
}

/// Pops the next encoded Opus audio packet from the session's bounded queue.
/// Caller must release `data_ptr` via `sm_audio_frame_free(data_ptr, data_len)`.
///
/// # Safety
/// `out_frame` must be a valid writable pointer to `NativeAudioFrame`.
#[no_mangle]
pub unsafe extern "C" fn sm_session_poll_audio(
    handle: u64,
    out_frame: *mut NativeAudioFrame,
) -> bool {
    if out_frame.is_null() {
        return false;
    }
    let Some((sample_rate, channels, data)) = SessionRegistry::global().poll_audio_frame(handle)
    else {
        return false;
    };
    let boxed: Box<[u8]> = data.into_boxed_slice();
    let len = boxed.len();
    let ptr = Box::into_raw(boxed) as *mut u8;
    *out_frame = NativeAudioFrame {
        sample_rate,
        channels,
        data_ptr: ptr,
        data_len: len,
    };
    true
}

/// Frees an audio packet buffer previously returned by `sm_session_poll_audio`.
///
/// # Safety
/// `data_ptr` and `data_len` must come from a prior `sm_session_poll_audio` call.
#[no_mangle]
pub unsafe extern "C" fn sm_audio_frame_free(data_ptr: *mut u8, data_len: usize) {
    if data_ptr.is_null() {
        return;
    }
    let slice = std::ptr::slice_from_raw_parts_mut(data_ptr, data_len);
    drop(Box::from_raw(slice));
}

/// Copies `"hostname|platform"` UTF-8 into `buf` (NUL-terminated) and returns byte length.
///
/// # Safety
/// `buf` must point to at least `buf_len` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn sm_session_peer_meta(
    handle: u64,
    buf: *mut u8,
    buf_len: usize,
) -> usize {
    if buf.is_null() || buf_len == 0 {
        return 0;
    }
    let Some((hostname, platform)) = SessionRegistry::global().peer_meta(handle) else {
        *buf = 0;
        return 0;
    };
    let combined = format!("{hostname}|{platform}");
    let bytes = combined.as_bytes();
    let copy_len = bytes.len().min(buf_len - 1);
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), buf, copy_len);
    *buf.add(copy_len) = 0;
    copy_len
}

/// Copies the latest UTF-8 error message into `buf` (NUL-terminated) and returns byte length.
///
/// # Safety
/// `buf` must point to at least `buf_len` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn sm_session_last_error(
    handle: u64,
    buf: *mut u8,
    buf_len: usize,
) -> usize {
    if buf.is_null() || buf_len == 0 {
        return 0;
    }
    let Some(msg) = SessionRegistry::global().last_error(handle) else {
        *buf = 0;
        return 0;
    };
    let bytes = msg.as_bytes();
    let copy_len = bytes.len().min(buf_len - 1);
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), buf, copy_len);
    *buf.add(copy_len) = 0;
    copy_len
}

/// Copies the latest telemetry snapshot into `out_snapshot`.
///
/// # Safety
/// `out_snapshot` must be a valid writable pointer to `TelemetrySnapshot`.
#[no_mangle]
pub unsafe extern "C" fn sm_session_telemetry(
    handle: u64,
    out_snapshot: *mut TelemetrySnapshot,
) -> bool {
    if out_snapshot.is_null() {
        return false;
    }
    match SessionRegistry::global().telemetry(handle) {
        Some(snap) => {
            *out_snapshot = snap;
            true
        }
        None => false,
    }
}

/// Queries online peer IDs over Signal v2 (`ids_csv_utf8` = comma-separated peer IDs).
/// Writes comma-separated online IDs (NUL-terminated) into `buf` and returns byte length.
///
/// # Safety
/// `signal_utf8` and `ids_csv_utf8` must be valid NUL-terminated UTF-8 strings (or null for `signal_utf8`).
/// `buf` must point to at least `buf_len` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn sm_query_online_peers(
    signal_utf8: *const c_char,
    ids_csv_utf8: *const c_char,
    buf: *mut u8,
    buf_len: usize,
) -> usize {
    if ids_csv_utf8.is_null() || buf.is_null() || buf_len == 0 {
        return 0;
    }
    let signal = if signal_utf8.is_null() {
        String::new()
    } else {
        CStr::from_ptr(signal_utf8)
            .to_str()
            .unwrap_or_default()
            .trim()
            .to_owned()
    };
    let Ok(ids_csv) = CStr::from_ptr(ids_csv_utf8).to_str() else {
        *buf = 0;
        return 0;
    };
    let ids: Vec<String> = ids_csv
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .collect();
    if ids.is_empty() {
        *buf = 0;
        return 0;
    }
    let onlines = crate::session::query_online_peers_blocking(&signal, &ids);
    if onlines.is_empty() {
        *buf = 0;
        return 0;
    }
    let joined = onlines.join(",");
    let bytes = joined.as_bytes();
    let copy_len = bytes.len().min(buf_len - 1);
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), buf, copy_len);
    *buf.add(copy_len) = 0;
    copy_len
}

/// Clears any TOFU-pinned Ed25519 host identity key for `peer_id_utf8`.
///
/// # Safety
/// `peer_id_utf8` must be a valid NUL-terminated UTF-8 C string or null.
#[no_mangle]
pub unsafe extern "C" fn sm_reset_pinned_host_key(peer_id_utf8: *const c_char) {
    if peer_id_utf8.is_null() {
        return;
    }
    if let Ok(peer_id) = CStr::from_ptr(peer_id_utf8).to_str() {
        protocol_v06::clear_pinned_host_key(peer_id);
    }
}
