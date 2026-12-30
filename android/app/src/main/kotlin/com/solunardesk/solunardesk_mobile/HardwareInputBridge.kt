package com.solunardesk.solunardesk_mobile

import android.view.InputDevice
import android.view.KeyEvent
import android.view.MotionEvent
import kotlin.math.abs
import kotlin.math.roundToInt

/**
 * Direct Android hardware input bridge for Bluetooth/USB gamepads (Xbox / DualSense / generic)
 * and physical keyboards.
 *
 * When a remote session is active (`activeSessionHandle > 0`), hardware input events are
 * translated to SolunarDesk wire format and pushed straight to Rust `LANE_INPUT` via JNI
 * without touching Dart or the Flutter widget tree.
 */
class HardwareInputBridge {
    companion object {
        private const val BIT_CONNECTED = 0x01
        private const val BIT_DUALSENSE = 0x02
        private const val STICK_DEADZONE = 0.06f

        private const val XINPUT_DPAD_UP = 0x0001
        private const val XINPUT_DPAD_DOWN = 0x0002
        private const val XINPUT_DPAD_LEFT = 0x0004
        private const val XINPUT_DPAD_RIGHT = 0x0008
        private const val XINPUT_START = 0x0010
        private const val XINPUT_BACK = 0x0020
        private const val XINPUT_LEFT_THUMB = 0x0040
        private const val XINPUT_RIGHT_THUMB = 0x0080
        private const val XINPUT_LEFT_SHOULDER = 0x0100
        private const val XINPUT_RIGHT_SHOULDER = 0x0200
        private const val XINPUT_GUIDE = 0x0400
        private const val XINPUT_A = 0x1000
        private const val XINPUT_B = 0x2000
        private const val XINPUT_X = 0x4000
        private const val XINPUT_Y = 0x8000
    }

    @Volatile
    var activeSessionHandle: Long = 0L

    private class GamepadState(val slot: Int, val isDualSense: Boolean) {
        var buttonMask: Int = 0
        var hatMask: Int = 0
        var lt: Int = 0
        var rt: Int = 0
        var lx: Int = 0
        var ly: Int = 0
        var rx: Int = 0
        var ry: Int = 0
    }

    private val padStates = HashMap<Int, GamepadState>()

    fun reset() {
        padStates.clear()
    }

    fun handleKeyEvent(event: KeyEvent): Boolean {
        val handle = activeSessionHandle
        if (handle <= 0L) return false
        if (event.action != KeyEvent.ACTION_DOWN && event.action != KeyEvent.ACTION_UP) {
            return false
        }
        val keyCode = event.keyCode
        // Always let Android handle system navigation and hardware volume/power keys.
        if (keyCode == KeyEvent.KEYCODE_BACK ||
            keyCode == KeyEvent.KEYCODE_VOLUME_UP ||
            keyCode == KeyEvent.KEYCODE_VOLUME_DOWN ||
            keyCode == KeyEvent.KEYCODE_VOLUME_MUTE ||
            keyCode == KeyEvent.KEYCODE_POWER
        ) {
            return false
        }

        val source = event.source
        val isGamepad = (source and InputDevice.SOURCE_GAMEPAD) == InputDevice.SOURCE_GAMEPAD ||
            (source and InputDevice.SOURCE_JOYSTICK) == InputDevice.SOURCE_JOYSTICK
        if (isGamepad) {
            val bit = keyCodeToXInputBit(keyCode) ?: return false
            if (event.repeatCount > 0) return true
            val state = stateForDevice(event.deviceId, event.device)
            if (event.action == KeyEvent.ACTION_DOWN) {
                state.buttonMask = state.buttonMask or bit
            } else {
                state.buttonMask = state.buttonMask and bit.inv()
            }
            sendGamepadState(handle, state)
            return true
        }

        // Physical Bluetooth/USB keyboard only (ignore virtual soft IME events).
        val device = event.device
        if (event.deviceId <= 0 || device == null || device.isVirtual) {
            return false
        }
        val isPhysicalKeyboard =
            (source and InputDevice.SOURCE_KEYBOARD) == InputDevice.SOURCE_KEYBOARD &&
                device.keyboardType == InputDevice.KEYBOARD_TYPE_ALPHABETIC
        if (!isPhysicalKeyboard) return false

        val vk = androidKeyCodeToVk(keyCode) ?: return false
        val pressed = event.action == KeyEvent.ACTION_DOWN
        val mods = extractModifiers(event)
        if (!NativeMediaBridge.ensureLoaded()) return false
        NativeMediaBridge.sendKey(handle, vk, pressed, mods)
        return true
    }

