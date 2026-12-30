//! Zero-dependency Android JNI bridge for zero-copy MediaCodec video feeding
//! and direct hardware gamepad/keyboard input bypass (zero Dart/MethodChannel hop).
//!
//! Uses the immutable JNI 1.4+ `JNINativeInterface` vtable indices verified
//! against Android NDK 28 `jni.h`:
//! - `212`: `SetLongArrayRegion(JNIEnv*, jlongArray, jsize, jsize, const jlong*)`
//! - `230`: `GetDirectBufferAddress(JNIEnv*, jobject) -> void*`
//! - `231`: `GetDirectBufferCapacity(JNIEnv*, jobject) -> jlong`

#![allow(non_snake_case)]

use std::ffi::c_void;

use mobile_wire::ControllerFrame;
use protocol_v06::kernel::VideoCodec;

use crate::session::SessionRegistry;
use crate::transport::KeyInput;

type JniEnv = *mut *const *const c_void;
type JObject = *mut c_void;
type JClass = *mut c_void;
type JLongArray = *mut c_void;
type JBoolean = u8;
type JInt = i32;
type JLong = i64;
type JSize = i32;

const IDX_SET_LONG_ARRAY_REGION: usize = 212;
const IDX_GET_DIRECT_BUFFER_ADDRESS: usize = 230;
const IDX_GET_DIRECT_BUFFER_CAPACITY: usize = 231;

type FnSetLongArrayRegion =
    unsafe extern "C" fn(JniEnv, JLongArray, JSize, JSize, *const JLong);
type FnGetDirectBufferAddress = unsafe extern "C" fn(JniEnv, JObject) -> *mut c_void;
type FnGetDirectBufferCapacity = unsafe extern "C" fn(JniEnv, JObject) -> JLong;

#[inline]
fn codec_to_wire(c: VideoCodec) -> JInt {
    match c {
        VideoCodec::H264 => 1,
        VideoCodec::H265 => 2,
        VideoCodec::Av1 => 3,
        VideoCodec::Vp9 => 4,
        VideoCodec::Vp8 => 5,
    }
}

/// Peeks the codec of the head video frame without popping it (`0` = queue empty).
#[no_mangle]
pub extern "C" fn Java_com_solunardesk_solunardesk_1mobile_NativeMediaBridge_peekVideoCodec(
    _env: JniEnv,
    _cls: JClass,
    handle: JLong,
) -> JInt {
    if handle <= 0 {
        return 0;
    }
    match SessionRegistry::global().peek_video_codec(handle as u64) {
        Some(c) => codec_to_wire(c),
        None => 0,
    }
}

/// Pops the next encoded video frame and copies it directly into a `MediaCodec` direct `ByteBuffer`.
///
/// Writes 4 `jlong` values into `meta_out`:
/// - `meta_out[0]`: codec wire id (`1=H264, 2=H265, 3=AV1, 4=VP9, 5=VP8`)
/// - `meta_out[1]`: keyframe flag (`1` or `0`)
/// - `meta_out[2]`: ptsUs (`i64`)
/// - `meta_out[3]`: payload byte length (`i64`)
///
/// # Safety
/// Called by ART JNI runtime with valid `JNIEnv`, direct `ByteBuffer`, and `LongArray(4)`.
#[no_mangle]
pub unsafe extern "C" fn Java_com_solunardesk_solunardesk_1mobile_NativeMediaBridge_pollVideoIntoDirectBuffer(
    env: JniEnv,
    _cls: JClass,
    handle: JLong,
    dst_buffer: JObject,
    meta_out: JLongArray,
) -> JBoolean {
    if env.is_null() || handle <= 0 || dst_buffer.is_null() || meta_out.is_null() {
        return 0;
    }
    let Some(frame) = SessionRegistry::global().poll_video_frame(handle as u64) else {
        return 0;
    };

    let vtable = *env;
    if vtable.is_null() {
        return 0;
    }
    let get_addr: FnGetDirectBufferAddress =
        std::mem::transmute(*vtable.add(IDX_GET_DIRECT_BUFFER_ADDRESS));
    let get_cap: FnGetDirectBufferCapacity =
        std::mem::transmute(*vtable.add(IDX_GET_DIRECT_BUFFER_CAPACITY));
    let set_long_region: FnSetLongArrayRegion =
        std::mem::transmute(*vtable.add(IDX_SET_LONG_ARRAY_REGION));

    let dst_ptr = get_addr(env, dst_buffer) as *mut u8;
    let dst_cap = get_cap(env, dst_buffer);
    if dst_ptr.is_null() || dst_cap < frame.data.len() as JLong {
        return 0;
    }

    std::ptr::copy_nonoverlapping(frame.data.as_ptr(), dst_ptr, frame.data.len());

    let meta: [JLong; 4] = [
        codec_to_wire(frame.codec) as JLong,
        if frame.keyframe { 1 } else { 0 },
        frame.pts,
        frame.data.len() as JLong,
    ];
    set_long_region(env, meta_out, 0, 4, meta.as_ptr());
    1
}

/// Pushes hardware Bluetooth gamepad state directly into Rust Priority-0 `LANE_INPUT`.
#[no_mangle]
pub extern "C" fn Java_com_solunardesk_solunardesk_1mobile_NativeMediaBridge_sendGamepad(
    _env: JniEnv,
    _cls: JClass,
    handle: JLong,
    slot: JInt,
    flags: JInt,
    buttons: JInt,
    lt: JInt,
    rt: JInt,
    lx: JInt,
    ly: JInt,
    rx: JInt,
    ry: JInt,
) -> JBoolean {
    if handle <= 0 {
        return 0;
    }
    let ok = SessionRegistry::global().record_gamepad(
        handle as u64,
        ControllerFrame {
            slot: (slot & 0x03) as u8,
            flags: (flags & 0xFF) as u8,
            button_mask: (buttons & 0xFFFF) as u16,
            left_trigger: lt.clamp(0, 255) as u8,
            right_trigger: rt.clamp(0, 255) as u8,
            left_stick_x: lx.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
            left_stick_y: ly.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
            right_stick_x: rx.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
            right_stick_y: ry.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
            reserved: 0,
        },
    );
    u8::from(ok)
}

/// Pushes physical Bluetooth/USB keyboard events directly into Rust `LANE_INPUT`.
#[no_mangle]
pub extern "C" fn Java_com_solunardesk_solunardesk_1mobile_NativeMediaBridge_sendKey(
    _env: JniEnv,
    _cls: JClass,
    handle: JLong,
    vk: JInt,
    pressed: JBoolean,
    modifiers: JInt,
) -> JBoolean {
    if handle <= 0 || vk <= 0 {
        return 0;
    }
    let ok = SessionRegistry::global().record_key(
        handle as u64,
        KeyInput {
            key_code: vk as u32,
            pressed: pressed != 0,
            modifiers: (modifiers & 0xFF) as u8,
        },
    );
    u8::from(ok)
}
