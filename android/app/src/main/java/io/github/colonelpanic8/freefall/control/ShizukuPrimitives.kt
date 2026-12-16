package io.github.colonelpanic8.freefall.control

import android.app.UiAutomation
import android.os.Bundle
import android.os.SystemClock
import android.util.Base64
import android.view.InputDevice
import android.view.KeyCharacterMap
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.accessibility.AccessibilityNodeInfo
import androidx.annotation.RequiresApi
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonPrimitive

/** Fixed touch, key, text, and navigation primitives injected via UiAutomation inside the Shizuku shell helper. */
@RequiresApi(30)
internal object ShizukuPrimitives {
    private const val TAP_MILLIS = 50L
    private const val FRAME_MILLIS = 16L
    private const val PINCH_SETTLE_MILLIS = 32L
    private val allowedGlobals = setOf(1, 2, 4, 8)
    private val allowedKeys =
        setOf(
            KeyEvent.KEYCODE_ENTER,
            KeyEvent.KEYCODE_MOVE_END,
            KeyEvent.KEYCODE_DEL,
            KeyEvent.KEYCODE_TAB,
            KeyEvent.KEYCODE_DPAD_UP,
            KeyEvent.KEYCODE_DPAD_DOWN,
            KeyEvent.KEYCODE_DPAD_LEFT,
            KeyEvent.KEYCODE_DPAD_RIGHT,
        )

    class Failure(
        detail: String,
    ) : Exception(detail)

    fun run(
        automation: UiAutomation,
        method: String,
        params: JsonObject,
    ) {
        when (method) {
            "tap" -> {
                val x = params.int("x")
                val y = params.int("y")
                gesture(automation, x, y, x, y, TAP_MILLIS)
            }

            "swipe" -> {
                val duration = params.int("duration").toLong()
                require(duration in 1..2_000) { "Invalid swipe duration" }
                gesture(automation, params.int("startX"), params.int("startY"), params.int("endX"), params.int("endY"), duration)
            }

            "pinch" -> {
                val duration = params.int("duration").toLong()
                require(duration in 1..2_000) { "Invalid pinch duration" }
                pinch(
                    automation,
                    params.int("startAX"),
                    params.int("startAY"),
                    params.int("endAX"),
                    params.int("endAY"),
                    params.int("startBX"),
                    params.int("startBY"),
                    params.int("endBX"),
                    params.int("endBY"),
                    duration,
                )
            }

            "global" -> {
                val action = params.int("action")
                require(action in allowedGlobals) { "Unsupported global action" }
                if (!automation.performGlobalAction(action)) throw Failure("the system refused the action")
            }

            "keyboard/key" -> {
                val code = params.int("key_code")
                require(code in allowedKeys) { "Unsupported key" }
                val now = SystemClock.uptimeMillis()
                key(automation, KeyEvent(now, now, KeyEvent.ACTION_DOWN, code, 0))
                key(automation, KeyEvent(now, SystemClock.uptimeMillis(), KeyEvent.ACTION_UP, code, 0))
            }

            "keyboard/input" -> {
                input(
                    automation,
                    String(Base64.decode(params.string("base64_text"), Base64.DEFAULT), Charsets.UTF_8),
                    params.getValue("clear").jsonPrimitive.boolean,
                )
            }

            else -> {
                throw IllegalArgumentException("Unsupported command")
            }
        }
    }

