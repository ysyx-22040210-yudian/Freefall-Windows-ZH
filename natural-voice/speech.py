"""Local Chinese voice for Freefall. No network or microphone access."""
from __future__ import annotations

import ctypes
import io
import json
import os
from pathlib import Path
import re
import wave

ROOT = Path(__file__).resolve().parent
FULL = ROOT / "kokoro-multi-lang-v1_1"
SMALL = ROOT / "kokoro-int8-multi-lang-v1_1"
PREFS = ROOT / "voice.json"
os.environ["OPENBLAS_NUM_THREADS"] = "1"
os.environ["OMP_NUM_THREADS"] = "1"
DEFAULT = {"speaker": 14, "speed": 1.0, "enabled": True}


def settings():
    try:
        obj = json.loads(PREFS.read_text(encoding="utf-8-sig"))
        sid, speed = int(obj["speaker"]), float(obj["speed"])
        if 3 <= sid <= 102 and 0.8 <= speed <= 1.3:
            return dict(speaker=sid, speed=speed, enabled=obj.get("enabled") is not False)
    except (OSError, KeyError, TypeError, ValueError):
        pass
    return DEFAULT.copy()


def save_settings(data):
    tmp = PREFS.with_suffix(f".{os.getpid()}.tmp")
    tmp.write_text(json.dumps(data, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    os.replace(tmp, PREFS)


def spoken_text(text):
    # Read the visible answer. Do not spell out link targets or markdown syntax.
    text = re.sub(r"!?\[([^\]]+)\]\(https?://[^)]*\)", r"\1", text)
    text = re.sub(r"https?://[^\s，。！？、）]+", "链接", text)
    text = re.sub(r"[*~#\x60]|[\u200b-\u200f\ufeff]", "", text)
    text = re.sub(r"[\U0001F000-\U0001FAFF\uFE0F]", "", text)
    text = text.replace("→", "，再选").replace("⇒", "，再选")
    text = re.sub(r"(\d+(?:\.\d+)?)%", r"百分之\1", text)
    text = re.sub(r"\s+", " ", text).strip()
    if not re.search(r"[a-zA-Z0-9\u3400-\u9fff]", text):
        return ""
    return text[:1000]


def segments(text):
    # Avoid cutting short questions in the middle, and bound first-utterance latency.
    for sentence in re.split(r"(?<=[。！？!?；;])\s*|(?<=\.)\s+", text):
        while len(sentence) > 18:
            k = max(sentence.rfind(c, 5, 17) for c in "，,、：: ") + 1
            if not k and len(sentence) <= 40:
                break
            k = k or max(sentence.rfind(c, 14, 38) for c in "，,、：: ") + 1 or 35
            if sentence[:k].strip():
                yield sentence[:k].strip()
            sentence = sentence[k:]
        if sentence.strip():
            yield sentence.strip()


class Engine:
    def __init__(self, *, quantized=None, threads=4):
        import sherpa_onnx as sherpa
        if quantized is None:
            quantized = not (FULL / "model.onnx").is_file()
        self.quantized = quantized
        model_dir = SMALL if quantized else FULL
        self.precision = "INT8" if quantized else "FP32"
        def path(name):
            return str(model_dir / name)
        cfg = sherpa.OfflineTtsConfig(
            model=sherpa.OfflineTtsModelConfig(
                kokoro=sherpa.OfflineTtsKokoroModelConfig(
                    model=path("model.int8.onnx" if quantized else "model.onnx"),
                    voices=path("voices.bin"),
                    tokens=path("tokens.txt"),
                    lexicon=path("lexicon-us-en.txt") + "," + path("lexicon-zh.txt"),
                ),
                provider="cpu", num_threads=threads, debug=False,
            ),
            rule_fsts=",".join(path(n + "-zh.fst") for n in ("phone", "date", "number")),
            max_num_sentences=1, silence_scale=0.25,
        )
        if not cfg.validate():
            raise RuntimeError("Invalid local voice model configuration")
        self.tts = sherpa.OfflineTts(cfg)

    def render(self, text, sid, speed):
        import numpy as np
        from audio_quality import clean_signal
        result = self.tts.generate(text, sid=sid, speed=speed)
        sr = int(result.sample_rate)
        samples = np.asarray(result.samples, dtype=np.float32)
        if sr < 8000 or not samples.size or not np.isfinite(samples).all():
            raise RuntimeError("No usable audio")
        samples = clean_signal(samples, sr, quantized=self.quantized)
        active = np.flatnonzero(np.abs(samples) > 0.006)
        if not active.size:
            raise RuntimeError("Silent audio")
        samples = samples[max(0, int(active[0]) - sr // 14):int(active[-1]) + sr // 6]
        # Guard the first and last phonemes when the audio device opens or closes.
        edge = min(len(samples)//3, sr//200)
        if edge:
            fade = np.linspace(0, 1, edge, dtype=np.float32)
            samples[:edge] *= fade
            samples[-edge:] *= fade[::-1]
        peak = float(np.max(np.abs(samples)))
        if not peak > 0.005:
            raise RuntimeError("Insufficient audio after trimming")
        gain = min(1.45, 0.79 / peak)
        pcm = np.pad(np.rint(samples * (32767.0 * gain)).astype("<i2"),
                     (sr//60, sr//10))
        out = io.BytesIO()
        with wave.open(out, "wb") as w:
            w.setnchannels(1)
            w.setsampwidth(2)
            w.setframerate(sr)
            w.writeframes(pcm.tobytes())
        return out.getvalue(), len(pcm) / sr


def play_buffer(wav, duration, cancel):
    # Native async playback requires keeping the memory alive until stopped.
    play = ctypes.WinDLL("winmm").PlaySoundW
    play.argtypes = (ctypes.c_void_p, ctypes.c_void_p, ctypes.c_uint)
    play.restype = ctypes.c_int
    data = ctypes.create_string_buffer(wav)
    if cancel.is_set():
        return False
    if not play(data, None, 0x0004 | 0x0002 | 0x0001):
        raise OSError("Audio device unavailable")
    try:
        return not cancel.wait(duration + .09)
    finally:
        play(None, None, 0)
