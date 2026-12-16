package io.github.colonelpanic8.freefall.skydive

import android.app.KeyguardManager
import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.os.Build
import android.os.PowerManager
import android.os.SystemClock
import android.widget.Toast
import androidx.core.graphics.createBitmap
import io.github.colonelpanic8.freefall.control.CaptureRejected
import io.github.colonelpanic8.freefall.control.PortalCommand
import io.github.colonelpanic8.freefall.control.ScreenPoint
import io.github.colonelpanic8.freefall.control.ScreenTransport
import io.github.colonelpanic8.freefall.data.FreefallSettings
import io.github.colonelpanic8.freefall.data.OverlayRestMode
import io.github.colonelpanic8.freefall.skydive.overlay.FreefallHudOverlay
import io.github.colonelpanic8.freefall.skydive.overlay.HudActions
import io.github.colonelpanic8.freefall.skydive.overlay.HudTone
import io.github.colonelpanic8.freefall.skydive.overlay.SkydiveInkOverlay
import io.github.colonelpanic8.freefall.skydive.overlay.overlayPermissionGranted
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.webrtc.JavaI420Buffer
import org.webrtc.VideoFrame
import org.webrtc.YuvHelper
import java.nio.ByteBuffer
import kotlin.math.hypot

internal class ScreenRoute(
    val name: String,
    val transport: ScreenTransport,
    val problem: suspend () -> String? = { null },
    val report: (String?) -> Unit = {},
    val capture: suspend () -> ScreenFrame = {
        val png = transport.screenshot()
        ScreenFrame.scaled(checkNotNull(BitmapFactory.decodeByteArray(png, 0, png.size)))
    },
    val supportsPinch: Boolean = false,
)