    private fun gesture(
        automation: UiAutomation,
        startX: Int,
        startY: Int,
        endX: Int,
        endY: Int,
        durationMillis: Long,
    ) {
        val downTime = SystemClock.uptimeMillis()
        if (!inject(automation, motion(downTime, downTime, MotionEvent.ACTION_DOWN, startX.toFloat(), startY.toFloat()))) {
            throw Failure("touch was not accepted")
        }
        var x = startX.toFloat()
        var y = startY.toFloat()
        try {
            val steps = (durationMillis / FRAME_MILLIS).coerceAtLeast(1)
            for (step in 1..steps) {
                val due = downTime + durationMillis * step / steps
                SystemClock.sleep((due - SystemClock.uptimeMillis()).coerceAtLeast(0))
                x = startX + (endX - startX) * step.toFloat() / steps
                y = startY + (endY - startY) * step.toFloat() / steps
                if (step < steps && (startX != endX || startY != endY)) {
                    check(inject(automation, motion(downTime, SystemClock.uptimeMillis(), MotionEvent.ACTION_MOVE, x, y)))
                }
            }
            check(inject(automation, motion(downTime, SystemClock.uptimeMillis(), MotionEvent.ACTION_UP, x, y)))
        } catch (_: Exception) {
            inject(automation, motion(downTime, SystemClock.uptimeMillis(), MotionEvent.ACTION_CANCEL, x, y))
            throw Failure("the gesture was only partly delivered")
        }
    }

    private fun pinch(
        automation: UiAutomation,
        startAX: Int,
        startAY: Int,
        endAX: Int,
        endAY: Int,
        startBX: Int,
        startBY: Int,
        endBX: Int,
        endBY: Int,
        durationMillis: Long,
    ) {
        val propA =
            MotionEvent.PointerProperties().apply {
                id = 0
                toolType = MotionEvent.TOOL_TYPE_FINGER
            }
        val propB =
            MotionEvent.PointerProperties().apply {
                id = 1
                toolType = MotionEvent.TOOL_TYPE_FINGER
            }
        val oneProp = arrayOf(propA)
        val twoProps = arrayOf(propA, propB)
        var ax = startAX.toFloat()
        var ay = startAY.toFloat()
        var bx = startBX.toFloat()
        var by = startBY.toFloat()
        var activePointers = 0
        val downTime = SystemClock.uptimeMillis()
        if (!inject(automation, multiMotion(downTime, downTime, MotionEvent.ACTION_DOWN, oneProp, arrayOf(pointerCoords(ax, ay))))) {
            throw Failure("touch was not accepted")
        }
        activePointers = 1
        try {
            SystemClock.sleep(FRAME_MILLIS)
            val pointerDown = MotionEvent.ACTION_POINTER_DOWN or (1 shl MotionEvent.ACTION_POINTER_INDEX_SHIFT)
            check(
                inject(
                    automation,
                    multiMotion(
                        downTime,
                        SystemClock.uptimeMillis(),
                        pointerDown,
                        twoProps,
                        arrayOf(pointerCoords(ax, ay), pointerCoords(bx, by)),
                    ),
                ),
            )
            activePointers = 2
            val moveStart = SystemClock.uptimeMillis()
            val steps = (durationMillis / FRAME_MILLIS).coerceAtLeast(1)
            for (step in 1..steps) {
                val due = moveStart + durationMillis * step / steps
                SystemClock.sleep((due - SystemClock.uptimeMillis()).coerceAtLeast(0))
                val fraction = step.toFloat() / steps
                ax = startAX + (endAX - startAX) * fraction
                ay = startAY + (endAY - startAY) * fraction
                bx = startBX + (endBX - startBX) * fraction
                by = startBY + (endBY - startBY) * fraction
                check(
                    inject(
                        automation,
                        multiMotion(
                            downTime,
                            SystemClock.uptimeMillis(),
                            MotionEvent.ACTION_MOVE,
                            twoProps,
                            arrayOf(pointerCoords(ax, ay), pointerCoords(bx, by)),
                        ),
                    ),
                )
            }
            // Hold briefly at the end coordinates so velocity trackers see near-zero release velocity.
            SystemClock.sleep(PINCH_SETTLE_MILLIS)
            check(
                inject(
                    automation,
                    multiMotion(
                        downTime,
                        SystemClock.uptimeMillis(),
                        MotionEvent.ACTION_MOVE,
                        twoProps,
                        arrayOf(pointerCoords(ax, ay), pointerCoords(bx, by)),
                    ),
                ),
            )
            val pointerUp = MotionEvent.ACTION_POINTER_UP or (1 shl MotionEvent.ACTION_POINTER_INDEX_SHIFT)
            check(
                inject(
                    automation,
                    multiMotion(
                        downTime,
                        SystemClock.uptimeMillis(),
                        pointerUp,
                        twoProps,
                        arrayOf(pointerCoords(ax, ay), pointerCoords(bx, by)),
                    ),
                ),
            )
            activePointers = 1
            SystemClock.sleep(FRAME_MILLIS)
            check(
                inject(
                    automation,
                    multiMotion(
                        downTime,
                        SystemClock.uptimeMillis(),
                        MotionEvent.ACTION_UP,
                        oneProp,
                        arrayOf(pointerCoords(ax, ay)),
                    ),
                ),
            )
        } catch (_: Exception) {
            val cancelProps = if (activePointers >= 2) twoProps else oneProp
            val cancelCoords =
                if (activePointers >= 2) {
                    arrayOf(pointerCoords(ax, ay), pointerCoords(bx, by))
                } else {
                    arrayOf(pointerCoords(ax, ay))
                }
            inject(automation, multiMotion(downTime, SystemClock.uptimeMillis(), MotionEvent.ACTION_CANCEL, cancelProps, cancelCoords))
            throw Failure("the pinch gesture was only partly delivered")
        }
    }

