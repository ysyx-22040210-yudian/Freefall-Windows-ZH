"""Small offline voice picker. All previews are bundled files."""
import ctypes
import tkinter as tk
from tkinter import messagebox
import winsound

from speech import ROOT, settings, save_settings

VOICES = (
    (14, "轻柔女声", "语速轻快，适合日常问答"),
    (44, "明亮女声", "咬字清晰，语气活泼"),
    (58, "沉稳男声", "声音偏低，语速平稳"),
)
BG, INK, DIM, ACTIVE, LIGHT = "#f3f6fb", "#162d4c", "#536988", "#0866cf", "#e6f1ff"


def main():
    ctypes.windll.user32.SetProcessDPIAware()
    root = tk.Tk()
    root.title("Freefall  ·  中文语音")
    root.resizable(False, False)
    root.config(bg=BG, padx=22, pady=18)
    root.option_add("*Font", "{Microsoft YaHei UI} 10")
    prefs = settings()
    voice = tk.IntVar(value=prefs["speaker"])
    enabled = tk.BooleanVar(value=prefs["enabled"])
    note = tk.StringVar(value="试听在本机播放，不会连接 Skydive。")
    rows = {}

    def label(parent, text, size, color, **kw):
        return tk.Label(parent, text=text, bg=parent["bg"], fg=color,
                        font=("Microsoft YaHei UI", size, kw.get("weight", "normal")),
                        anchor="w", bd=0)

    def stop():
        winsound.PlaySound(None, 0)

    def preview(sid, name):
        try:
            stop()
            clip = ROOT / "previews" / f"{sid}.wav"
            winsound.PlaySound(str(clip), winsound.SND_FILENAME | winsound.SND_ASYNC | winsound.SND_NODEFAULT)
            note.set("正在试听" + name + "。点「使用」后生效。")
        except RuntimeError:
            messagebox.showerror("试听未能播放", "请检查 Windows 默认播放设备。")

    def update():
        for sid, button in rows.items():
            selected = voice.get() == sid
            button.config(text="已选" if selected else "使用",
                          bg=ACTIVE if selected else LIGHT, fg="white" if selected else ACTIVE)

    def select(sid=None):
        if sid is not None:
            voice.set(sid)
            enabled.set(True)
        try:
            save_settings(dict(speaker=voice.get(), speed=1.02, enabled=enabled.get()))
        except OSError:
            messagebox.showerror("保存未成功", "请检查语音目录是否可写。")
            return
        update()
        note.set("设置已保存，下条回复生效。" if enabled.get() else "自动朗读已关闭，文字回复仍然可见。")

    label(root, "中文语音", 17, INK, weight="bold").pack(fill="x")
    label(root, "选择 Freefall 朗读回复时的声音", 10, DIM).pack(fill="x", pady=(4, 14))
    for sid, title, detail in VOICES:
        row = tk.Frame(root, bg="white", padx=13, pady=12)
        row.pack(fill="x", pady=4)
        info = tk.Frame(row, bg="white")
        info.pack(side="left", padx=(0, 24))
        label(info, title, 11, INK, weight="bold").pack(fill="x")
        label(info, detail, 9, DIM).pack(fill="x", pady=(3, 0))
        style = dict(width=6, pady=4, relief="flat", bd=0, cursor="hand2", activebackground="#cfdef7")
        button = tk.Button(row, command=lambda i=sid: select(i), **style)
        button.pack(side="right", padx=(8, 0))
        rows[sid] = button
        tk.Button(row, text="试听", bg=BG, fg=INK, command=lambda i=sid, n=title: preview(i, n),
                  **style).pack(side="right")
    foot = tk.Frame(root, bg=BG)
    foot.pack(fill="x", pady=(15, 5))
    tk.Checkbutton(foot, text="自动朗读回复", bg=BG, fg=INK, bd=0, activebackground=BG,
                   variable=enabled, command=select).pack(side="left")
    tk.Button(foot, text="停止试听", bg=BG, fg=ACTIVE, bd=0, relief="flat",
              cursor="hand2", command=stop).pack(side="right")
    tk.Label(root, textvariable=note, font=("Microsoft YaHei UI", 9), bg=BG,
             fg=DIM, anchor="w").pack(fill="x")
    update()
    root.protocol("WM_DELETE_WINDOW", lambda: (stop(), root.destroy()))
    root.bind("<Escape>", lambda event: root.destroy())
    root.mainloop()


if __name__ == "__main__":
    main()
