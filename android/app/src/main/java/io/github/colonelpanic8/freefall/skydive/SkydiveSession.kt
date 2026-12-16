package io.github.colonelpanic8.freefall.skydive

import io.github.colonelpanic8.freefall.control.PortalCommand
import io.github.colonelpanic8.freefall.control.ScreenPoint
import kotlinx.coroutines.channels.ReceiveChannel

/** One fixed mapping for a session. Rotation or folding requires a new offer and cursor. */
data class SkydiveDisplay(
    val width: Int,
    val height: Int,
    val screenWidth: Int,
    val screenHeight: Int,
) {
    init {
        require(width > 0 && height > 0 && screenWidth > 0 && screenHeight > 0)
    }
}

fun interface SkydiveSignaler {
    suspend fun answer(
        offer: String,
        goal: String,
        display: SkydiveDisplay,
        supportsPinch: Boolean,
    ): String
}

/** Brief visual cue rendered on the click-through overlay when Skydive performs a touch action. */
sealed interface InputVisual {
    data class Tap(
        val at: ScreenPoint,
        val longPress: Boolean = false,
    ) : InputVisual

    data class Swipe(
        val start: ScreenPoint,
        val end: ScreenPoint,
        val durationMs: Int,
    ) : InputVisual

    data class Pinch(
        val startA: ScreenPoint,
        val endA: ScreenPoint,
        val startB: ScreenPoint,
        val endB: ScreenPoint,
        val durationMs: Int,
        val zoomIn: Boolean,
    ) : InputVisual
}

/** A live Skydive screen session. */
interface SkydiveSession {
    val backend: String
    val events: ReceiveChannel<String>

    /** Whether the active control route supports local @ff pinch-to-zoom gestures. */
    val supportsPinch: Boolean get() = false

    /** Why the user cannot be heard, or null while the microphone is streaming. */
    val microphoneProblem: String? get() = "This session has no microphone."

    /** A locally observed problem delivering the screen or microphone to the service. */
    val streamProblem: String? get() = null

    /** Null pauses commands until the target app is visible and has supplied a frame. */
    val visibleSinceMillis: Long? get() = 0L

    /** Text can still be delivered in Freefall when the overlay is unavailable. */
    val overlayProblem: String? get() = "Freefall is open".takeIf { visibleSinceMillis == null }

    /** Service status labels are independent of positioned ink. */
    suspend fun showLabel(text: String?) {}

    /** Latest full reply text for the overlay HUD pill peek card. */
    suspend fun showReply(text: String?) {}

    /** Brief local notice shown over the target app when a session stops unexpectedly. */
    suspend fun showStopReason(reason: String) {}

    /** Optional visual touch feedback on the click-through layer. */
    suspend fun showInput(visual: InputVisual) {}

    /** A pointer action needs an image captured after the previous input was delivered. */
    val frameAfterInput: Boolean get() = true

    /** Returns why nothing was drawn, or null once the mark is on screen. */
    suspend fun draw(ink: SkydiveInk): String? = "Drawing is unavailable."

    suspend fun connect(goal: String): SkydiveDisplay

    suspend fun stream()

    fun send(event: String): Boolean

    fun moveCursor(
        x: Int,
        y: Int,
    )

    suspend fun perform(command: PortalCommand)

    suspend fun close()
}

open class SkydiveFailure(
    message: String,
) : Exception(message)

class SkydiveRejected(
    val reason: String,
) : IllegalArgumentException(reason)

class SkydiveDisconnected : SkydiveFailure("Skydive disconnected before reporting a result.")
