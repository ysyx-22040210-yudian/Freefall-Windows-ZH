package io.github.colonelpanic8.freefall.skydive

import io.github.colonelpanic8.freefall.auth.SubscriptionAccess
import io.github.colonelpanic8.freefall.auth.obj
import io.github.colonelpanic8.freefall.auth.str
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.addJsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray
import kotlinx.serialization.json.putJsonObject
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import java.util.concurrent.TimeUnit

/** Subscription-only SkydiveEvents/1 WebRTC signaling endpoint (`POST /realtime/sd`). */
class SkydiveSignaling(
    private val access: SubscriptionAccess,
    private val effort: String,
    client: OkHttpClient = OkHttpClient(),
    private val replies: Replies = Replies.OVERLAY,
    private val endpointUrl: String = "https://chatgpt.com/realtime/sd",
) : SkydiveSignaler {
    enum class Replies(
        val instruction: String,
    ) {
        NONE(SkydivePrompts.LIVE_SILENT),
        IN_APP(SkydivePrompts.LIVE_IN_APP),
        OVERLAY(SkydivePrompts.LIVE_OVERLAY),
    }

    private val http =
        client
            .newBuilder()
            .retryOnConnectionFailure(false)
            .followRedirects(false)
            .callTimeout(45, TimeUnit.SECONDS)
            .readTimeout(45, TimeUnit.SECONDS)
            .build()

    override suspend fun answer(
        offer: String,
        goal: String,
        display: SkydiveDisplay,
        supportsPinch: Boolean,
    ): String =
        withContext(Dispatchers.IO) {
            val request =
                access
                    .authorize(Request.Builder().url(endpointUrl))
                    .header("User-Agent", "Skydive/1.0 (macOS) SkydiveEvents/1")
                    .header("OAI-Client-Version", "26.1213.1002518")
                    .post(payload(offer, goal, display, supportsPinch).toString().toRequestBody("application/json".toMediaType()))
                    .build()
            suspendCancellableCoroutine { continuation ->
                val call = http.newCall(request)
                continuation.invokeOnCancellation { call.cancel() }
                continuation.resumeWith(
                    runCatching {
                        call.execute().use { response ->
                            if (!response.isSuccessful) {
                                val reason =
                                    when (response.code) {
                                        401 -> "Sign in to ChatGPT again."
                                        403 -> "This ChatGPT account may not have Skydive access."
                                        429 -> "The account has reached a Skydive usage limit."
                                        else -> "The experimental service rejected the screen session."
                                    }
                                throw SkydiveFailure("Skydive HTTP ${response.code}. $reason")
                            }
                            val answer =
                                Json
                                    .parseToJsonElement(response.body.string())
                                    .jsonObject
                                    .obj("transport")
                                    ?.str("sdp")
                            answer?.takeIf { it.isNotBlank() } ?: throw SkydiveFailure("Skydive returned no WebRTC answer.")
                        }
                    },
                )
            }
        }

    internal fun payload(
        offer: String,
        goal: String,
        display: SkydiveDisplay,
        supportsPinch: Boolean = false,
    ): JsonObject =
        buildJsonObject {
            putJsonObject("session") {
                put("type", "skydive")
                putJsonObject("computer") {
                    put("platform", "macos")
                    put("reasoning_effort", effort)
                    putJsonArray("command_extensions") { add(JsonPrimitive("hangup")) }
                    if (replies != Replies.NONE) {
                        putJsonObject("drawing") {
                            putJsonArray("supported") {
                                add(JsonPrimitive("ink"))
                                add(JsonPrimitive("annotations.clear"))
                            }
                        }
                    }
                    putJsonObject("timing") {
                        put("sleep_mode", "relative")
                        put("client_monotonic", true)
                        put("client_action_freshness", true)
                    }
                }
                put("context", SkydivePrompts.context(display, replies, supportsPinch))
                if (goal.isNotBlank()) {
                    putJsonArray("input") {
                        addJsonObject {
                            put("type", "message")
                            put("role", "user")
                            putJsonArray("content") {
                                addJsonObject {
                                    put("type", "input_text")
                                    put("text", goal)
                                }
                            }
                        }
                    }
                }
            }
            putJsonObject("transport") {
                put("type", "webrtc")
                put("dcid", 0)
                put("sdp", offer)
            }
        }
}
