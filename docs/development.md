# 构建与开发

[返回首页](../README.md)

- [构建桌面版](#构建桌面版) · [打包和更新](#打包和更新) · [本地服务与日志](#本地服务与日志)
- [火山引擎识别](#火山引擎识别) · [源码目录](#源码目录)

## 构建桌面版

- **构建环境**。Windows x64、PowerShell 7、Rust 和 MSVC。构建声核 FX 或 VST3 时还需要 CMake。
- **WebView2**。桌面端由 Win32 托管 Microsoft Edge WebView2 Runtime。
  构建脚本会准备固定版本的 SDK，也可将 `NOWSUB_WEBVIEW2_SDK` 指向已解包的 SDK 目录。

在仓库根目录用 PowerShell 运行构建脚本。

```powershell
pwsh -File scripts/build.ps1
```

脚本以低优先级串行构建，默认把运行文件放到 `dist/runtime/`。桌面程序内置输入电平表和频谱降噪，无需额外构建参数。使用 `-Test` 时会运行输入采样、电平订阅、降噪和设置保存等 Rust 测试。Windows CI 还会用 Node.js 检查设备切换、电平显示和输入处理控件。

桌面和识别服务共用 `NowSub.exe`，输入、识别和翻译模块放在 `modules/`。
运行 `dist/runtime/NowSub.exe --demo` 可预览字幕样式。

### 可选组件

| 参数 | 用途 |
| --- | --- |
| `-Fx` | 构建声核效果器 |
| `-Fx -Vst3Framework '<框架目录>'` | 同时构建 VST3，目录须包含 `Interfaces.cpp` 和 `sdk/pluginterfaces` |
| `-Volcengine` | 加入火山引擎识别模块 |
| `-Models '<模型目录>'` | 校验并预置本地识别模型，目录内容见[本地模型](models.md) |

## 打包和更新

生成安装包或便携包，见 [Windows 安装包](../installer/README.md)。

「关于」里的「检查更新」会读取官网的 `/version.json`。发布脚本会按实际已上线的安装包生成更新清单。暂无公开版本时，`web/version.json` 的 `version` 使用 `null`。

## 本地服务与日志

- **识别 API**。默认连接 `ws://127.0.0.1:45261/v1/captions`。接口和消息格式见[字幕 API](api.md)。
- **OBS 网页源**。从设置或右键菜单复制网页地址。网页源通过本机字幕 API 接收字幕和样式。
- **运行日志**。桌面和识别服务共用[数据目录](usage.md#安装版与便携版)中的 `nowsub.log`。每行含 UTC 时间、进程与操作阶段。
  日志只记录流程与结果，音频、字幕、译文和凭据均省略。文件达到 4 MiB 后保留近期记录。

## 火山引擎识别

1. 构建时加 `-Volcengine`，将 `volcengine.asr.nowsub` 放入运行目录的 `modules/`。
2. 设置 `NOWSUB_VOLC_API_KEY`。使用旧版鉴权时，设置 `NOWSUB_VOLC_APP_KEY` 和 `NOWSUB_VOLC_ACCESS_KEY`。
   资源 ID 可通过 `NOWSUB_VOLC_RESOURCE_ID` 覆盖。
3. 在运行目录显式启动火山引擎服务，并从另一个终端连接桌面客户端。

```powershell
.\NowSub.exe --service --recognizer volcengine --live-language --vad-model '<Silero VAD 文件路径>'
.\NowSub.exe --ws ws://127.0.0.1:45261/v1/captions
```

启用后，语音片段会发送到火山引擎并按片段返回识别结果。
自动模式支持中文方言和英语。识别日语或韩语时，在「优先语言」中选对应语言。详见[火山引擎模块说明](../recognizers/volcengine/README.md)。

## 源码目录

| 目录 | 用途 |
| --- | --- |
| `core` | 读取音频、管理识别流程、发布字幕 API |
| `input-api` | 版本化模块 ABI 与 C 头文件 |
| `inputs/device`、`inputs/pcm`、`inputs/aud-io` | 系统设备、共享 PCM 和 Aud-IO 输入 |
| `recognizers/sensevoice`、`recognizers/volcengine` | 本机与云端识别 |
| `translations/local` | 本机翻译适配器 |
| `desktop` | 托盘、窗口、WebView2 宿主与系统操作 |
| `audcore-fx` | 声核和 VST3 适配器、运行时发现 |
| `web` | 桌面设置、字幕画布、网页源和官网 |

`.in.nowsub`、`.asr.nowsub` 和 `.tr.nowsub` 分别对应输入、识别和翻译模块。每个取音会话独立运行，多个会话可复用同一份模型文件。接口细节见[模块接口](modules.md)。