    fun handleGenericMotionEvent(event: MotionEvent): Boolean {
        val handle = activeSessionHandle
        if (handle <= 0L) return false
        val source = event.source
        val isJoystick = (source and InputDevice.SOURCE_JOYSTICK) == InputDevice.SOURCE_JOYSTICK ||
            (source and InputDevice.SOURCE_GAMEPAD) == InputDevice.SOURCE_GAMEPAD
        if (!isJoystick || event.action != MotionEvent.ACTION_MOVE) {
            return false
        }

        val state = stateForDevice(event.deviceId, event.device)
        val rawLx = applyDeadzone(event.getAxisValue(MotionEvent.AXIS_X))
        val rawLy = applyDeadzone(event.getAxisValue(MotionEvent.AXIS_Y))
        val rawRx = applyDeadzone(
            nonZeroAxis(
                event.getAxisValue(MotionEvent.AXIS_Z),
                event.getAxisValue(MotionEvent.AXIS_RX),
            ),
        )
        val rawRy = applyDeadzone(
            nonZeroAxis(
                event.getAxisValue(MotionEvent.AXIS_RZ),
                event.getAxisValue(MotionEvent.AXIS_RY),
            ),
        )

        val ltRaw = maxOf(
            event.getAxisValue(MotionEvent.AXIS_LTRIGGER),
            event.getAxisValue(MotionEvent.AXIS_BRAKE),
        ).coerceIn(0f, 1f)
        val rtRaw = maxOf(
            event.getAxisValue(MotionEvent.AXIS_RTRIGGER),
            event.getAxisValue(MotionEvent.AXIS_GAS),
        ).coerceIn(0f, 1f)

        val hatX = event.getAxisValue(MotionEvent.AXIS_HAT_X)
        val hatY = event.getAxisValue(MotionEvent.AXIS_HAT_Y)
        var hatMask = 0
        if (hatX < -0.5f) hatMask = hatMask or XINPUT_DPAD_LEFT
        if (hatX > 0.5f) hatMask = hatMask or XINPUT_DPAD_RIGHT
        if (hatY < -0.5f) hatMask = hatMask or XINPUT_DPAD_UP
        if (hatY > 0.5f) hatMask = hatMask or XINPUT_DPAD_DOWN

        val nextLx = floatToStickI16(rawLx)
        // Android joystick Y is negative-up; XInput Y is positive-up.
        val nextLy = floatToStickI16(-rawLy)
        val nextRx = floatToStickI16(rawRx)
        val nextRy = floatToStickI16(-rawRy)
        val nextLt = (ltRaw * 255f).roundToInt().coerceIn(0, 255)
        val nextRt = (rtRaw * 255f).roundToInt().coerceIn(0, 255)

        if (state.lx == nextLx &&
            state.ly == nextLy &&
            state.rx == nextRx &&
            state.ry == nextRy &&
            state.lt == nextLt &&
            state.rt == nextRt &&
            state.hatMask == hatMask
        ) {
            return true
        }

        state.lx = nextLx
        state.ly = nextLy
        state.rx = nextRx
        state.ry = nextRy
        state.lt = nextLt
        state.rt = nextRt
        state.hatMask = hatMask
        sendGamepadState(handle, state)
        return true
    }

    private fun stateForDevice(deviceId: Int, device: InputDevice?): GamepadState {
        return padStates.getOrPut(deviceId) {
            val slot = (padStates.size).coerceAtMost(3)
            val name = device?.name?.lowercase().orEmpty()
            val isDualSense = device?.vendorId == 0x054C ||
                name.contains("dualsense") ||
                name.contains("dualshock") ||
                name.contains("wireless controller")
            GamepadState(slot, isDualSense)
        }
    }

    private fun sendGamepadState(handle: Long, state: GamepadState) {
        if (!NativeMediaBridge.ensureLoaded()) return
        val flags = BIT_CONNECTED or (if (state.isDualSense) BIT_DUALSENSE else 0)
        val buttons = state.buttonMask or state.hatMask
        NativeMediaBridge.sendGamepad(
            handle = handle,
            slot = state.slot,
            flags = flags,
            buttons = buttons,
            lt = state.lt,
            rt = state.rt,
            lx = state.lx,
            ly = state.ly,
            rx = state.rx,
            ry = state.ry,
        )
    }

    private fun applyDeadzone(value: Float): Float =
        if (abs(value) < STICK_DEADZONE) 0f else value.coerceIn(-1f, 1f)

    private fun nonZeroAxis(primary: Float, fallback: Float): Float =
        if (abs(primary) >= STICK_DEADZONE) primary else fallback

    private fun floatToStickI16(value: Float): Int =
        (value.coerceIn(-1f, 1f) * 32767f).roundToInt().coerceIn(-32768, 32767)

