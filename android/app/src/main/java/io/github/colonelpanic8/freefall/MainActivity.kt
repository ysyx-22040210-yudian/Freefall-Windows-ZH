package io.github.colonelpanic8.freefall

import android.Manifest
import android.content.ActivityNotFoundException
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.ContextCompat
import io.github.colonelpanic8.freefall.service.FreefallService
import io.github.colonelpanic8.freefall.skydive.overlay.overlayPermissionGranted
import io.github.colonelpanic8.freefall.ui.DictateSpeech
import io.github.colonelpanic8.freefall.ui.DictationResult
import io.github.colonelpanic8.freefall.ui.FreefallApp
import io.github.colonelpanic8.freefall.ui.FreefallTheme

class MainActivity : ComponentActivity() {
    private val freefall get() = application as FreefallApplication
    private var settingsOpen by mutableStateOf(false)
    private var permissionRevision by mutableIntStateOf(0)
    private var pendingPrompt: String? = null
    private var awaitingMicPermission = false
    private var dictating = false

    private val micPermission =
        registerForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
            val waiting = awaitingMicPermission
            val prompt = pendingPrompt
            awaitingMicPermission = false
            pendingPrompt = null
            permissionRevision++
            if (!waiting) return@registerForActivityResult
            if (!granted && prompt == null) {
                Toast.makeText(this, "Allow microphone access or type a request to start Freefall.", Toast.LENGTH_LONG).show()
            } else {
                freefall.controller.startOrFollowUp(prompt, ::returnToSharedApp)
            }
        }

    private val notificationPermission =
        registerForActivityResult(ActivityResultContracts.RequestPermission()) {
            permissionRevision++
        }

    private val dictation =
        registerForActivityResult(DictateSpeech()) { result ->
            dictating = false
            when (result) {
                is DictationResult.Heard -> submit(result.text)
                DictationResult.Cancelled -> Unit
                is DictationResult.Failed -> Toast.makeText(this, result.reason, Toast.LENGTH_LONG).show()
            }
        }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        if (intent?.getBooleanExtra(EXTRA_OPEN_SETTINGS, false) == true) {
            settingsOpen = true
        }
        requestNotificationPermissionIfNeeded()
        val controller = freefall.controller
        setContent {
            val settings by controller.settings.state.collectAsState()
            val session by controller.sessionState.collectAsState()
            val account by controller.account.collectAsState()
            val signInState by controller.signInState.collectAsState()
            val screenControl by controller.screenControl.collectAsState()
            // Read permissionRevision to re-evaluate overlay grant after returning from Android settings.
            val canDrawOverlay = permissionRevision >= 0 && overlayPermissionGranted(this)

            FreefallTheme(mode = settings.themeMode) {
                FreefallApp(
                    session = session,
                    settings = settings,
                    account = account,
                    signInState = signInState,
                    screenControl = screenControl,
                    canDrawOverlay = canDrawOverlay,
                    shizukuSupported = freefall.shizukuHost != null,
                    settingsOpen = settingsOpen,
                    onOpenSettings = { settingsOpen = true },
                    onCloseSettings = { settingsOpen = false },
                    onStartSignIn = controller::startSignIn,
                    onCancelSignIn = controller::cancelSignIn,
                    onSignOut = controller::signOut,
                    onRequestShizuku = controller::requestShizukuAccess,
                    onRestartShizuku = controller::restartShizukuHelper,
                    onRefreshRoutes = controller::refreshScreenControl,
                    onSavePortal = { port, token ->
                        controller.settings.setPortalPort(port)
                        if (token.isNotBlank()) controller.settings.setPortalToken(token)
                    },
                    onLiveMicChange = controller.settings::setLiveMic,
                    onEffortChange = controller.settings::setEffort,
                    onPreferredRouteChange = { first ->
                        controller.settings.setBackends(if (first == "portal") listOf("portal", "shizuku") else listOf("shizuku", "portal"))
                        controller.refreshScreenControl()
                    },
                    onFloatingPillChange = controller.settings::setFloatingPill,
                    onRestModeChange = controller.settings::setRestMode,
                    onTapFeedbackChange = controller.settings::setTapFeedback,
                    onShowInkChange = controller.settings::setShowInk,
                    onClearOnStopChange = controller.settings::setClearOnStop,
                    onThemeModeChange = controller.settings::setThemeMode,
                    onSubmit = ::submit,
                    onDictate = ::launchDictation,
                    onResume = ::returnToSharedApp,
                    onEndSession = controller::endSession,
                    onDismissError = controller::clearErrorBanner,
                )
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        if (intent.getBooleanExtra(EXTRA_OPEN_SETTINGS, false)) {
            settingsOpen = true
        }
    }

    override fun onStart() {
        super.onStart()
        freefall.backgroundSince.value = null
        freefall.shizukuHost?.attach(this)
    }

    override fun onResume() {
        super.onResume()
        permissionRevision++
        FreefallService.retryUpgrade(this)
        freefall.controller.refreshScreenControl()
    }

    override fun onStop() {
        freefall.shizukuHost?.detach(this)
        if (!dictating) freefall.backgroundSince.value = System.currentTimeMillis()
        super.onStop()
    }

    private fun submit(text: String?) {
        val controller = freefall.controller
        val needsMic =
            !controller.sessionState.value.active &&
                controller.settings.current.liveMic &&
                ContextCompat.checkSelfPermission(this, Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED
        if (needsMic) {
            pendingPrompt = text
            awaitingMicPermission = true
            micPermission.launch(Manifest.permission.RECORD_AUDIO)
        } else {
            controller.startOrFollowUp(text, ::returnToSharedApp)
        }
    }

    private fun launchDictation() {
        dictating = true
        try {
            dictation.launch("What should Freefall do on your phone?")
        } catch (_: ActivityNotFoundException) {
            dictating = false
            Toast.makeText(this, "No speech recognition app is installed.", Toast.LENGTH_LONG).show()
        }
    }

    private fun returnToSharedApp() {
        if (!isDestroyed && !isFinishing && !moveTaskToBack(true)) {
            Toast.makeText(this, "Switch to the app you want to share to resume Freefall.", Toast.LENGTH_LONG).show()
        }
    }

    private fun requestNotificationPermissionIfNeeded() {
        if (Build.VERSION.SDK_INT >= 33 &&
            ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) {
            notificationPermission.launch(Manifest.permission.POST_NOTIFICATIONS)
        }
    }

    companion object {
        const val EXTRA_OPEN_SETTINGS = "io.github.colonelpanic8.freefall.OPEN_SETTINGS"
    }
}
