package com.solunardesk.solunardesk_mobile

import java.nio.ByteBuffer

/**
 * Direct JNI bridge to `libmobile_core.so` bypassing Dart MethodChannel & Uint8List copies.
 *
 * - Video frames are copied straight from Rust's queue into `MediaCodec`'s direct `ByteBuffer`.
 * - Hardware Bluetooth/USB gamepads and physical keyboards push straight into Priority-0 `LANE_INPUT`.
 */
object NativeMediaBridge {
    @Volatile
    private var loaded: Boolean = false

    fun ensureLoaded(): Boolean {
        if (loaded) return true
        return try {
            System.loadLibrary("mobile_core")
            loaded = true
            true
        } catch (_: Throwable) {
            false
        }
    }

    /** Peeks the codec wire id of the head video frame (`0`=empty, `1`=H264, `2`=H265, `3`=AV1, `4`=VP9, `5`=VP8). */
    @JvmStatic
    external fun peekVideoCodec(handle: Long): Int

    /**
     * Pops the head encoded video frame directly into `dstBuffer` (must be a direct `ByteBuffer`).
     * Writes `[codecWireId, isKeyFrame(0/1), ptsUs, byteLen]` into `metaOut` (length >= 4).
     */
    @JvmStatic
    external fun pollVideoIntoDirectBuffer(
        handle: Long,
        dstBuffer: ByteBuffer,
        metaOut: LongArray,
    ): Boolean

    /** Pushes a hardware gamepad state directly to Rust Priority-0 `LANE_INPUT`. */
    @JvmStatic
    external fun sendGamepad(
        handle: Long,
        slot: Int,
        flags: Int,
        buttons: Int,
        lt: Int,
        rt: Int,
        lx: Int,
        ly: Int,
        rx: Int,
        ry: Int,
    ): Boolean

    /** Pushes a physical keyboard key event directly to Rust `LANE_INPUT`. */
    @JvmStatic
    external fun sendKey(
        handle: Long,
        vk: Int,
        pressed: Boolean,
        modifiers: Int,
    ): Boolean
}
