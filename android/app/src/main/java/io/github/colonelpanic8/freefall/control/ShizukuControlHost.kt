package io.github.colonelpanic8.freefall.control

import android.annotation.SuppressLint
import android.content.ComponentName
import android.content.Context
import android.content.ServiceConnection
import android.content.pm.PackageManager
import android.os.IBinder
import androidx.activity.ComponentActivity
import androidx.lifecycle.Lifecycle
import io.github.colonelpanic8.freefall.skydive.ScreenFrame
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import java.lang.ref.WeakReference

class ShizukuUnavailableException(
    message: String,
) : Exception(message)

@SuppressLint("NewApi")
class ShizukuControlHost(
    context: Context,
    private val onAccessChanged: () -> Unit = {},
) {
    private val applicationContext = context.applicationContext
    private var surface: WeakReference<ComponentActivity>? = null
    private var service: IDeviceControl? = null
    private var pendingPermission: CompletableDeferred<Boolean>? = null
    private var pendingBinding: CompletableDeferred<IDeviceControl>? = null
    private var permissionDenied = false

    private val serviceArgs =
        rikka.shizuku.Shizuku
            .UserServiceArgs(ComponentName(applicationContext.packageName, ShizukuControlUserService::class.java.name))
            .daemon(false)
            .processNameSuffix("device_control")
            .tag("freefall-device-control")
            .version(2)

    private val permissionListener =
        rikka.shizuku.Shizuku.OnRequestPermissionResultListener { requestCode, grantResult ->
            if (requestCode != PERMISSION_REQUEST_CODE) return@OnRequestPermissionResultListener
            val granted = grantResult == PackageManager.PERMISSION_GRANTED
            permissionDenied = !granted
            pendingPermission?.complete(granted)
            onAccessChanged()
        }

    private val binderDeadListener =
        rikka.shizuku.Shizuku.OnBinderDeadListener {
            service = null
            pendingBinding?.completeExceptionally(ShizukuUnavailableException(SERVER_STOPPED))
            onAccessChanged()
        }

    private val binderReceivedListener = rikka.shizuku.Shizuku.OnBinderReceivedListener { onAccessChanged() }

    private val connection =
        object : ServiceConnection {
            override fun onServiceConnected(
                name: ComponentName,
                binder: IBinder,
            ) {
                val connected = IDeviceControl.Stub.asInterface(binder)
                service = connected
                pendingBinding?.complete(connected)
            }

            override fun onServiceDisconnected(name: ComponentName) {
                service = null
            }
        }

    init {
        rikka.shizuku.Shizuku.addRequestPermissionResultListener(permissionListener)
        rikka.shizuku.Shizuku.addBinderDeadListener(binderDeadListener)
        rikka.shizuku.Shizuku.addBinderReceivedListener(binderReceivedListener)
    }

    fun attach(activity: ComponentActivity) {
        surface = WeakReference(activity)
    }

    fun detach(activity: ComponentActivity) {
        if (surface?.get() === activity) surface = null
    }

    suspend fun unavailableReason(): String? =
        withContext(Dispatchers.Main.immediate) {
            when {
                !isShizukuInstalled() -> NOT_INSTALLED
                !runCatching { rikka.shizuku.Shizuku.pingBinder() }.getOrDefault(false) -> SERVER_STOPPED
                permissionGranted() -> null
                permissionDenied -> PERMISSION_DENIED
                resumedSurface() == null -> SURFACE_REQUIRED
                else -> null
            }
        }

    suspend fun accessStatus(): String =
        withContext(Dispatchers.Main.immediate) {
            when {
                !isShizukuInstalled() -> NOT_INSTALLED
                !runCatching { rikka.shizuku.Shizuku.pingBinder() }.getOrDefault(false) -> SERVER_STOPPED
                permissionGranted() -> ALLOWED
                else -> NOT_ALLOWED
            }
        }

    suspend fun requestAccess(): String =
        withContext(Dispatchers.Main.immediate) {
            try {
                requireService()
                ALLOWED
            } catch (error: ShizukuUnavailableException) {
                error.message ?: accessStatus()
            }
        }

    suspend fun restartHelper() {
        withContext(Dispatchers.Main.immediate) {
            service = null
            runCatching { rikka.shizuku.Shizuku.unbindUserService(serviceArgs, connection, true) }
            delay(HELPER_EXIT_MILLIS)
            requireService()
        }
    }

    suspend fun command(
        method: String,
        params: JsonObject,
        timeoutMillis: Long = TIMEOUT_MILLIS,
    ): String {
        val helper = withContext(Dispatchers.Main.immediate) { requireService() }
        return withContext(Dispatchers.IO) { helper.command(method, params.toString(), timeoutMillis) }
    }

    internal suspend fun videoFrame(): ScreenFrame {
        val helper = withContext(Dispatchers.Main.immediate) { requireService() }
        return withContext(Dispatchers.IO) {
            val size = IntArray(2)
            val bitmap = helper.videoFrame(size, TIMEOUT_MILLIS)
            ScreenFrame(bitmap, size[0], size[1])
        }
    }

    fun asTransport(): ScreenTransport =
        object : ScreenTransport {
            override suspend fun command(command: PortalCommand) {
                val raw = command(command.method, command.params, TIMEOUT_MILLIS)
                val reply = Json.parseToJsonElement(raw).jsonObject
                if (reply["ok"]?.jsonPrimitive?.booleanOrNull != true) {
                    throw PortalCommandFailure(reply["detail"]?.jsonPrimitive?.contentOrNull.orEmpty())
                }
            }

            override suspend fun screenshot(): ByteArray {
                error("Use videoFrame() for Shizuku screen capture.")
            }
        }

    private suspend fun requireService(): IDeviceControl {
        if (!isShizukuInstalled()) throw ShizukuUnavailableException(NOT_INSTALLED)
        if (!runCatching { rikka.shizuku.Shizuku.pingBinder() }.getOrDefault(false)) {
            throw ShizukuUnavailableException(SERVER_STOPPED)
        }
        if (!permissionGranted()) {
            if (resumedSurface() == null) throw ShizukuUnavailableException(SURFACE_REQUIRED)
            if (!requestPermission()) throw ShizukuUnavailableException(PERMISSION_DENIED)
        }
        service?.takeIf { it.asBinder().isBinderAlive }?.let { return it }
        pendingBinding?.let { return it.await() }
        val binding = CompletableDeferred<IDeviceControl>()
        pendingBinding = binding
        binding.invokeOnCompletion { if (pendingBinding === binding) pendingBinding = null }
        try {
            rikka.shizuku.Shizuku.bindUserService(serviceArgs, connection)
        } catch (error: Exception) {
            binding.completeExceptionally(ShizukuUnavailableException(error.message ?: SERVER_STOPPED))
        }
        return binding.await()
    }

    private suspend fun requestPermission(): Boolean {
        pendingPermission?.let { return it.await() }
        val permission = CompletableDeferred<Boolean>()
        pendingPermission = permission
        permission.invokeOnCompletion { if (pendingPermission === permission) pendingPermission = null }
        try {
            rikka.shizuku.Shizuku.requestPermission(PERMISSION_REQUEST_CODE)
        } catch (error: Exception) {
            permission.completeExceptionally(ShizukuUnavailableException(error.message ?: SERVER_STOPPED))
        }
        return permission.await()
    }

    private fun permissionGranted() =
        runCatching { rikka.shizuku.Shizuku.checkSelfPermission() }.getOrNull() == PackageManager.PERMISSION_GRANTED

    private fun resumedSurface() = surface?.get()?.takeIf { it.lifecycle.currentState.isAtLeast(Lifecycle.State.RESUMED) }

    private fun isShizukuInstalled(): Boolean =
        try {
            applicationContext.packageManager.getApplicationInfo(SHIZUKU_PACKAGE, 0)
            true
        } catch (_: PackageManager.NameNotFoundException) {
            false
        }

    companion object {
        const val NOT_INSTALLED = "Shizuku is not installed. Install and start Shizuku to let Freefall control the screen."
        const val SERVER_STOPPED = "Shizuku is not running. Start it in Shizuku, then return to Freefall."
        const val PERMISSION_DENIED = "Shizuku access was denied. Allow Freefall in Shizuku before trying again."
        const val SURFACE_REQUIRED = "Open Freefall once to allow Shizuku access."
        const val ALLOWED = "Shizuku is running and Freefall is allowed."
        const val NOT_ALLOWED = "Shizuku is running, but Freefall has not been allowed yet."

        private const val SHIZUKU_PACKAGE = "moe.shizuku.privileged.api"
        private const val PERMISSION_REQUEST_CODE = 62119
        private const val HELPER_EXIT_MILLIS = 300L
        private const val TIMEOUT_MILLIS = 15_000L
    }
}
