package io.github.colonelpanic8.freefall.ui

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.os.Build
import android.widget.Toast
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.KeyboardArrowUp
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.core.net.toUri
import io.github.colonelpanic8.freefall.SessionUiState
import io.github.colonelpanic8.freefall.auth.ChatGptAccount
import io.github.colonelpanic8.freefall.auth.SignInState
import io.github.colonelpanic8.freefall.control.ScreenControlStatus
import io.github.colonelpanic8.freefall.data.OverlayRestMode
import io.github.colonelpanic8.freefall.data.SettingsSnapshot
import io.github.colonelpanic8.freefall.data.ThemeMode
import io.github.colonelpanic8.freefall.skydive.SessionPhase

@Composable
internal fun FreefallApp(
    session: SessionUiState,
    settings: SettingsSnapshot,
    account: ChatGptAccount?,
    signInState: SignInState,
    screenControl: ScreenControlStatus,
    canDrawOverlay: Boolean,
    shizukuSupported: Boolean,
    settingsOpen: Boolean,
    onOpenSettings: () -> Unit,
    onCloseSettings: () -> Unit,
    onStartSignIn: () -> Unit,
    onCancelSignIn: () -> Unit,
    onSignOut: () -> Unit,
    onRequestShizuku: () -> Unit,
    onRestartShizuku: () -> Unit,
    onRefreshRoutes: () -> Unit,
    onSavePortal: (Int, String) -> Unit,
    onLiveMicChange: (Boolean) -> Unit,
    onEffortChange: (String) -> Unit,
    onPreferredRouteChange: (String) -> Unit,
    onFloatingPillChange: (Boolean) -> Unit,
    onRestModeChange: (OverlayRestMode) -> Unit,
    onTapFeedbackChange: (Boolean) -> Unit,
    onShowInkChange: (Boolean) -> Unit,
    onClearOnStopChange: (Boolean) -> Unit,
    onThemeModeChange: (ThemeMode) -> Unit,
    onSubmit: (String?) -> Unit,
    onDictate: () -> Unit,
    onResume: () -> Unit,
    onEndSession: () -> Unit,
    onDismissError: () -> Unit,
) {
    var draft by rememberSaveable { mutableStateOf("") }
    val signedIn = account != null
    val ready = signedIn && screenControl.ready

    Scaffold(
        containerColor = MaterialTheme.colorScheme.background,
        topBar = {
            FreefallTopBar(
                session = session,
                onOpenSettings = onOpenSettings,
            )
        },
    ) { innerPadding ->
        Box(
            modifier =
                Modifier
                    .fillMaxSize()
                    .padding(innerPadding)
                    .imePadding()
                    .navigationBarsPadding(),
            contentAlignment = Alignment.TopCenter,
        ) {
            Column(
                modifier = Modifier.widthIn(max = 560.dp).fillMaxSize(),
            ) {
                Column(
                    modifier =
                        Modifier
                            .weight(1f)
                            .fillMaxWidth()
                            .verticalScroll(rememberScrollState())
                            .padding(horizontal = 16.dp, vertical = 12.dp),
                    verticalArrangement = Arrangement.spacedBy(16.dp),
                ) {
                    session.errorBanner?.let { error ->
                        ErrorBanner(message = error, onDismiss = onDismissError)
                    }

                    if (session.active) {
                        ActiveSessionContent(session = session)
                    } else {
                        ReadyAndSetupContent(
                            settings = settings,
                            account = account,
                            signInState = signInState,
                            screenControl = screenControl,
                            canDrawOverlay = canDrawOverlay,
                            shizukuSupported = shizukuSupported,
                            lastReply = session.latestReply,
                            lastSummary = session.lastResult?.summary,
                            onStartSignIn = onStartSignIn,
                            onCancelSignIn = onCancelSignIn,
                            onRequestShizuku = onRequestShizuku,
                            onOpenSettings = onOpenSettings,
                            onLiveMicChange = onLiveMicChange,
                            onPickSuggestion = { draft = it },
                        )
                    }
                }

                // Bottom controls & composer
                Column(
                    modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 10.dp),
                    verticalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    if (session.active) {
                        val extra = LocalFreefallColors.current
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.spacedBy(10.dp),
                        ) {
                            Button(
                                onClick = onEndSession,
                                modifier = Modifier.weight(1f).heightIn(min = 52.dp),
                                shape = CircleShape,
                                colors = ButtonDefaults.buttonColors(containerColor = extra.danger, contentColor = Color.White),
                            ) {
                                LeadGlyph(LeadGlyphKind.SQUARE, Color.White)
                                Spacer(Modifier.width(8.dp))
                                Text("End Freefall", style = MaterialTheme.typography.labelLarge)
                            }
                            Button(
                                onClick = onResume,
                                modifier = Modifier.weight(1f).heightIn(min = 52.dp),
                                shape = CircleShape,
                            ) {
                                Icon(Icons.Filled.PlayArrow, contentDescription = null, modifier = Modifier.size(18.dp))
                                Spacer(Modifier.width(6.dp))
                                Text("Resume", style = MaterialTheme.typography.labelLarge)
                            }
                        }
                    } else if (ready) {
                        if (settings.liveMic && draft.isBlank()) {
                            Button(
                                onClick = { onSubmit(null) },
                                modifier = Modifier.fillMaxWidth().heightIn(min = 52.dp),
                                shape = CircleShape,
                            ) {
                                LeadGlyph(LeadGlyphKind.FILLED, MaterialTheme.colorScheme.onPrimary)
                                Spacer(Modifier.width(10.dp))
                                Text("Start listening", style = MaterialTheme.typography.titleMedium)
                            }
                        }
                    }

                    if (session.active || ready) {
                        ComposerBar(
                            draft = draft,
                            onDraftChange = { draft = it },
                            placeholder = if (session.active) "Ask a follow-up…" else "Type a request…",
                            onSend = {
                                val text = draft.trim()
                                if (text.isNotEmpty()) {
                                    draft = ""
                                    onSubmit(text)
                                }
                            },
                            onDictate = onDictate,
                        )
                    }
                }
            }
        }
    }

    if (settingsOpen) {
        SettingsSheet(
            settings = settings,
            account = account,
            screenControl = screenControl,
            canDrawOverlay = canDrawOverlay,
            shizukuSupported = shizukuSupported,
            onDismiss = onCloseSettings,
            onEffortChange = onEffortChange,
            onPreferredRouteChange = onPreferredRouteChange,
            onRequestShizuku = onRequestShizuku,
            onRestartShizuku = onRestartShizuku,
            onRefreshRoutes = onRefreshRoutes,
            onSavePortal = onSavePortal,
            onFloatingPillChange = onFloatingPillChange,
            onRestModeChange = onRestModeChange,
            onTapFeedbackChange = onTapFeedbackChange,
            onShowInkChange = onShowInkChange,
            onClearOnStopChange = onClearOnStopChange,
            onThemeModeChange = onThemeModeChange,
            onSignOut = onSignOut,
        )
    }
}