internal class AndroidSkydiveSession(
    context: Context,
    private val factory: ScreenWebRtcFactory,
    private val signaler: SkydiveSignaler,
    private val routes: List<ScreenRoute>,
    private val settings: FreefallSettings,
    private val backgroundSince: StateFlow<Long?> = MutableStateFlow(0L),
    private val microphone: () -> String? = { "This session has no microphone." },
    private val unavailable: () -> String?,
    private val onOpenApp: (openSettings: Boolean) -> Unit = {},
    private val onEndRequested: () -> Unit = {},
    private val onMuteChanged: (Boolean) -> Unit = {},
) : SkydiveSession {
    private val keyguard = checkNotNull(context.getSystemService(KeyguardManager::class.java))
    private val power = checkNotNull(context.getSystemService(PowerManager::class.java))
    private val app = context.applicationContext
    private val density = app.resources.displayMetrics.density

    private var inkOverlay: SkydiveInkOverlay? = null
    private var hudOverlay: FreefallHudOverlay? = null
    private var keepBannerOnClose = false

    @Volatile private var detail: ScreenDetail? = null
    private lateinit var route: ScreenRoute
    private lateinit var display: SkydiveDisplay
    private lateinit var peer: SkydivePeer
    private var announceListening = false
    private var serviceLabel: String? = null
    private var lastActionLabel: String? = null
    private var activeTone = HudTone.LISTENING
    private val level = { factory.screenLevel.level }

    @Volatile private var userMuted = false

    @Volatile override var streamProblem: String? = null
        private set
    override val backend get() = route.name
    override val supportsPinch get() = ::route.isInitialized && route.supportsPinch

    @Volatile private var silent: String? = null
    override val microphoneProblem
        get() =
            when {
                userMuted -> "Microphone muted"
                else -> silent ?: microphone() ?: "The microphone could not start.".takeIf { factory.screenMicrophoneFailed }
            }
    override val events get() = peer.events

    val isMicrophoneMuted: Boolean get() = userMuted || microphoneProblem != null

    @Volatile private var cursor: ScreenPoint? = null

    @Volatile private var frameFor: Long? = null
    override val visibleSinceMillis: Long? get() = backgroundSince.value?.takeIf { it == frameFor }
    override val overlayProblem: String?
        get() =
            when {
                backgroundSince.value == null -> "Freefall is open"
                !overlayPermissionGranted(app) -> "allow Freefall to display over other apps to see drawings"
                else -> null
            }

    @Volatile private var inputGeneration = 0L

    @Volatile private var sentGeneration = -1L
    override val frameAfterInput get() = sentGeneration == inputGeneration

    private val hudActions =
        object : HudActions {
            override fun onToggleMute() = toggleMute()

            override fun onClearInk() {
                if (Build.VERSION.SDK_INT >= 26) inkOverlay?.clearMarks()
            }

            override fun onOpenApp() = onOpenApp(false)

            override fun onOpenSettings() = onOpenApp(true)

            override fun onEndSession() = onEndRequested()

            override fun onSetEffort(effort: String) = settings.setEffort(effort)

            override fun onSetTapFeedback(enabled: Boolean) = settings.setTapFeedback(enabled)

            override fun onSetShowInk(enabled: Boolean) {
                settings.setShowInk(enabled)
                if (Build.VERSION.SDK_INT >= 26) inkOverlay?.setMarksVisible(enabled)
            }

            override fun onSetRestMode(mode: OverlayRestMode) = settings.setRestMode(mode)

            override fun onBoundsChanged() {
                if (Build.VERSION.SDK_INT >= 26) inkOverlay?.refreshLayout()
            }
        }

    fun toggleMute() {
        if (silent != null) return
        userMuted = !userMuted
        val active = microphoneProblem == null && backgroundSince.value != null
        if (::peer.isInitialized) peer.listen(active)
        onMuteChanged(!active)
        if (Build.VERSION.SDK_INT >= 26 && backgroundSince.value != null) {
            updateHud(listening = active)
        }
    }

    private fun hideOverlays(keepBanner: Boolean = false) {
        if (Build.VERSION.SDK_INT >= 26) {
            inkOverlay?.close()
            if (!keepBanner) hudOverlay?.close()
        }
        inkOverlay = null
        if (!keepBanner) hudOverlay = null
        detail = null
        serviceLabel = null
    }

    private fun checkScreen() {
        unavailable()?.let { throw SkydiveFailure(it) }
        if (keyguard.isKeyguardLocked || !power.isInteractive) throw SkydiveFailure("Unlock the phone before using Freefall.")
    }

    override suspend fun connect(goal: String): SkydiveDisplay =
        withContext(Dispatchers.Default) {
            checkScreen()
            val problems = mutableListOf<String>()
            backgroundSince.filterNotNull().first()
            for (candidate in routes) {
                val problem = candidate.problem()
                if (problem != null) {
                    problems += "${candidate.name}: $problem"
                    continue
                }
                try {
                    candidate.capture().use { display = it.display }
                    candidate.report(null)
                    route = candidate
                    break
                } catch (error: CancellationException) {
                    throw error
                } catch (error: CaptureRejected) {
                    if (error.secure) throw SkydiveFailure("The current app protects its screen from capture.")
                    problems += "${candidate.name} refused screen capture."
                } catch (_: Exception) {
                    candidate.report("Screen capture failed.")
                    problems += "${candidate.name} could not capture the screen."
                }
            }
            if (!::route.isInitialized) throw SkydiveFailure("Freefall could not read the screen. ${problems.joinToString(" ")}")
            silent = microphone()
            if (goal.isBlank()) silent?.let { throw SkydiveFailure("$it Type a request to start Freefall.") }
            peer = SkydivePeer(if (silent == null) factory.listeningScreenFactory else factory.screenFactory)
            peer.connect(signaler, goal, display, route.supportsPinch)
            announceListening = goal.isBlank()
            display
        }

    override suspend fun stream(): Unit =
        withContext(Dispatchers.Default) {
            val video = ScreenVideo(display, overlayPermissionGranted(app))
            val pauses =
                launch(Dispatchers.Main.immediate) {
                    backgroundSince.collect { background ->
                        if (background == null) {
                            peer.listen(false)
                            frameFor = null
                            hideOverlays()
                        }
                    }
                }
            var missedFrame = false
            try {
                while (isActive) {
                    val background = backgroundSince.value ?: backgroundSince.filterNotNull().first()
                    val generation = inputGeneration
                    val started = SystemClock.elapsedRealtime()
                    checkScreen()
                    val frame =
                        try {
                            route.capture()
                        } catch (error: CancellationException) {
                            throw error
                        } catch (error: CaptureRejected) {
                            if (error.secure) throw SkydiveFailure("This app protects its screen from capture.")
                            if (missedFrame) throw SkydiveFailure("Portal refused two consecutive screen captures.")
                            missedFrame = true
                            frameFor = null
                            delay(400)
                            continue
                        } catch (_: Exception) {
                            route.report("Screen capture failed.")
                            throw SkydiveFailure("${route.name} stopped providing screen frames.")
                        }
                    missedFrame = false
                    frame.use {
                        currentCoroutineContext().ensureActive()
                        checkScreen()
                        if (it.display != display) throw SkydiveFailure("The display size changed. Start a new Freefall session.")
                        if (backgroundSince.value == background && inputGeneration == generation) {
                            detail = video.send(it.bitmap, cursor, peer)
                            sentGeneration = generation
                            updateStream(background, started)
                        }
                    }
                    val period = if (backend == "portal") 400L else 100L
                    delay(period - (SystemClock.elapsedRealtime() - started))
                }
            } finally {
                pauses.cancel()
                video.close()
            }
        }

    override fun send(event: String) = peer.send(event)

    private var sampleAt = 0L
    private var warnAfter = 0L
    private var microphoneIssue: String? = null

    private suspend fun updateStream(
        background: Long,
        now: Long,
    ) {
        val resuming = frameFor != background
        val previousIssue = microphoneIssue
        if (resuming || now >= sampleAt) {
            sampleAt = now + 2_000
            peer.sampleMedia()
            microphoneIssue = microphoneProblem
        }
        val problem = microphoneIssue
        val changed = resuming || previousIssue != problem
        if (changed) warnAfter = now + 5_000
        val stats = peer.mediaStats?.takeIf { now >= warnAfter }
        val warning = stats?.problem(problem == null, factory.screenLevel.hasSignal)
        if (!changed && streamProblem == warning) return
        withContext(Dispatchers.Main.immediate) {
            if (backgroundSince.value != background) return@withContext
            frameFor = background
            streamProblem = warning
            peer.listen(problem == null)
            onMuteChanged(problem != null)
            val shown = updateHud(listening = problem == null)
            if (announceListening && (!shown || problem != null)) {
                val cue = problem ?: "Freefall is listening. Read replies in Freefall or its notification."
                Toast.makeText(app, cue, Toast.LENGTH_LONG).show()
            }
            announceListening = false
        }
    }

    private fun ensureInkOverlay(): SkydiveInkOverlay? {
        if (Build.VERSION.SDK_INT < 26 || overlayProblem != null) return null
        val existing = inkOverlay
        if (existing != null) return existing
        return SkydiveInkOverlay(
            context = app,
            display = display,
            detail = { detail },
            occupiedBounds = { hudOverlay?.currentBounds() },
            onOpened = { hudOverlay?.bringToFront() },
        ).also {
            it.setMarksVisible(settings.current.showInk)
            inkOverlay = it
        }
    }

    private fun ensureHudOverlay(): FreefallHudOverlay? {
        if (Build.VERSION.SDK_INT < 26 || overlayProblem != null || !settings.current.floatingPill) return null
        return hudOverlay ?: FreefallHudOverlay(
            context = app,
            actions = hudActions,
            settings = { settings.current },
            loadPosition = settings::loadHudPosition,
            savePosition = settings::saveHudPosition,
        ).also { hudOverlay = it }
    }

    private fun updateHud(
        listening: Boolean = microphoneProblem == null,
        tone: HudTone = if (streamProblem != null || !listening) HudTone.MUTED_OR_WARN else activeTone,
        statusOverride: String? = null,
    ): Boolean {
        if (Build.VERSION.SDK_INT < 26) return false
        val hud = ensureHudOverlay() ?: return false
        val status =
            statusOverride
                ?: streamProblem
                ?: serviceLabel
                ?: if (listening) "Listening" else "Mic off"
        return hud.show(
            status = status,
            tone = tone,
            micActive = listening,
            level = level.takeIf { listening },
            hasWarning = streamProblem != null,
            lastAction = lastActionLabel,
            detail = detail,
        )
    }

    override suspend fun showLabel(text: String?) {
        withContext(Dispatchers.Main.immediate) {
            if (overlayProblem != null) return@withContext
            checkScreen()
            serviceLabel = text
            updateHud()
        }
    }

    override suspend fun showReply(text: String?) {
        val clean = text?.trim()?.takeIf { it.isNotEmpty() } ?: return
        withContext(Dispatchers.Main.immediate) {
            if (Build.VERSION.SDK_INT >= 26 && overlayProblem == null) {
                ensureHudOverlay()?.showReplyPeek(clean)
            }
        }
    }

    override suspend fun showStopReason(reason: String) {
        withContext(Dispatchers.Main.immediate) {
            if (backgroundSince.value == null) return@withContext
            if (Build.VERSION.SDK_INT >= 26 && overlayPermissionGranted(app)) {
                inkOverlay?.close()
                inkOverlay = null
                val hud =
                    hudOverlay ?: FreefallHudOverlay(
                        context = app,
                        actions = hudActions,
                        settings = { settings.current },
                        loadPosition = settings::loadHudPosition,
                        savePosition = settings::saveHudPosition,
                    ).also { hudOverlay = it }
                keepBannerOnClose = hud.showStopBanner("Freefall stopped", reason, isError = true)
            } else {
                Toast.makeText(app, reason, Toast.LENGTH_LONG).show()
            }
        }
    }

    override suspend fun showInput(visual: InputVisual) {
        withContext(Dispatchers.Main.immediate) {
            if (Build.VERSION.SDK_INT < 26 || overlayProblem != null) return@withContext
            hudOverlay?.stepAsideFor(visual)
            if (visual is InputVisual.Swipe) {
                val distPx = hypot((visual.end.x - visual.start.x).toDouble(), (visual.end.y - visual.start.y).toDouble())
                if (distPx > 24.0 * density) {
                    inkOverlay?.fadeAndClearMarks()
                }
            } else if (visual is InputVisual.Pinch) {
                inkOverlay?.fadeAndClearMarks()
            }
            if (settings.current.tapFeedback) {
                ensureInkOverlay()?.showInput(visual)
            }
            activeTone = HudTone.ACTING
            lastActionLabel =
                when (visual) {
                    is InputVisual.Tap -> {
                        val verb = if (visual.longPress) "Long press" else "Tap"
                        "$verb (${visual.at.x}, ${visual.at.y})"
                    }

                    is InputVisual.Swipe -> {
                        "Swipe (${visual.start.x}, ${visual.start.y}) -> (${visual.end.x}, ${visual.end.y})"
                    }

                    is InputVisual.Pinch -> {
                        val verb = if (visual.zoomIn) "Zoom in" else "Zoom out"
                        val cx = (visual.startA.x + visual.startB.x) / 2
                        val cy = (visual.startA.y + visual.startB.y) / 2
                        "$verb ($cx, $cy)"
                    }
                }
            updateHud(
                tone = HudTone.ACTING,
                statusOverride =
                    when (visual) {
                        is InputVisual.Tap -> if (visual.longPress) "Long pressing" else "Tapping"
                        is InputVisual.Swipe -> "Swiping"
                        is InputVisual.Pinch -> if (visual.zoomIn) "Zooming in" else "Zooming out"
                    },
            )
        }
    }

    override suspend fun draw(ink: SkydiveInk): String? =
        withContext(Dispatchers.Main.immediate) {
            if (ink == SkydiveInk.Clear) {
                if (Build.VERSION.SDK_INT >= 26) inkOverlay?.apply(ink)
                return@withContext null
            }
            overlayProblem?.let { return@withContext it }
            if (Build.VERSION.SDK_INT < 26) return@withContext "Freefall drawings require Android 8 or later"
            checkScreen()
            val layer = ensureInkOverlay() ?: return@withContext "Android refused the drawing overlay"
            if (layer.apply(ink)) null else "Android refused the drawing overlay"
        }

    override fun moveCursor(
        x: Int,
        y: Int,
    ) {
        cursor = ScreenPoint(x, y)
    }

    override suspend fun perform(command: PortalCommand) {
        checkScreen()
        if (!peer.connected) throw SkydiveDisconnected()
        if (command.method == "keyboard/input" || command.method == "keyboard/key") {
            withContext(Dispatchers.Main.immediate) {
                if (Build.VERSION.SDK_INT >= 26 && overlayProblem == null) {
                    activeTone = HudTone.ACTING
                    lastActionLabel = if (command.method == "keyboard/input") "Typing" else "Key press"
                    updateHud(tone = HudTone.ACTING, statusOverride = "Typing")
                }
            }
        }
        try {
            route.transport.command(command)
            inputGeneration++
        } finally {
            withContext(Dispatchers.Main.immediate) {
                activeTone = HudTone.LISTENING
                if (Build.VERSION.SDK_INT >= 26 && overlayProblem == null) {
                    updateHud(tone = if (microphoneProblem == null && streamProblem == null) HudTone.LISTENING else HudTone.MUTED_OR_WARN)
                }
            }
        }
    }

    override suspend fun close() {
        withContext(Dispatchers.Main.immediate) {
            hideOverlays(keepBanner = keepBannerOnClose)
        }
        withContext(Dispatchers.Default) {
            if (::peer.isInitialized) peer.close()
        }
    }
}

