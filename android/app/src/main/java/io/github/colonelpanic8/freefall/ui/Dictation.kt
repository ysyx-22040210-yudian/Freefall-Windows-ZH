package io.github.colonelpanic8.freefall.ui

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.speech.RecognizerIntent
import androidx.activity.result.contract.ActivityResultContract

sealed interface DictationResult {
    data class Heard(
        val text: String,
    ) : DictationResult

    data object Cancelled : DictationResult

    data class Failed(
        val reason: String,
    ) : DictationResult
}

/** System speech recognition; the recognizer app records so dictation works even with mic toggle off. */
class DictateSpeech : ActivityResultContract<String, DictationResult>() {
    override fun createIntent(
        context: Context,
        input: String,
    ): Intent =
        Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH)
            .putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
            .putExtra(RecognizerIntent.EXTRA_PROMPT, input)

    override fun parseResult(
        resultCode: Int,
        intent: Intent?,
    ): DictationResult = dictationResult(resultCode, intent?.getStringArrayListExtra(RecognizerIntent.EXTRA_RESULTS))
}

internal fun dictationResult(
    resultCode: Int,
    results: List<String>?,
): DictationResult =
    when (resultCode) {
        Activity.RESULT_OK -> {
            results
                ?.firstOrNull { it.isNotBlank() }
                ?.let { DictationResult.Heard(it.trim()) }
                ?: DictationResult.Failed("Speech recognition returned no words. Try again.")
        }

        Activity.RESULT_CANCELED -> {
            DictationResult.Cancelled
        }

        RecognizerIntent.RESULT_NO_MATCH -> {
            DictationResult.Failed("Speech recognition did not catch any words. Try again.")
        }

        RecognizerIntent.RESULT_NETWORK_ERROR -> {
            DictationResult.Failed("Speech recognition needs a network connection.")
        }

        RecognizerIntent.RESULT_AUDIO_ERROR -> {
            DictationResult.Failed("Speech recognition could not record audio.")
        }

        else -> {
            DictationResult.Failed("Speech recognition failed ($resultCode).")
        }
    }
