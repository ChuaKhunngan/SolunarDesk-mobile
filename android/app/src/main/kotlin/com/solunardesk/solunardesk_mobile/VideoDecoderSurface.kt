package com.solunardesk.solunardesk_mobile

import android.media.MediaCodec
import android.media.MediaFormat
import android.util.Log
import android.view.Surface
import io.flutter.view.TextureRegistry
import java.nio.ByteBuffer
import java.util.concurrent.ConcurrentHashMap

/**
 * Zero-copy hardware video decoder pipeline for modern Android (API 31+):
 * Encoded H.265 / H.264 / AV1 NAL units -> MediaCodec (KEY_LOW_LATENCY=1) ->
 * Surface -> FlutterTexture (SurfaceTexture).
 */
class VideoDecoderRegistry(private val textureRegistry: TextureRegistry) {
    private val decoders = ConcurrentHashMap<Long, HardwareSurfaceDecoder>()

    fun createSurface(mimeType: String, width: Int, height: Int): Long {
        val entry = textureRegistry.createSurfaceTexture()
        val textureId = entry.id()
        val decoder = HardwareSurfaceDecoder(entry, mimeType, width, height)
        decoders[textureId] = decoder
        return textureId
    }

    fun submitAccessUnit(textureId: Long, payload: ByteArray, ptsUs: Long, isKeyFrame: Boolean): Boolean {
        val decoder = decoders[textureId] ?: return false
        return decoder.submitFrame(payload, ptsUs, isKeyFrame)
    }

    fun resize(textureId: Long, width: Int, height: Int): Boolean {
        val decoder = decoders[textureId] ?: return false
        decoder.resize(width, height)
        return true
    }

    fun release(textureId: Long) {
        decoders.remove(textureId)?.release()
    }

    fun releaseAll() {
        decoders.values.forEach { it.release() }
        decoders.clear()
    }
}

private class HardwareSurfaceDecoder(
    private val textureEntry: TextureRegistry.SurfaceTextureEntry,
    private val mimeType: String,
    width: Int,
    height: Int
) {
    companion object {
        private const val TAG = "SolunarVideo"
    }

    private var codec: MediaCodec? = null
    private var outputSurface: Surface? = null
    private var currentWidth: Int = width.coerceAtLeast(320)
    private var currentHeight: Int = height.coerceAtLeast(240)
    private var awaitingKeyFrame: Boolean = true
    private var renderedFrames: Long = 0L
    private var lastKeyFramePayload: ByteArray? = null
    private val bufferInfo = MediaCodec.BufferInfo()

    init {
        configure(currentWidth, currentHeight)
    }

    @Synchronized
    private fun configure(width: Int, height: Int) {
        releaseCodecOnly()
        currentWidth = width.coerceAtLeast(320)
        currentHeight = height.coerceAtLeast(240)
        awaitingKeyFrame = true
        renderedFrames = 0L

        val surfaceTexture = textureEntry.surfaceTexture()
        surfaceTexture.setDefaultBufferSize(currentWidth, currentHeight)
        val surface = Surface(surfaceTexture)
        outputSurface = surface

        val format = MediaFormat.createVideoFormat(mimeType, currentWidth, currentHeight).apply {
            setInteger(MediaFormat.KEY_LOW_LATENCY, 1)
            setInteger(MediaFormat.KEY_PRIORITY, 0)
            setInteger(MediaFormat.KEY_OPERATING_RATE, Short.MAX_VALUE.toInt())
        }

        val mediaCodec = MediaCodec.createDecoderByType(mimeType)
        mediaCodec.configure(format, surface, null, 0)
        mediaCodec.start()
        codec = mediaCodec
        Log.i(TAG, "Configured $mimeType (${mediaCodec.name}) ${currentWidth}x${currentHeight}")
    }

    @Synchronized
    fun resize(width: Int, height: Int) {
        val w = width.coerceAtLeast(320)
        val h = height.coerceAtLeast(240)
        currentWidth = w
        currentHeight = h
        // Update SurfaceTexture buffer bounds WITHOUT tearing down the running
        // MediaCodec (H.265/H.264 decoders handle in-band SPS/VPS resolution changes
        // seamlessly; tearing down here would drop all P-frames until the next IDR).
        try {
            textureEntry.surfaceTexture().setDefaultBufferSize(w, h)
        } catch (e: Throwable) {
            Log.w(TAG, "setDefaultBufferSize failed: ${e.message}")
        }
    }

    @Synchronized
    fun submitFrame(payload: ByteArray, ptsUs: Long, isKeyFrame: Boolean): Boolean {
        if (isKeyFrame) {
            lastKeyFramePayload = payload.copyOf()
        }
        if (awaitingKeyFrame && !isKeyFrame) {
            return false
        }
        val mediaCodec = codec ?: return false
        return try {
            val inputIndex = mediaCodec.dequeueInputBuffer(4_000)
            if (inputIndex >= 0) {
                val inputBuffer: ByteBuffer? = mediaCodec.getInputBuffer(inputIndex)
                if (inputBuffer != null && inputBuffer.capacity() >= payload.size) {
                    inputBuffer.clear()
                    inputBuffer.put(payload)
                    val flags = if (isKeyFrame) MediaCodec.BUFFER_FLAG_KEY_FRAME else 0
                    mediaCodec.queueInputBuffer(inputIndex, 0, payload.size, ptsUs, flags)
                    if (isKeyFrame) {
                        awaitingKeyFrame = false
                    }
                } else {
                    mediaCodec.queueInputBuffer(inputIndex, 0, 0, 0L, 0)
                }
            }

            drainOutput(mediaCodec)
            true
        } catch (e: Throwable) {
            Log.w(TAG, "Decoder error (${e.message}), reconfiguring $mimeType")
            configure(currentWidth, currentHeight)
            val cached = lastKeyFramePayload
            if (cached != null && !isKeyFrame) {
                try {
                    val idx = codec?.dequeueInputBuffer(4_000) ?: -1
                    if (idx >= 0) {
                        val buf = codec?.getInputBuffer(idx)
                        if (buf != null && buf.capacity() >= cached.size) {
                            buf.clear()
                            buf.put(cached)
                            codec?.queueInputBuffer(
                                idx,
                                0,
                                cached.size,
                                ptsUs,
                                MediaCodec.BUFFER_FLAG_KEY_FRAME,
                            )
                            awaitingKeyFrame = false
                        }
                    }
                } catch (_: Throwable) {
                }
            }
            false
        }
    }

    private fun drainOutput(mediaCodec: MediaCodec) {
        while (true) {
            val outputIndex = mediaCodec.dequeueOutputBuffer(bufferInfo, 0)
            if (outputIndex >= 0) {
                mediaCodec.releaseOutputBuffer(outputIndex, true)
                renderedFrames++
                if (renderedFrames == 1L) {
                    Log.i(TAG, "First decoded frame rendered to SurfaceTexture ($mimeType)")
                }
            } else if (outputIndex == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED) {
                Log.i(TAG, "Output format changed: ${mediaCodec.outputFormat}")
            } else {
                break
            }
        }
    }

    @Synchronized
    private fun releaseCodecOnly() {
        try {
            codec?.stop()
        } catch (_: Throwable) {
        }
        try {
            codec?.release()
        } catch (_: Throwable) {
        }
        codec = null
        outputSurface?.release()
        outputSurface = null
    }

    @Synchronized
    fun release() {
        releaseCodecOnly()
        textureEntry.release()
    }
}