private class ScreenVideo(
    private val display: SkydiveDisplay,
    private val placeText: Boolean,
) {
    private val image = createBitmap(display.width, display.height)
    private val canvas = Canvas(image)
    private val rgba = ByteBuffer.allocateDirect(image.byteCount)
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE }

    fun send(
        bitmap: Bitmap,
        pointer: ScreenPoint?,
        peer: SkydivePeer,
    ): ScreenDetail? {
        canvas.drawBitmap(bitmap, null, android.graphics.Rect(0, 0, image.width, image.height), null)
        pointer?.let {
            paint.color = Color.BLACK
            paint.strokeWidth = 4f
            canvas.drawCircle(it.x.toFloat(), it.y.toFloat(), 7f, paint)
            paint.color = Color.WHITE
            paint.strokeWidth = 2f
            canvas.drawCircle(it.x.toFloat(), it.y.toFloat(), 7f, paint)
        }
        rgba.clear()
        image.copyPixelsToBuffer(rgba)
        rgba.rewind()
        val buffer = JavaI420Buffer.allocate(image.width, image.height)
        val frame = VideoFrame(buffer, 0, System.nanoTime())
        try {
            YuvHelper.ABGRToI420(
                rgba,
                image.rowBytes,
                buffer.dataY,
                buffer.strideY,
                buffer.dataU,
                buffer.strideU,
                buffer.dataV,
                buffer.strideV,
                image.width,
                image.height,
            )
            peer.frame(frame)
            return if (placeText) ScreenDetail(display, buffer.dataY, buffer.strideY) else null
        } finally {
            frame.release()
        }
    }

    fun close() = image.recycle()
}
