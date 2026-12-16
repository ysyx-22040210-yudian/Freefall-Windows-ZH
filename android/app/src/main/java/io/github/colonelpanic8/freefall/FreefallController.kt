package io.github.colonelpanic8.freefall

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import androidx.core.content.ContextCompat
import io.github.colonelpanic8.freefall.auth.ChatGptAccount
import io.github.colonelpanic8.freefall.auth.ChatGptAccountStore
import io.github.colonelpanic8.freefall.auth.ChatGptSignIn
import io.github.colonelpanic8.freefall.auth.SignInState
import io.github.colonelpanic8.freefall.auth.SubscriptionAccess
import io.github.colonelpanic8.freefall.control.PortalClient
import io.github.colonelpanic8.freefall.control.PortalHealth
import io.github.colonelpanic8.freefall.control.ScreenControlStatus
import io.github.colonelpanic8.freefall.control.ScreenRouteStatus
import io.github.colonelpanic8.freefall.control.ShizukuControlHost
import io.github.colonelpanic8.freefall.data.FreefallSettings
import io.github.colonelpanic8.freefall.service.FreefallService
import io.github.colonelpanic8.freefall.service.NotificationSnapshot
import io.github.colonelpanic8.freefall.skydive.AndroidSkydiveSession
import io.github.colonelpanic8.freefall.skydive.PhoneActionStep
import io.github.colonelpanic8.freefall.skydive.ScreenRoute
import io.github.colonelpanic8.freefall.skydive.ScreenWebRtcFactory
import io.github.colonelpanic8.freefall.skydive.SessionOutcome
import io.github.colonelpanic8.freefall.skydive.SessionPhase
import io.github.colonelpanic8.freefall.skydive.SessionResult
import io.github.colonelpanic8.freefall.skydive.SkydiveAgent
import io.github.colonelpanic8.freefall.skydive.SkydiveSignaling
import io.github.colonelpanic8.freefall.skydive.overlay.overlayPermissionGranted
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import okhttp3.OkHttpClient

data class SessionUiState(
    val active: Boolean = false,
    val phase: SessionPhase = SessionPhase.CONNECTING,
    val statusLine: String = "",
    val latestReply: String? = null,
    val steps: List<PhoneActionStep> = emptyList(),
    val effects: Int = 0,
    val micMuted: Boolean = false,
    val lastResult: SessionResult? = null,
    val errorBanner: String? = null,
)

