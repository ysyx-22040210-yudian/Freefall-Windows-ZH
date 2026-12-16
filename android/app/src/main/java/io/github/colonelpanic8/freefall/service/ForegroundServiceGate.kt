package io.github.colonelpanic8.freefall.service

/**
 * Ensures every `startForegroundService()` call is answered by `startForeground()` before stopping,
 * preventing Android from killing the process when a session ends in milliseconds.
 */
class ForegroundServiceGate {
    private var pendingStarts = 0
    private var foreground = false
    private var stopWanted = false

    @Synchronized
    fun starting() {
        pendingStarts++
        stopWanted = false
    }

    fun requestStart(start: () -> Unit): Boolean {
        starting()
        return try {
            start()
            true
        } catch (_: SecurityException) {
            startRejected()
            false
        } catch (_: IllegalStateException) {
            startRejected()
            false
        }
    }

    @Synchronized
    fun startRejected() {
        if (pendingStarts > 0) pendingStarts--
    }

    @Synchronized
    fun stopping(): Boolean {
        stopWanted = true
        return foreground && pendingStarts == 0
    }

    @Synchronized
    fun foregrounded(): Boolean {
        if (pendingStarts > 0) pendingStarts--
        foreground = true
        return stopWanted && pendingStarts == 0
    }

    @Synchronized
    fun destroyed() {
        foreground = false
        if (pendingStarts == 0) stopWanted = false
    }
}