    private fun keyCodeToXInputBit(keyCode: Int): Int? = when (keyCode) {
        KeyEvent.KEYCODE_BUTTON_A -> XINPUT_A
        KeyEvent.KEYCODE_BUTTON_B -> XINPUT_B
        KeyEvent.KEYCODE_BUTTON_X -> XINPUT_X
        KeyEvent.KEYCODE_BUTTON_Y -> XINPUT_Y
        KeyEvent.KEYCODE_BUTTON_L1 -> XINPUT_LEFT_SHOULDER
        KeyEvent.KEYCODE_BUTTON_R1 -> XINPUT_RIGHT_SHOULDER
        KeyEvent.KEYCODE_BUTTON_THUMBL -> XINPUT_LEFT_THUMB
        KeyEvent.KEYCODE_BUTTON_THUMBR -> XINPUT_RIGHT_THUMB
        KeyEvent.KEYCODE_BUTTON_START -> XINPUT_START
        KeyEvent.KEYCODE_BUTTON_SELECT -> XINPUT_BACK
        KeyEvent.KEYCODE_BUTTON_MODE -> XINPUT_GUIDE
        KeyEvent.KEYCODE_DPAD_UP -> XINPUT_DPAD_UP
        KeyEvent.KEYCODE_DPAD_DOWN -> XINPUT_DPAD_DOWN
        KeyEvent.KEYCODE_DPAD_LEFT -> XINPUT_DPAD_LEFT
        KeyEvent.KEYCODE_DPAD_RIGHT -> XINPUT_DPAD_RIGHT
        else -> null
    }

    private fun extractModifiers(event: KeyEvent): Int {
        var mods = 0
        if (event.isCtrlPressed) mods = mods or 0x01
        if (event.isAltPressed) mods = mods or 0x02
        if (event.isShiftPressed) mods = mods or 0x04
        if (event.isMetaPressed) mods = mods or 0x08
        return mods
    }

    private fun androidKeyCodeToVk(keyCode: Int): Int? = when (keyCode) {
        in KeyEvent.KEYCODE_A..KeyEvent.KEYCODE_Z -> 0x41 + (keyCode - KeyEvent.KEYCODE_A)
        in KeyEvent.KEYCODE_0..KeyEvent.KEYCODE_9 -> 0x30 + (keyCode - KeyEvent.KEYCODE_0)
        in KeyEvent.KEYCODE_F1..KeyEvent.KEYCODE_F12 -> 0xE070 + (keyCode - KeyEvent.KEYCODE_F1)
        KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> 0x0D
        KeyEvent.KEYCODE_DEL -> 0x08
        KeyEvent.KEYCODE_FORWARD_DEL -> 0xE02E
        KeyEvent.KEYCODE_TAB -> 0x09
        KeyEvent.KEYCODE_SPACE -> 0x20
        KeyEvent.KEYCODE_ESCAPE -> 0x1B
        KeyEvent.KEYCODE_DPAD_LEFT -> 0xE025
        KeyEvent.KEYCODE_DPAD_UP -> 0xE026
        KeyEvent.KEYCODE_DPAD_RIGHT -> 0xE027
        KeyEvent.KEYCODE_DPAD_DOWN -> 0xE028
        KeyEvent.KEYCODE_MOVE_HOME -> 0xE024
        KeyEvent.KEYCODE_MOVE_END -> 0xE023
        KeyEvent.KEYCODE_PAGE_UP -> 0xE021
        KeyEvent.KEYCODE_PAGE_DOWN -> 0xE022
        KeyEvent.KEYCODE_INSERT -> 0xE02D
        KeyEvent.KEYCODE_SYSRQ -> 0xE02C
        KeyEvent.KEYCODE_CAPS_LOCK -> 0x14
        KeyEvent.KEYCODE_SHIFT_LEFT, KeyEvent.KEYCODE_SHIFT_RIGHT -> 0x10
        KeyEvent.KEYCODE_CTRL_LEFT, KeyEvent.KEYCODE_CTRL_RIGHT -> 0x11
        KeyEvent.KEYCODE_ALT_LEFT, KeyEvent.KEYCODE_ALT_RIGHT -> 0x12
        KeyEvent.KEYCODE_META_LEFT, KeyEvent.KEYCODE_META_RIGHT -> 0xE05B
        KeyEvent.KEYCODE_MINUS -> 0x2D
        KeyEvent.KEYCODE_EQUALS -> 0x3D
        KeyEvent.KEYCODE_LEFT_BRACKET -> 0x5B
        KeyEvent.KEYCODE_RIGHT_BRACKET -> 0x5D
        KeyEvent.KEYCODE_BACKSLASH -> 0x5C
        KeyEvent.KEYCODE_SEMICOLON -> 0x3B
        KeyEvent.KEYCODE_APOSTROPHE -> 0x27
        KeyEvent.KEYCODE_GRAVE -> 0x60
        KeyEvent.KEYCODE_COMMA -> 0x2C
        KeyEvent.KEYCODE_PERIOD -> 0x2E
        KeyEvent.KEYCODE_SLASH -> 0x2F
        else -> null
    }
}
