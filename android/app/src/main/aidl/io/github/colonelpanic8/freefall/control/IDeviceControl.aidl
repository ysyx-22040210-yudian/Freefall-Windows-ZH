package io.github.colonelpanic8.freefall.control;
import android.graphics.Bitmap;

/**
 * Fixed input primitives and scaled screen capture executed by a Shizuku user service
 * running as shell (UID 2000). Never accepts arbitrary shell commands.
 */
interface IDeviceControl {
    void destroy() = 16777114;
    /** One Portal-shaped primitive command; returns {"ok":..., "detail":...}. */
    String command(String method, String params, long timeoutMillis) = 1;
    /** Scaled screen pixels plus the unscaled physical dimensions of that same capture. */
    Bitmap videoFrame(out int[] screenSize, long timeoutMillis) = 2;
}