@Composable
private fun FreefallTopBar(
    session: SessionUiState,
    onOpenSettings: () -> Unit,
) {
    val extra = LocalFreefallColors.current
    Row(
        modifier =
            Modifier
                .fillMaxWidth()
                .statusBarsPadding()
                .padding(horizontal = 16.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        FreefallWordmark()
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            if (session.active) {
                Surface(
                    shape = CircleShape,
                    color = MaterialTheme.colorScheme.tertiaryContainer,
                    border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
                ) {
                    Row(
                        modifier = Modifier.padding(horizontal = 10.dp, vertical = 5.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        LeadGlyph(
                            kind = if (session.phase == SessionPhase.CONNECTING) LeadGlyphKind.SPINNER else LeadGlyphKind.FILLED,
                            color = extra.amber,
                        )
                        Text(
                            text = if (session.phase == SessionPhase.CONNECTING) "Connecting" else "Paused",
                            style = MaterialTheme.typography.labelMedium,
                            color = MaterialTheme.colorScheme.onTertiaryContainer,
                        )
                    }
                }
            }
            IconButton(
                onClick = onOpenSettings,
                modifier = Modifier.size(48.dp),
            ) {
                Icon(
                    Icons.Filled.Settings,
                    contentDescription = "Settings",
                    tint = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
    }
}

@Composable
private fun ReadyAndSetupContent(
    settings: SettingsSnapshot,
    account: ChatGptAccount?,
    signInState: SignInState,
    screenControl: ScreenControlStatus,
    canDrawOverlay: Boolean,
    shizukuSupported: Boolean,
    lastReply: String?,
    lastSummary: String?,
    onStartSignIn: () -> Unit,
    onCancelSignIn: () -> Unit,
    onRequestShizuku: () -> Unit,
    onOpenSettings: () -> Unit,
    onLiveMicChange: (Boolean) -> Unit,
    onPickSuggestion: (String) -> Unit,
) {
    val context = LocalContext.current
    val extra = LocalFreefallColors.current
    val colors = MaterialTheme.colorScheme

    // Readiness status chips
    FlowRow(
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        StatusChip(
            label =
                account?.plan?.let { "ChatGPT ${it.replaceFirstChar(Char::uppercase)}" } ?: if (account != null) "ChatGPT" else "Sign in",
            active = account != null,
            accent = if (account != null) colors.primary else extra.amber,
            onClick = { if (account == null) onStartSignIn() else onOpenSettings() },
        )
        StatusChip(
            label = screenControl.activeRoute?.label ?: "Screen control",
            active = screenControl.ready,
            accent = if (screenControl.ready) colors.primary else extra.amber,
            onClick = {
                if (!screenControl.ready && shizukuSupported) onRequestShizuku() else onOpenSettings()
            },
        )
        StatusChip(
            label = if (canDrawOverlay) "Overlay on" else "Overlay off",
            active = canDrawOverlay,
            accent = if (canDrawOverlay) colors.primary else colors.onSurfaceVariant,
            onClick = {
                if (!canDrawOverlay && Build.VERSION.SDK_INT >= 26) context.openOverlayPermissionSettings() else onOpenSettings()
            },
        )
    }

    // Account sign-in flow when not signed in
    if (account == null) {
        SignInCard(
            signInState = signInState,
            onStartSignIn = onStartSignIn,
            onCancelSignIn = onCancelSignIn,
        )
    } else if (!screenControl.ready) {
        BorderedCard {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Text("Enable screen control", style = MaterialTheme.typography.titleMedium)
                Text(
                    "Freefall uses Shizuku (recommended) or local Portal to stream your screen and perform taps.",
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.onSurfaceVariant,
                )
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    if (shizukuSupported) {
                        Button(onClick = onRequestShizuku, shape = CircleShape, modifier = Modifier.heightIn(min = 40.dp)) {
                            Text("Allow Shizuku")
                        }
                    }
                    OutlinedButton(
                        onClick = onOpenSettings,
                        shape = CircleShape,
                        border = BorderStroke(1.dp, colors.outlineVariant),
                        modifier = Modifier.heightIn(min = 40.dp),
                    ) {
                        Text("Configure Portal")
                    }
                }
            }
        }
    }

    // Live mic + Overlay summary card
    BorderedCard {
        Column {
            Row(
                modifier =
                    Modifier
                        .fillMaxWidth()
                        .toggleable(value = settings.liveMic, role = Role.Switch, onValueChange = onLiveMicChange)
                        .padding(vertical = 2.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Icon(DictateIcon, contentDescription = null, tint = colors.primary, modifier = Modifier.size(22.dp))
                Column(Modifier.weight(1f)) {
                    Text("Live microphone", style = MaterialTheme.typography.titleMedium)
                    Text(
                        if (settings.liveMic) "Speak requests over any app" else "Type or dictate requests",
                        style = MaterialTheme.typography.bodyMedium,
                        color = colors.onSurfaceVariant,
                    )
                }
                Switch(checked = settings.liveMic, onCheckedChange = null)
            }
            HorizontalDivider(Modifier.padding(vertical = 10.dp), color = colors.outlineVariant)
            Row(
                modifier = Modifier.fillMaxWidth().padding(vertical = 2.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                FreefallMark(size = 22.dp)
                Column(Modifier.weight(1f)) {
                    Text("Skydive overlay", style = MaterialTheme.typography.titleMedium)
                    Text(
                        if (canDrawOverlay) {
                            if (settings.floatingPill) "Drawings, tap ripples, and HUD pill" else "Drawings and tap ripples"
                        } else {
                            "Replies in Freefall and notification"
                        },
                        style = MaterialTheme.typography.bodyMedium,
                        color = colors.onSurfaceVariant,
                    )
                }
                if (!canDrawOverlay && Build.VERSION.SDK_INT >= 26) {
                    TextButton(onClick = { context.openOverlayPermissionSettings() }) { Text("Allow") }
                } else {
                    Text(
                        settings.effort,
                        style = MaterialTheme.typography.labelMedium,
                        color = colors.onSurfaceVariant,
                        modifier =
                            Modifier
                                .clip(CircleShape)
                                .border(1.dp, colors.outlineVariant, CircleShape)
                                .clickable(onClick = onOpenSettings)
                                .padding(horizontal = 10.dp, vertical = 4.dp),
                    )
                }
            }
        }
    }

    if (account != null && screenControl.ready) {
        FlowRow(
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            listOf("Explain this screen", "Open Clock", "Point out Wi-Fi settings").forEach { sample ->
                Surface(
                    onClick = { onPickSuggestion(sample) },
                    shape = CircleShape,
                    color = colors.surfaceContainerLowest,
                    border = BorderStroke(1.dp, colors.outlineVariant),
                ) {
                    Text(
                        text = sample,
                        style = MaterialTheme.typography.labelMedium,
                        color = colors.onSurface,
                        modifier = Modifier.padding(horizontal = 14.dp, vertical = 8.dp),
                    )
                }
            }
        }
    }

    if (!lastReply.isNullOrBlank()) {
        ReplyCard(reply = lastReply, label = "LAST REPLY")
    }
    if (!lastSummary.isNullOrBlank()) {
        Text(
            text = lastSummary,
            style = MaterialTheme.typography.bodyMedium,
            color = colors.onSurfaceVariant,
            textAlign = TextAlign.Center,
            modifier = Modifier.fillMaxWidth().padding(horizontal = 8.dp),
        )
    }
}

@Composable
private fun SignInCard(
    signInState: SignInState,
    onStartSignIn: () -> Unit,
    onCancelSignIn: () -> Unit,
) {
    val context = LocalContext.current
    val colors = MaterialTheme.colorScheme
    BorderedCard {
        Column(
            modifier = Modifier.fillMaxWidth(),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text("Sign in with ChatGPT", style = MaterialTheme.typography.titleMedium)
            when (signInState) {
                SignInState.Idle -> {
                    Text(
                        "Freefall connects directly to OpenAI Skydive using your ChatGPT subscription.",
                        style = MaterialTheme.typography.bodyMedium,
                        color = colors.onSurfaceVariant,
                    )
                    Button(
                        onClick = onStartSignIn,
                        shape = CircleShape,
                        modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp),
                    ) {
                        Text("Sign in with device code", style = MaterialTheme.typography.labelLarge)
                    }
                }

                SignInState.Requesting -> {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(12.dp),
                    ) {
                        CircularProgressIndicator(modifier = Modifier.size(20.dp), strokeWidth = 2.dp)
                        Text("Requesting sign-in code…", style = MaterialTheme.typography.bodyMedium)
                    }
                }

                is SignInState.Waiting -> {
                    Text(
                        "Enter this one-time code in your browser to approve Freefall:",
                        style = MaterialTheme.typography.bodyMedium,
                        color = colors.onSurfaceVariant,
                    )
                    Surface(
                        shape = MaterialTheme.shapes.small,
                        color = colors.surfaceContainerLowest,
                        border = BorderStroke(1.dp, colors.outlineVariant),
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        SelectionContainer {
                            Text(
                                text = signInState.userCode,
                                style = DeviceCodeTextStyle,
                                color = colors.onSurface,
                                textAlign = TextAlign.Center,
                                modifier = Modifier.fillMaxWidth().padding(vertical = 14.dp),
                            )
                        }
                    }
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        OutlinedButton(
                            onClick = { copyText(context, signInState.userCode, "Sign-in code") },
                            shape = CircleShape,
                            border = BorderStroke(1.dp, colors.outlineVariant),
                            modifier = Modifier.weight(1f).heightIn(min = 44.dp),
                        ) {
                            Text("Copy code")
                        }
                        Button(
                            onClick = {
                                copyText(context, signInState.userCode, "Sign-in code")
                                runCatching {
                                    context.startActivity(Intent(Intent.ACTION_VIEW, signInState.verificationUrl.toUri()))
                                }
                            },
                            shape = CircleShape,
                            modifier = Modifier.weight(1f).heightIn(min = 44.dp),
                        ) {
                            Text("Open browser")
                        }
                    }
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.SpaceBetween,
                    ) {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            CircularProgressIndicator(modifier = Modifier.size(14.dp), strokeWidth = 2.dp)
                            Text("Waiting for approval…", style = MaterialTheme.typography.bodyMedium, color = colors.onSurfaceVariant)
                        }
                        TextButton(onClick = onCancelSignIn) { Text("Cancel") }
                    }
                }

                is SignInState.Failed -> {
                    Text(signInState.message, style = MaterialTheme.typography.bodyMedium, color = colors.error)
                    Button(
                        onClick = onStartSignIn,
                        shape = CircleShape,
                        modifier = Modifier.fillMaxWidth().heightIn(min = 44.dp),
                    ) {
                        Text("Try again")
                    }
                }
            }
        }
    }
}

