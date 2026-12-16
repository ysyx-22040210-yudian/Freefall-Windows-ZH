@file:OptIn(ExperimentalMaterial3Api::class)

package io.github.colonelpanic8.freefall.ui

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.os.Build
import android.provider.Settings
import android.widget.Toast
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import androidx.core.net.toUri
import io.github.colonelpanic8.freefall.auth.ChatGptAccount
import io.github.colonelpanic8.freefall.control.ScreenControlStatus
import io.github.colonelpanic8.freefall.control.ScreenRouteStatus
import io.github.colonelpanic8.freefall.data.FreefallSettings
import io.github.colonelpanic8.freefall.data.OverlayRestMode
import io.github.colonelpanic8.freefall.data.SettingsSnapshot
import io.github.colonelpanic8.freefall.data.ThemeMode

internal fun Context.openOverlayPermissionSettings() {
    try {
        startActivity(Intent(Settings.ACTION_MANAGE_OVERLAY_PERMISSION, "package:$packageName".toUri()))
    } catch (_: ActivityNotFoundException) {
        Toast.makeText(this, "Allow Freefall to display over other apps in Android settings.", Toast.LENGTH_LONG).show()
    }
}

@Composable
internal fun SettingsSheet(
    settings: SettingsSnapshot,
    account: ChatGptAccount?,
    screenControl: ScreenControlStatus,
    canDrawOverlay: Boolean,
    shizukuSupported: Boolean,
    onDismiss: () -> Unit,
    onEffortChange: (String) -> Unit,
    onPreferredRouteChange: (String) -> Unit,
    onRequestShizuku: () -> Unit,
    onRestartShizuku: () -> Unit,
    onRefreshRoutes: () -> Unit,
    onSavePortal: (Int, String) -> Unit,
    onFloatingPillChange: (Boolean) -> Unit,
    onRestModeChange: (OverlayRestMode) -> Unit,
    onTapFeedbackChange: (Boolean) -> Unit,
    onShowInkChange: (Boolean) -> Unit,
    onClearOnStopChange: (Boolean) -> Unit,
    onThemeModeChange: (ThemeMode) -> Unit,
    onSignOut: () -> Unit,
) {
    val context = LocalContext.current
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    var portalPortText by remember(settings.portalPort) { mutableStateOf(settings.portalPort.toString()) }
    var portalTokenText by remember { mutableStateOf("") }
    var showPortalEditor by remember { mutableStateOf(false) }

    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = sheetState,
        containerColor = MaterialTheme.colorScheme.surface,
        tonalElevation = 0.dp,
    ) {
        Column(
            modifier =
                Modifier
                    .fillMaxWidth()
                    .verticalScroll(rememberScrollState())
                    .padding(horizontal = 20.dp)
                    .padding(bottom = 32.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Text("Settings", style = MaterialTheme.typography.titleLarge)
                TextButton(onClick = onDismiss) { Text("Done") }
            }

            // 1. Reasoning effort
            SectionLabel("REASONING EFFORT", trailing = "from the next session")
            SegmentedRow(
                options = FreefallSettings.EFFORTS.map { it to it },
                selected = settings.effort,
                onSelect = onEffortChange,
            )

            // 2. Screen control
            SectionLabel("SCREEN CONTROL")
            val primaryBackend = settings.backends.firstOrNull() ?: "shizuku"
            SegmentedRow(
                options = listOf("shizuku" to "Shizuku first", "portal" to "Portal first"),
                selected = primaryBackend,
                onSelect = onPreferredRouteChange,
            )

            BorderedCard {
                Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    screenControl.routes.forEachIndexed { index, route ->
                        if (index > 0) HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
                        RouteStatusRow(route)
                    }
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        if (shizukuSupported) {
                            OutlinedButton(
                                onClick = onRequestShizuku,
                                modifier = Modifier.weight(1f).heightIn(min = 40.dp),
                                border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
                            ) {
                                Text("Allow Shizuku", style = MaterialTheme.typography.labelLarge)
                            }
                            OutlinedButton(
                                onClick = onRestartShizuku,
                                modifier = Modifier.heightIn(min = 40.dp),
                                border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
                            ) {
                                Text("Restart", style = MaterialTheme.typography.labelLarge)
                            }
                        }
                        OutlinedButton(
                            onClick = { showPortalEditor = !showPortalEditor },
                            modifier = Modifier.heightIn(min = 40.dp),
                            border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
                        ) {
                            Text("Portal", style = MaterialTheme.typography.labelLarge)
                        }
                    }

                    if (showPortalEditor) {
                        HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
                        Text(
                            "Local Portal server (127.0.0.1)",
                            style = MaterialTheme.typography.labelMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            OutlinedTextField(
                                value = portalPortText,
                                onValueChange = { portalPortText = it.filter(Char::isDigit).take(5) },
                                label = { Text("Port") },
                                singleLine = true,
                                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                                modifier = Modifier.weight(0.35f),
                            )
                            OutlinedTextField(
                                value = portalTokenText,
                                onValueChange = { portalTokenText = it },
                                label = { Text(if (settings.hasPortalToken) "Replace token" else "Bearer token") },
                                singleLine = true,
                                visualTransformation = PasswordVisualTransformation(),
                                modifier = Modifier.weight(0.65f),
                            )
                        }
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.End,
                        ) {
                            TextButton(onClick = onRefreshRoutes) { Text("Test") }
                            Button(
                                onClick = {
                                    val port = portalPortText.toIntOrNull()?.coerceIn(1, 65535) ?: settings.portalPort
                                    onSavePortal(port, portalTokenText)
                                    portalTokenText = ""
                                    showPortalEditor = false
                                    onRefreshRoutes()
                                },
                                modifier = Modifier.heightIn(min = 40.dp),
                            ) {
                                Text("Save Portal")
                            }
                        }
                    }
                }
            }

            // 3. Overlay
            SectionLabel("SKYDIVE OVERLAY")
            BorderedCard {
                Column {
                    Row(
                        modifier = Modifier.fillMaxWidth().padding(vertical = 4.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Column(Modifier.weight(1f)) {
                            Text("Display over other apps", style = MaterialTheme.typography.titleMedium)
                            Text(
                                if (canDrawOverlay) "Granted — drawings & HUD pill active" else "Needed for drawings and the HUD pill",
                                style = MaterialTheme.typography.bodyMedium,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                        if (!canDrawOverlay && Build.VERSION.SDK_INT >= 26) {
                            TextButton(onClick = { context.openOverlayPermissionSettings() }) { Text("Allow") }
                        } else {
                            LeadGlyph(LeadGlyphKind.FILLED, MaterialTheme.colorScheme.primary)
                        }
                    }
                    HorizontalDivider(Modifier.padding(vertical = 8.dp), color = MaterialTheme.colorScheme.outlineVariant)
                    SettingSwitchRow(
                        title = "Floating HUD pill",
                        subtitle = "Compact draggable controls over your app",
                        checked = settings.floatingPill,
                        onCheckedChange = onFloatingPillChange,
                    )
                    HorizontalDivider(Modifier.padding(vertical = 8.dp), color = MaterialTheme.colorScheme.outlineVariant)
                    Row(
                        modifier = Modifier.fillMaxWidth().padding(vertical = 4.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(12.dp),
                    ) {
                        Column(Modifier.weight(1f)) {
                            Text("Rest as", style = MaterialTheme.typography.titleMedium)
                            Text(
                                "How the pill idles after 4 seconds",
                                style = MaterialTheme.typography.bodyMedium,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                        Box(Modifier.fillMaxWidth(0.45f)) {
                            SegmentedRow(
                                options = listOf("BEAD" to "Bead", "PILL" to "Pill"),
                                selected = settings.restMode.name,
                                onSelect = { onRestModeChange(OverlayRestMode.valueOf(it)) },
                            )
                        }
                    }
                    HorizontalDivider(Modifier.padding(vertical = 8.dp), color = MaterialTheme.colorScheme.outlineVariant)
                    SettingSwitchRow(
                        title = "Show Skydive's taps",
                        subtitle = "Animated tap ripples and swipe trails",
                        checked = settings.tapFeedback,
                        onCheckedChange = onTapFeedbackChange,
                    )
                    HorizontalDivider(Modifier.padding(vertical = 8.dp), color = MaterialTheme.colorScheme.outlineVariant)
                    SettingSwitchRow(
                        title = "Show drawings",
                        subtitle = "Hide ink and callouts without clearing them",
                        checked = settings.showInk,
                        onCheckedChange = onShowInkChange,
                    )
                    HorizontalDivider(Modifier.padding(vertical = 8.dp), color = MaterialTheme.colorScheme.outlineVariant)
                    SettingSwitchRow(
                        title = "Clear drawings on stop",
                        subtitle = "Remove strokes when a session ends",
                        checked = settings.clearOnStop,
                        onCheckedChange = onClearOnStopChange,
                    )
                }
            }

            // 4. Appearance
            SectionLabel("APPEARANCE")
            SegmentedRow(
                options = listOf("SYSTEM" to "System", "LIGHT" to "Light", "DARK" to "Dark"),
                selected = settings.themeMode.name,
                onSelect = { onThemeModeChange(ThemeMode.valueOf(it)) },
            )

            // 5. Account
            if (account != null) {
                SectionLabel("ACCOUNT")
                BorderedCard {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.SpaceBetween,
                    ) {
                        Column(Modifier.weight(1f)) {
                            Text(account.description, style = MaterialTheme.typography.titleMedium)
                            Text(
                                "ChatGPT subscription · Skydive WebRTC",
                                style = MaterialTheme.typography.bodyMedium,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                        OutlinedButton(
                            onClick = onSignOut,
                            border = BorderStroke(1.dp, MaterialTheme.colorScheme.error),
                            colors = ButtonDefaults.outlinedButtonColors(contentColor = MaterialTheme.colorScheme.error),
                        ) {
                            Text("Sign out")
                        }
                    }
                }
            }
            Spacer(Modifier.height(8.dp))
        }
    }
}

@Composable
internal fun SectionLabel(
    title: String,
    trailing: String? = null,
) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        Text(
            text = title,
            style = MaterialTheme.typography.labelSmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        if (trailing != null) {
            Text(
                text = trailing,
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

@Composable
internal fun BorderedCard(
    modifier: Modifier = Modifier,
    content: @Composable () -> Unit,
) {
    Surface(
        modifier = modifier.fillMaxWidth(),
        shape = MaterialTheme.shapes.medium,
        color = MaterialTheme.colorScheme.surfaceContainerLow,
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
        tonalElevation = 0.dp,
        shadowElevation = 0.dp,
    ) {
        Box(Modifier.padding(14.dp)) { content() }
    }
}

@Composable
private fun SettingSwitchRow(
    title: String,
    subtitle: String,
    checked: Boolean,
    onCheckedChange: (Boolean) -> Unit,
) {
    Row(
        modifier =
            Modifier
                .fillMaxWidth()
                .toggleable(value = checked, role = Role.Switch, onValueChange = onCheckedChange)
                .padding(vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Column(Modifier.weight(1f)) {
            Text(title, style = MaterialTheme.typography.titleMedium)
            Text(subtitle, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        Switch(checked = checked, onCheckedChange = null)
    }
}

@Composable
private fun RouteStatusRow(route: ScreenRouteStatus) {
    val extra = LocalFreefallColors.current
    val (glyph, color) =
        when (route.health) {
            ScreenRouteStatus.Health.READY -> LeadGlyphKind.FILLED to MaterialTheme.colorScheme.primary
            ScreenRouteStatus.Health.SETUP_NEEDED -> LeadGlyphKind.RING to extra.amber
            ScreenRouteStatus.Health.ERROR -> LeadGlyphKind.FILLED to MaterialTheme.colorScheme.error
        }
    Row(
        modifier = Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        LeadGlyph(glyph, color)
        Column(Modifier.weight(1f)) {
            Text(route.label, style = MaterialTheme.typography.titleMedium)
            Text(route.detail, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

@Composable
internal fun SegmentedRow(
    options: List<Pair<String, String>>,
    selected: String,
    onSelect: (String) -> Unit,
) {
    val colors = MaterialTheme.colorScheme
    Row(
        modifier =
            Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(12.dp))
                .background(colors.surfaceContainerLowest)
                .border(1.dp, colors.outlineVariant, RoundedCornerShape(12.dp))
                .padding(3.dp),
        horizontalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        options.forEach { (value, label) ->
            val isSelected = value == selected
            Box(
                modifier =
                    Modifier
                        .weight(1f)
                        .heightIn(min = 36.dp)
                        .clip(RoundedCornerShape(9.dp))
                        .background(if (isSelected) colors.primaryContainer else colors.surfaceContainerLowest)
                        .clickable { onSelect(value) }
                        .padding(horizontal = 6.dp, vertical = 8.dp),
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    text = label,
                    style = MaterialTheme.typography.labelMedium,
                    color = if (isSelected) colors.onPrimaryContainer else colors.onSurfaceVariant,
                    maxLines = 1,
                )
            }
        }
    }
}
