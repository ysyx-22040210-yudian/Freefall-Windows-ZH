"""Generate the three local voice picker previews without connecting to Skydive."""
import wave
from io import BytesIO

from choose_voice import VOICES
from speech import Engine, ROOT, settings


def main():
    out = ROOT / "previews"
    out.mkdir(exist_ok=True)
    engine = Engine()
    speed = settings()["speed"]
    for sid, name, _ in VOICES:
        audio, _ = engine.render("你好，我在。你想先看哪个窗口？", sid, speed)
        with wave.open(BytesIO(audio)) as wav:
            if wav.getnframes() == 0:
                raise RuntimeError(f"Empty preview for speaker {sid}")
        path = out / f"{sid}.wav"
        path.write_bytes(audio)
        print(name, path.name, engine.precision)


if __name__ == "__main__":
    main()
