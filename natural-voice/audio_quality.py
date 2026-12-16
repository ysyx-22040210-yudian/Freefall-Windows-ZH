"""Signal conditioning for the two local Kokoro 24 kHz models."""
import numpy as np


def _ramp(hz, start, stop):
    return 0.5 - 0.5 * np.cos(np.pi * np.clip((hz - start) / (stop - start), 0, 1))


def clean_signal(samples, sample_rate, *, quantized):
    """Keep speech amplitude independent of DC and prevent filter transients."""
    if len(samples) < 32:
        return samples
    x = np.asarray(samples, dtype=np.float32)
    # Use reflection padding and smooth transitions, with no time or pitch change.
    edge = min(len(x)-1, sample_rate // 16)
    padded = np.pad(x, edge, mode="reflect")
    n = 1 << (len(padded) - 1).bit_length()
    hz = np.fft.rfftfreq(n, 1 / sample_rate)
    response = _ramp(hz, 40, 82)
    if quantized:
        # Narrow tones observed in all three local INT8 voices, at Fs/5 and 2Fs/5.
        response *= _ramp(np.abs(hz - 0.2 * sample_rate), 40, 135)
        response *= _ramp(np.abs(hz - 0.4 * sample_rate), 75, 230)
        response *= 1 - 0.55 * _ramp(hz, 5300, 8400)
        response *= 1 - _ramp(hz, 8600, 10700)
    y = np.fft.irfft(np.fft.rfft(padded, n) * response, n)[edge:edge+len(x)]
    fade = min(len(y)//3, sample_rate // 160)
    taper = np.sin(np.linspace(0, np.pi/2, fade)) ** 2
    y[:fade] *= taper
    y[-fade:] *= taper[::-1]
    return y.astype(np.float32)