class FreefallController(
    private val app: Context,
    val settings: FreefallSettings,
    val accountStore: ChatGptAccountStore,
    val shizukuHost: ShizukuControlHost?,
    private val webRtcFactory: ScreenWebRtcFactory,
    val backgroundSince: StateFlow<Long?>,
) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val portalHttp by lazy { OkHttpClient() }
    private val signInHelper = ChatGptSignIn(save = accountStore::save)
    private var signInJob: Job? = null

    private val mutableSession = MutableStateFlow(SessionUiState())
    val sessionState: StateFlow<SessionUiState> = mutableSession.asStateFlow()

    private val mutableScreenControl = MutableStateFlow(ScreenControlStatus())
    val screenControl: StateFlow<ScreenControlStatus> = mutableScreenControl.asStateFlow()

    val account: StateFlow<ChatGptAccount?> = accountStore.account
    val signInState: StateFlow<SignInState> = signInHelper.state

    private var activeJob: Job? = null
    private var activeAgent: SkydiveAgent? = null
    private var activeSession: AndroidSkydiveSession? = null
    private val routeErrors = mutableMapOf<String, String>()

    fun refreshScreenControl() {
        scope.launch {
            val routes =
                settings.current.backends.map { id ->
                    if (id == "portal") {
                        probePortalRoute()
                    } else {
                        probeShizukuRoute()
                    }
                }
            mutableScreenControl.value = ScreenControlStatus(routes)
        }
    }

    fun startSignIn() {
        if (signInJob?.isActive == true) return
        signInJob = scope.launch { signInHelper.run() }
    }

    fun cancelSignIn() {
        signInJob?.cancel()
        signInJob = null
        signInHelper.reset()
    }

    fun signOut() {
        cancelSignIn()
        endSession()
        accountStore.clear()
    }

    fun requestShizukuAccess() {
        val host = shizukuHost ?: return
        scope.launch {
            host.requestAccess()
            refreshScreenControl()
        }
    }

    fun restartShizukuHelper() {
        val host = shizukuHost ?: return
        scope.launch {
            runCatching { host.restartHelper() }
            refreshScreenControl()
        }
    }

    fun clearErrorBanner() {
        mutableSession.value = mutableSession.value.copy(errorBanner = null)
    }

    fun startOrFollowUp(
        prompt: String?,
        returnToSharedApp: () -> Unit,
    ) {
        val clean = prompt?.trim().orEmpty()
        val runningAgent = activeAgent
        if (runningAgent != null && mutableSession.value.active) {
            if (clean.isNotEmpty()) {
                runningAgent.sendFollowUp(clean)
            }
            returnToSharedApp()
            return
        }
        if (!accountStore.signedIn) {
            mutableSession.value = mutableSession.value.copy(errorBanner = "Sign in to ChatGPT before starting Freefall.")
            return
        }
        mutableSession.value =
            SessionUiState(
                active = true,
                phase = SessionPhase.CONNECTING,
                statusLine = "Starting Freefall…",
                micMuted = !settings.current.liveMic || !hasMicPermission(),
            )
        activeJob =
            scope.launch {
                val promoted = FreefallService.ensureStarted(app)
                if (!promoted) {
                    mutableSession.value =
                        SessionUiState(
                            active = false,
                            errorBanner = "Android did not allow Freefall to run in the background.",
                        )
                    return@launch
                }
                val session = createSession()
                val agent = SkydiveAgent(session)
                activeSession = session
                activeAgent = agent
                returnToSharedApp()
                try {
                    val result =
                        agent.run(clean) { progress ->
                            mutableSession.value =
                                mutableSession.value.copy(
                                    active = true,
                                    phase = progress.phase,
                                    statusLine = progress.statusLine,
                                    latestReply = progress.latestReply ?: mutableSession.value.latestReply,
                                    steps = progress.steps,
                                    effects = progress.effects,
                                )
                        }
                    mutableSession.value =
                        SessionUiState(
                            active = false,
                            latestReply = result.latestReply ?: mutableSession.value.latestReply,
                            steps = result.steps,
                            effects = result.effects,
                            lastResult = result,
                            errorBanner =
                                result.summary.takeIf {
                                    result.outcome == SessionOutcome.FAILED ||
                                        result.outcome == SessionOutcome.UNKNOWN
                                },
                        )
                } catch (error: CancellationException) {
                    throw error
                } finally {
                    if (activeAgent === agent) {
                        activeAgent = null
                        activeSession = null
                        activeJob = null
                    }
                    FreefallService.stop(app)
                    refreshScreenControl()
                }
            }
    }

    fun endSession() {
        activeAgent?.cancel()
        if (activeAgent == null && mutableSession.value.active) {
            activeJob?.cancel()
            mutableSession.value = mutableSession.value.copy(active = false)
            FreefallService.stop(app)
        }
    }

    fun toggleMute() {
        activeSession?.toggleMute()
    }

    fun interruptSession(reason: String) {
        activeAgent?.cancel()
        mutableSession.value = mutableSession.value.copy(active = false, errorBanner = reason)
    }

    fun isSessionActive(): Boolean = mutableSession.value.active

    fun wantsMicrophone(): Boolean = settings.current.liveMic && hasMicPermission() && mutableSession.value.active

    fun notificationSnapshot(): NotificationSnapshot {
        val state = mutableSession.value
        val paused = backgroundSince.value == null
        val title =
            when {
                paused -> "Paused · open in Freefall"
                state.phase == SessionPhase.CONNECTING -> "Connecting · Freefall"
                state.phase == SessionPhase.ACTING -> "Acting · Freefall"
                state.micMuted -> "Mic off · Freefall"
                else -> "Listening · Freefall"
            }
        val details =
            when {
                paused -> state.latestReply ?: "Sharing paused while Freefall is open."
                else -> state.latestReply ?: state.statusLine.ifBlank { "Sharing your screen with Skydive." }
            }
        return NotificationSnapshot(
            title = title,
            details = details,
            pausedInApp = paused,
            micMuted = state.micMuted,
            canToggleMic = settings.current.liveMic && hasMicPermission(),
        )
    }

    private fun hasMicPermission(): Boolean =
        ContextCompat.checkSelfPermission(app, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED

    private fun microphoneProblem(): String? =
        when {
            !settings.current.liveMic -> "The microphone is off in Freefall."
            !hasMicPermission() -> "Allow Freefall to use the microphone."
            FreefallService.microphoneRefused -> "Android did not allow background microphone access."
            else -> null
        }

    private fun createSession(): AndroidSkydiveSession {
        val current = settings.current
        val routes =
            current.backends.mapNotNull { name ->
                val report: (String?) -> Unit = { err ->
                    if (err == null) routeErrors.remove(name) else routeErrors[name] = err
                }
                if (name == "portal") {
                    ScreenRoute(name, portalClient(), ::portalProblem, report)
                } else {
                    val host = shizukuHost ?: return@mapNotNull null
                    ScreenRoute(name, host.asTransport(), host::unavailableReason, report, host::videoFrame, supportsPinch = true)
                }
            }
        val signaling =
            SkydiveSignaling(
                access = SubscriptionAccess(accountStore),
                effort = current.effort,
                replies = if (overlayPermissionGranted(app)) SkydiveSignaling.Replies.OVERLAY else SkydiveSignaling.Replies.IN_APP,
            )
        return AndroidSkydiveSession(
            context = app,
            factory = webRtcFactory,
            signaler = signaling,
            routes = routes,
            settings = settings,
            backgroundSince = backgroundSince,
            microphone = ::microphoneProblem,
            unavailable = {
                if (!accountStore.signedIn) "Freefall stopped because you signed out of ChatGPT." else null
            },
            onOpenApp = { openSettings ->
                val intent =
                    Intent(app, MainActivity::class.java).apply {
                        addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP)
                        if (openSettings) putExtra(MainActivity.EXTRA_OPEN_SETTINGS, true)
                    }
                app.startActivity(intent)
            },
            onEndRequested = ::endSession,
            onMuteChanged = { muted ->
                mutableSession.value = mutableSession.value.copy(micMuted = muted)
            },
        )
    }

    private fun portalClient() =
        PortalClient(
            port = settings.current.portalPort,
            token = { settings.portalToken() ?: error("Save Portal's token in Freefall settings.") },
            client = portalHttp,
        )

    private suspend fun portalHealth(): PortalHealth? {
        val token = settings.portalToken() ?: return null
        return PortalClient(settings.current.portalPort, { token }, portalHttp).health()
    }

    private suspend fun portalProblem(): String? =
        when (portalHealth()) {
            null -> "Save Portal's token in settings to use Portal."
            PortalHealth.READY -> null
            PortalHealth.UNAUTHORIZED -> "Portal rejected the saved token."
            PortalHealth.UNREACHABLE -> "Portal is not responding on 127.0.0.1:${settings.current.portalPort}."
        }

    private suspend fun probeShizukuRoute(): ScreenRouteStatus {
        val host = shizukuHost
        if (host == null) {
            return ScreenRouteStatus("shizuku", "Shizuku", ScreenRouteStatus.Health.SETUP_NEEDED, "Requires Android 11 or later.")
        }
        val status = host.accessStatus()
        val lastErr = routeErrors["shizuku"]
        return when {
            status != ShizukuControlHost.ALLOWED -> {
                ScreenRouteStatus("shizuku", "Shizuku", ScreenRouteStatus.Health.SETUP_NEEDED, status)
            }

            lastErr != null -> {
                ScreenRouteStatus("shizuku", "Shizuku", ScreenRouteStatus.Health.ERROR, lastErr)
            }

            else -> {
                ScreenRouteStatus("shizuku", "Shizuku", ScreenRouteStatus.Health.READY, status)
            }
        }
    }

    private suspend fun probePortalRoute(): ScreenRouteStatus {
        val problem = portalProblem()
        return when {
            problem == null -> {
                ScreenRouteStatus(
                    "portal",
                    "Portal",
                    ScreenRouteStatus.Health.READY,
                    "Connected on port ${settings.current.portalPort}.",
                )
            }

            !settings.current.hasPortalToken -> {
                ScreenRouteStatus("portal", "Portal", ScreenRouteStatus.Health.SETUP_NEEDED, problem)
            }

            else -> {
                ScreenRouteStatus("portal", "Portal", ScreenRouteStatus.Health.ERROR, problem)
            }
        }
    }
}