    private fun pointerCoords(
        x: Float,
        y: Float,
    ) = MotionEvent.PointerCoords().apply {
        this.x = x
        this.y = y
        pressure = 1f
        size = 1f
    }

    private fun multiMotion(
        downTime: Long,
        eventTime: Long,
        action: Int,
        properties: Array<MotionEvent.PointerProperties>,
        coords: Array<MotionEvent.PointerCoords>,
    ) = MotionEvent.obtain(
        downTime,
        eventTime,
        action,
        properties.size,
        properties,
        coords,
        0,
        0,
        1f,
        1f,
        0,
        0,
        InputDevice.SOURCE_TOUCHSCREEN,
        0,
    )

    private fun motion(
        downTime: Long,
        eventTime: Long,
        action: Int,
        x: Float,
        y: Float,
    ) = MotionEvent.obtain(downTime, eventTime, action, x, y, 0).apply { source = InputDevice.SOURCE_TOUCHSCREEN }

    private fun inject(
        automation: UiAutomation,
        event: MotionEvent,
    ): Boolean =
        try {
            automation.injectInputEvent(event, true)
        } finally {
            event.recycle()
        }

    private fun key(
        automation: UiAutomation,
        event: KeyEvent,
    ) {
        val sourced = KeyEvent.changeFlags(event, event.flags).apply { source = InputDevice.SOURCE_KEYBOARD }
        if (!automation.injectInputEvent(sourced, true)) throw Failure("the key was not accepted")
    }

    private fun input(
        automation: UiAutomation,
        text: String,
        clear: Boolean,
    ) {
        if (clear) {
            val field =
                automation.rootInActiveWindow?.findFocus(AccessibilityNodeInfo.FOCUS_INPUT)?.takeIf { it.isEditable }
                    ?: throw Failure("no text field is focused")
            val arguments = Bundle().apply { putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, text) }
            if (!field.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, arguments)) throw Failure("the field did not accept new text")
            return
        }
        val events =
            KeyCharacterMap.load(KeyCharacterMap.VIRTUAL_KEYBOARD).getEvents(text.toCharArray())
                ?: throw Failure("these characters cannot be typed")
        for (event in events) {
            val sourced = KeyEvent.changeFlags(event, event.flags).apply { source = InputDevice.SOURCE_KEYBOARD }
            if (!automation.injectInputEvent(sourced, true)) throw Failure("typing was only partly delivered")
        }
    }

    private fun JsonObject.int(key: String) = getValue(key).jsonPrimitive.int

    private fun JsonObject.string(key: String) = getValue(key).jsonPrimitive.content
}
