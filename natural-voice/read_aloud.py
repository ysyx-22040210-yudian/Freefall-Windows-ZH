"""Launch Freefall and speak only its text replies. Never persist conversation contents."""
import argparse
import ctypes
import queue
import subprocess
import threading
import time

from speech import Engine, ROOT, play_buffer, segments, settings, spoken_text

EXE = ROOT.parent / "v0.7.0" / "freefall.exe"
CONFIG = ROOT / "freefall-voice.toml"
LABEL = "[SKYDIVE TEXT] "
STOP = ("[DISCONNECTED]", "[SKYDIVE CLEAR]", "[RTC] disconnected")
PREPARE = object()


class Reader:
    def __init__(self, *, test=False):
        self.test = test
        self.lock = threading.Lock()
        self.pending = queue.Queue(maxsize=12)
        self.ready = queue.Queue(maxsize=3)
        self.cancel = threading.Event()
        self.disconnected = threading.Event()
        self.running = True
        self.last, self.stamp = "", 0.
        self.replies = self.played = self.errors = 0
        self.workers = [
            threading.Thread(target=self._render, daemon=True),
            threading.Thread(target=self._play, daemon=True),
        ]
        for worker in self.workers:
            worker.start()

    def report(self, note):
        # Diagnostic state contains no text, account information, paths or credentials.
        if self.test:
            print(note, flush=True)
        else:
            try:
                with self.lock:
                    (ROOT / "status.txt").write_text(time.strftime("%Y-%m-%d %H:%M:%S ") + note + "\n", encoding="utf-8")
            except OSError:
                pass

    def reset(self):
        self.cancel.set()
        self.cancel = threading.Event()
        self.last, self.stamp = "", 0.
        for q in (self.pending, self.ready):
            while True:
                try:
                    q.get_nowait()
                except queue.Empty:
                    break

    def feed(self, line):
        line = line.rstrip("\r\n")
        if line.startswith(STOP):
            if not line.startswith("[SKYDIVE CLEAR]"):
                self.disconnected.set()
            self.reset()
        elif line.startswith("[RTC] connecting") or line.endswith("] session.created"):
            self.disconnected.clear()
            if self.pending.empty() and settings()["enabled"]:
                self.pending.put_nowait((self.cancel, PREPARE))
        elif line.startswith(LABEL):
            self.disconnected.clear()
            answer = spoken_text(line[len(LABEL):])
            key, now = answer.lower(), time.monotonic()
            if not key or not settings()["enabled"]:
                return
            if self.last == key and now - self.stamp < 4.0:
                self.stamp = now
                return
            if self.pending.full() or (self.last and key.startswith(self.last) and now - self.stamp < 1.0):
                self.reset()
            self.last, self.stamp = key, now
            self.replies += 1
            self.pending.put_nowait((self.cancel, answer))
            self.report("reply received")

    def _render(self):
        engine = None
        used = 0
        while self.running:
            try:
                token, answer = self.pending.get(timeout=1)
            except queue.Empty:
                if engine is not None and (self.disconnected.is_set() or time.monotonic() - used > 90):
                    engine = None
                continue
            if token.is_set():
                continue
            used = time.monotonic()
            try:
                if engine is None:
                    try:
                        engine = Engine()
                    except MemoryError:
                        engine = Engine(quantized=True)
                    self.report("model ready " + engine.precision)
                if answer is PREPARE:
                    continue
                for sentence in segments(answer):
                    cfg = settings()
                    if token.is_set() or not cfg["enabled"]:
                        break
                    wav, duration = engine.render(sentence, cfg["speaker"], cfg["speed"])
                    while not token.is_set() and self.running:
                        try:
                            self.ready.put((token, wav, duration), timeout=0.1)
                            break
                        except queue.Full:
                            pass
                    used = time.monotonic()
            except Exception as ex:
                self.errors += 1
                self.report("synthesis error " + type(ex).__name__)

    def _play(self):
        while self.running:
            try:
                token, wav, duration = self.ready.get(timeout=0.2)
            except queue.Empty:
                continue
            if token.is_set() or not settings()["enabled"]:
                continue
            try:
                self.report(f"playing {duration:.2f}s")
                if play_buffer(wav, duration, token):
                    self.played += 1
                    self.report("played")
            except Exception as ex:
                self.errors += 1
                self.report("playback error " + type(ex).__name__)

    def close(self):
        self.running = False
        self.reset()
        for thread in self.workers:
            thread.join(timeout=1.5)


def run(sandbox=False):
    args = [str(EXE), "--session-config", str(CONFIG), "--transport", "rust"]
    if sandbox:
        # Only the synthetic two-button screen is shared in this mode.
        args += ["--mode", "sandbox", "--no-mic", "--no-wake-word", "--timeout", "16",
                 "--prompt", "请只用一个 text1 标签回答“你好，我在。你想先看哪个窗口？”，不要操作电脑。"]
    else:
        args += ["--mode", "windows", "--bar"]
    reader = Reader(test=sandbox)
    try:
        # Text from the model is data. It is never a shell argument or a command.
        with subprocess.Popen(args, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                              stderr=subprocess.DEVNULL, cwd=EXE.parent,
                              creationflags=subprocess.CREATE_NO_WINDOW) as ff:
            for raw in ff.stdout:
                reader.feed(raw.decode("utf-8", "replace"))
            code = ff.wait()
    finally:
        reader.close()
    if sandbox:
        print("replies", reader.replies, "played", reader.played, "errors", reader.errors)
        return 0 if reader.replies and reader.played and not reader.errors else 1
    if code:
        ctypes.windll.user32.MessageBoxW(None, "请检查 Freefall 程序和语音配置文件。", "Freefall 启动失败", 0x10)
    return code


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--sandbox-test", action="store_true")
    arguments = parser.parse_args()
    raise SystemExit(run(arguments.sandbox_test))
