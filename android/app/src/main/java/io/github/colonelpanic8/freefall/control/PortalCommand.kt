package io.github.colonelpanic8.freefall.control

import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import java.util.Base64

data class ScreenPoint(
    val x: Int,
    val y: Int,
)

/** One screen control primitive command (shared wire shape between Shizuku helper and Portal HTTP). */
data class PortalCommand(
    val method: String,
    val params: JsonObject,
    val gestureMs: Long = 0,
)

object ScreenPrimitives {
    const val TAP_MS = 50L
    const val LONG_PRESS_MS = 1_000
    const val KEYCODE_ENTER = 66
    const val GLOBAL_BACK = 1
    const val GLOBAL_HOME = 2

    fun tap(point: ScreenPoint) =
        PortalCommand(
            "tap",
            buildJsonObject {
                put("x", point.x)
                put("y", point.y)
            },
            gestureMs = TAP_MS,
        )

    fun swipe(
        start: ScreenPoint,
        end: ScreenPoint,
        durationMs: Int,
    ) = PortalCommand(
        "swipe",
        buildJsonObject {
            put("startX", start.x)
            put("startY", start.y)
            put("endX", end.x)
            put("endY", end.y)
            put("duration", durationMs)
        },
        gestureMs = durationMs.toLong(),
    )

    fun pinch(
        startA: ScreenPoint,
        endA: ScreenPoint,
        startB: ScreenPoint,
        endB: ScreenPoint,
        durationMs: Int,
    ) = PortalCommand(
        "pinch",
        buildJsonObject {
            put("startAX", startA.x)
            put("startAY", startA.y)
            put("endAX", endA.x)
            put("endAY", endA.y)
            put("startBX", startB.x)
            put("startBY", startB.y)
            put("endBX", endB.x)
            put("endBY", endB.y)
            put("duration", durationMs)
        },
        gestureMs = durationMs.toLong(),
    )

    fun global(id: Int) = PortalCommand("global", buildJsonObject { put("action", id) })

    fun key(code: Int) = PortalCommand("keyboard/key", buildJsonObject { put("key_code", code) })

    fun inputCommand(
        text: String,
        clear: Boolean,
    ) = PortalCommand(
        "keyboard/input",
        buildJsonObject {
            put("base64_text", Base64.getEncoder().encodeToString(text.toByteArray()))
            put("clear", clear)
        },
    )
}
