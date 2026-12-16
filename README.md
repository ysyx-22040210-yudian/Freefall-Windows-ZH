# Freefall Windows 中文语音版

基于 [colonelpanic8/freefall v0.7.0](https://github.com/colonelpanic8/freefall/tree/8a666efcc3a1844f5a2edfe9b27e40c6671b64e3) 的 Windows x64 定制版。保留上游 [MIT 许可证](LICENSE) 和 [原版说明](README.upstream.md)。Freefall 是非官方客户端，连接 Skydive 需使用自己的账号和服务权限。

| 功能 | 使用方式 |
| --- | --- |
| 日志自动清理 | 展开悬浮栏，点击 **Log** 查看条数和占用。保留最近 500 条，队列和文字总计不超过 2,000,000 字节。达到任一上限时，先移除最早的记录。 |
| 本地中文朗读 | 可选的 Kokoro FP32 通过 CPU 合成回复，支持轻柔女声、明亮女声和沉稳男声。 |
| 音色选择 | 可以离线试听，切换音色或关闭自动朗读。 |

单条记录过长时，只截短日志副本。空面板约 16 kB 的队列空间已计入上限。2 MB 限制只覆盖会话日志，进程的其他内存和另行开启的跟踪文件各自独立。

## 运行 Windows 程序

克隆仓库后，在项目根目录打开 PowerShell。先校验 [Windows 程序包](dist/freefall-v0.7.0-logcap-windows-x86_64.zip)，再解压至空目录。程序包包含定制主程序与 v0.7.0 原版音频辅助程序，请将两个 EXE 保留在同一目录。

```powershell
$zip = '.\dist\freefall-v0.7.0-logcap-windows-x86_64.zip'
if ((Get-FileHash -LiteralPath $zip).Hash -ne 'b76392e266faf8c2bb618d7ca2cfd91ed2ee599ca700c0d0acf72867e83d2cae') { throw 'ZIP checksum mismatch' }
Expand-Archive -LiteralPath $zip -DestinationPath .\v0.7.0
```

如只使用悬浮栏，可运行 `.\v0.7.0\freefall.exe --mode windows --bar`。如需本地中文朗读，请改用下面的语音入口。两种入口只开一个。

## 启用中文语音

准备 64 位 Python 3.11 和 Tkinter。在 [sherpa-onnx 语音模型发布页](https://github.com/k2-fsa/sherpa-onnx/releases/tag/tts-models) 下载 [Kokoro 中文 FP32 压缩包](https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models/kokoro-multi-lang-v1_1.tar.bz2)，保留原文件名，放入 `natural-voice` 文件夹。模型和账号数据不随此仓库分发。

首次配置时，从仓库根目录运行以下命令。

```powershell
Set-Location .\natural-voice
$model = '.\kokoro-multi-lang-v1_1.tar.bz2'
if ((Get-FileHash -LiteralPath $model).Hash -ne 'b78e1ac42b852e839cceaafbe88f66806bf5860992d1d7b9a3f2ad1198427aed') { throw 'Model checksum mismatch' }
tar -xf $model
py -3.11 -m venv runtime
.\runtime\Scripts\python.exe -m pip install -r requirements.txt
if (!(Test-Path .\freefall-voice.toml)) { Copy-Item .\freefall-voice.example.toml .\freefall-voice.toml }
.\runtime\Scripts\python.exe .\build_previews.py
Set-Location ..
```

之后从仓库根目录运行下列任一命令。

```powershell
# 试听和选择音色
.\natural-voice\runtime\Scripts\pythonw.exe .\natural-voice\choose_voice.py

# 开启带中文朗读的 Freefall 悬浮栏
.\natural-voice\runtime\Scripts\pythonw.exe .\natural-voice\read_aloud.py
```

语音模板默认手动连接，启用麦克风和主屏幕共享，关闭系统音频采集、唤醒词和系统朗读。请在点击 **Connect** 前核对麦克风、屏幕和账号。**Stop** 可结束会话。中文音频在本机合成，Skydive 会话需要联网。只画圈或点击而没有文字的回复不会触发本地朗读。

## 开发与验证

日志实现见 [session_log.rs](src/bar/session_log.rs) 和 [bar.rs](src/bar.rs)。[补丁](dist/freefall-v0.7.0-logcap.patch) 已应用到仓库的源码，无需重复应用。[SHA-256 校验值](dist/SHA256SUMS-logcap.txt) 覆盖补丁和程序包。

Windows 构建需要 Rust MSVC、Visual Studio C++ Build Tools、CMake、NASM、Git 和 PowerShell 7。在仓库根目录执行以下命令。

```powershell
pwsh -File .\scripts\prepare-deps.ps1
$env:CMAKE_POLICY_VERSION_MINIMUM = '3.5'
$env:CMAKE_TOOLCHAIN_FILE = (Resolve-Path .\packaging\windows\static-opus.cmake).Path.Replace('\','/')
cargo build --locked --release --target x86_64-pc-windows-msvc --bin freefall --bin freefall-rtc
cargo test --locked --release --target x86_64-pc-windows-msvc --lib session_log
```

此版本在 Windows 离线测试中有 296 项通过，0 项失败，1 项依赖额外唤醒词模型的测试按上游设置跳过。日志测试覆盖连续写入 10 万条、两项容量边界、中文截断、清空和回复完整性。没有启用上游自动发布工作流。