@Composable
private fun ActiveSessionContent(session: SessionUiState) {
    val colors = MaterialTheme.colorScheme
    BorderedCard {
        Column(
            modifier = Modifier.fillMaxWidth(),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Text(
                text = if (session.phase == SessionPhase.CONNECTING) "Connecting…" else "Sharing paused",
                style = MaterialTheme.typography.headlineSmall,
            )
            Text(
                text =
                    if (session.phase == SessionPhase.CONNECTING) {
                        session.statusLine.ifBlank { "Connecting to OpenAI Skydive…" }
                    } else {
                        "Skydive can't see your screen or hear you while Freefall is open. Tap Resume or send a follow-up to return to your app."
                    },
                style = MaterialTheme.typography.bodyMedium,
                color = colors.onSurfaceVariant,
            )
        }
    }

    session.latestReply?.takeIf { it.isNotBlank() }?.let { reply ->
        ReplyCard(reply = reply, label = "LATEST REPLY")
    }

    if (session.steps.isNotEmpty()) {
        var expanded by rememberSaveable { mutableStateOf(false) }
        BorderedCard {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Row(
                    modifier = Modifier.fillMaxWidth().clickable { expanded = !expanded },
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    Text(
                        text = "PHONE ACTIONS (${session.steps.size})",
                        style = MaterialTheme.typography.labelSmall,
                        color = colors.onSurfaceVariant,
                    )
                    Icon(
                        if (expanded) Icons.Filled.KeyboardArrowUp else Icons.Filled.KeyboardArrowDown,
                        contentDescription = null,
                        tint = colors.onSurfaceVariant,
                    )
                }
                if (expanded) {
                    HorizontalDivider(color = colors.outlineVariant)
                    session.steps.takeLast(30).forEach { step ->
                        Text(
                            text = "#${step.number} [${step.status}] ${step.detail}",
                            style = ActionLogTextStyle,
                            color = if (step.status == "ok") colors.onSurface else colors.onSurfaceVariant,
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun ReplyCard(
    reply: String,
    label: String,
) {
    val context = LocalContext.current
    val colors = MaterialTheme.colorScheme
    var copied by remember(reply) { mutableStateOf(false) }
    BorderedCard {
        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Text(label, style = MaterialTheme.typography.labelSmall, color = colors.primary)
                TextButton(
                    onClick = {
                        copyText(context, reply, "Freefall reply")
                        copied = true
                    },
                ) {
                    Text(if (copied) "Copied" else "Copy")
                }
            }
            SelectionContainer {
                Text(reply, style = MaterialTheme.typography.bodyLarge, color = colors.onSurface)
            }
        }
    }
}

@Composable
private fun ErrorBanner(
    message: String,
    onDismiss: () -> Unit,
) {
    val colors = MaterialTheme.colorScheme
    Surface(
        modifier = Modifier.fillMaxWidth(),
        shape = MaterialTheme.shapes.medium,
        color = colors.errorContainer,
        border = BorderStroke(1.dp, colors.error),
    ) {
        Row(
            modifier = Modifier.padding(horizontal = 14.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Text(
                text = message,
                style = MaterialTheme.typography.bodyMedium,
                color = colors.onErrorContainer,
                modifier = Modifier.weight(1f),
            )
            TextButton(onClick = onDismiss) {
                Text("Dismiss", color = colors.onErrorContainer)
            }
        }
    }
}

@Composable
private fun StatusChip(
    label: String,
    active: Boolean,
    accent: Color,
    onClick: () -> Unit,
) {
    val colors = MaterialTheme.colorScheme
    Surface(
        onClick = onClick,
        shape = CircleShape,
        color = if (active) colors.primaryContainer.copy(alpha = 0.45f) else colors.surfaceContainerLow,
        border = BorderStroke(1.dp, colors.outlineVariant),
        modifier = Modifier.heightIn(min = 32.dp),
    ) {
        Row(
            modifier = Modifier.padding(horizontal = 12.dp, vertical = 6.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(7.dp),
        ) {
            LeadGlyph(if (active) LeadGlyphKind.FILLED else LeadGlyphKind.RING, accent)
            Text(
                text = label,
                style = MaterialTheme.typography.labelMedium,
                color = colors.onSurface,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

@Composable
private fun ComposerBar(
    draft: String,
    onDraftChange: (String) -> Unit,
    placeholder: String,
    onSend: () -> Unit,
    onDictate: () -> Unit,
) {
    val colors = MaterialTheme.colorScheme
    Row(
        modifier = Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        OutlinedTextField(
            value = draft,
            onValueChange = onDraftChange,
            modifier = Modifier.weight(1f).heightIn(min = 48.dp),
            placeholder = { Text(placeholder, color = colors.onSurfaceVariant) },
            maxLines = 3,
            shape = RoundedCornerShape(24.dp),
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Send),
            keyboardActions = KeyboardActions(onSend = { onSend() }),
            colors =
                OutlinedTextFieldDefaults.colors(
                    focusedContainerColor = colors.surfaceContainerLowest,
                    unfocusedContainerColor = colors.surfaceContainerLowest,
                    focusedBorderColor = colors.primary,
                    unfocusedBorderColor = colors.outlineVariant,
                ),
        )
        val hasText = draft.isNotBlank()
        Surface(
            onClick = if (hasText) onSend else onDictate,
            shape = CircleShape,
            color = if (hasText) colors.primary else colors.surfaceContainerHigh,
            border = if (hasText) null else BorderStroke(1.dp, colors.outlineVariant),
            modifier = Modifier.size(48.dp),
        ) {
            Box(contentAlignment = Alignment.Center) {
                Icon(
                    imageVector = if (hasText) SendIcon else DictateIcon,
                    contentDescription = if (hasText) "Send" else "Dictate",
                    tint = if (hasText) colors.onPrimary else colors.onSurface,
                    modifier = Modifier.size(20.dp),
                )
            }
        }
    }
}

private fun copyText(
    context: Context,
    value: String,
    label: String,
) {
    val clipboard = context.getSystemService(ClipboardManager::class.java) ?: return
    clipboard.setPrimaryClip(ClipData.newPlainText(label, value))
    Toast.makeText(context, "Copied $label", Toast.LENGTH_SHORT).show()
}
