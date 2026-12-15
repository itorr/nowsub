# 本地模型

从桌面端 0.1.1 起，可以直接从已配置的上游站点安装模型。用 PowerShell 等待进程并查看结果：

```powershell
$download = Start-Process -FilePath .\NowSub.exe -ArgumentList '--download-models' -Wait -PassThru
Get-Content "$env:LOCALAPPDATA\NowSub\nowsub.log" -Tail 12
$download.ExitCode
```

模型统一存到状态目录的 `assets/`，用内容 MD5 命名，无文件扩展名。安装版状态位于 `%LOCALAPPDATA%\NowSub`，便携版位于程序旁的 `nowsub-data`。可用 `--download-log` 指定日志。手动为外部引擎准备模型时可用 `--models-dir` 导出其需要的文件名。

大文件使用 4 MiB 分块。多条连接从同一个队列领取实际文件块，完成后沿原连接继续领取。失败的块重排队。每个下载域名的两个连接从系统 DNS 的不同结果开始，HTTPS 仍校验原域名。使用系统代理时会按实际代理连接取址，目标 CDN 的 IP 由代理决定。整文件通过固定 SHA-256 后才会替换本地文件。

| 文件 | 内置直链来源 |
| --- | --- |
| SenseVoice int8 | [Hugging Face 原始转换](https://huggingface.co/csukuangfj/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17/resolve/main/model.int8.onnx) · [HF Mirror](https://hf-mirror.com/csukuangfj/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17/resolve/main/model.int8.onnx) · [ModelScope](https://modelscope.cn/models/WEAAEW/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17/resolve/master/model.int8.onnx) · [Hugging Face 备用仓库](https://huggingface.co/chris-cao/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-int8-2024-07-17/resolve/main/model.int8.onnx) · [备用仓库 HF Mirror](https://hf-mirror.com/chris-cao/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-int8-2024-07-17/resolve/main/model.int8.onnx) |
| SenseVoice 词表 | [Hugging Face](https://huggingface.co/csukuangfj/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17/resolve/main/tokens.txt) · [HF Mirror](https://hf-mirror.com/csukuangfj/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17/resolve/main/tokens.txt) · [ModelScope](https://modelscope.cn/models/WEAAEW/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17/resolve/master/tokens.txt) |
| Silero VAD | [sherpa-onnx GitHub](https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/silero_vad.onnx) · [Hugging Face 镜像](https://huggingface.co/daxpatel235/silero-vad/resolve/main/silero_vad.onnx) · [HF Mirror](https://hf-mirror.com/daxpatel235/silero-vad/resolve/main/silero_vad.onnx) |

还核验了 [SenseVoice 备用权重](https://huggingface.co/twmht/sherpa-onnx-sense-voice-small/blob/main/model.int8.onnx)、[Silero VAD 备用仓库](https://huggingface.co/LlamaPal/silero-vad/blob/main/silero_vad.onnx)及其 HF Mirror，以及 [Silero VAD GitHub Raw 直链](https://raw.githubusercontent.com/maxwhipw/marmalade-stt-android/main/app/src/main/assets/vad/silero_vad.onnx)。

构建脚本的 `-Models` 参数接收包含以下三个文件的来源目录，校验后可预填测试用便携状态目录。

| 相对路径 | SHA-256 |
| --- | --- |
| `sense-voice/model.int8.onnx` | `c71f0ce00bec95b07744e116345e33d8cbbe08cef896382cf907bf4b51a2cd51` |
| `sense-voice/tokens.txt` | `f449eb28dc567533d7fa59be34e2abca8784f771850c78a47fb731a31429a1dc` |
| `silero_vad.onnx` | `9e2449e1087496d8d4caba907f23e0bd3f78d91fa552479bb9c23ac09cbb1fd6` |

从 sherpa-onnx 的发行资源下载 [SenseVoice int8 模型](https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-int8-2024-07-17.tar.bz2) 和 [Silero VAD](https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/silero_vad.onnx)。SenseVoice 解压后将 `model.int8.onnx` 和 `tokens.txt` 放在 `sense-voice/` 下。保留原模型的许可说明。

## 实时翻译

在「实时翻译」中按方向安装模型。可同时启用多个方向，程序按原文语种选择翻译器。翻译模型与识别模型使用同一个下载器。发布包不携带模型。

- 中英双向使用 [Mozilla 的 Bergamot INT8 模型](https://github.com/mozilla/translations)。含词表和候选词表，中→英约 52 MiB，英→中约 50 MiB。两套模型独立下载，由同一套 Windows x64 推理运行库以单线程 CPU 推理。英语译文和简体中文译文均在本机生成。
- 粤语转普通话使用腾讯 HY-MT1.5 Q4_K_M 和 CPU 版 llama.cpp。首次使用时从 [llama.cpp 官方发行页](https://github.com/ggml-org/llama.cpp/releases/tag/b12843) 自动下载并校验引擎，再准备模型。模型来源包括 [Hugging Face](https://huggingface.co/tencent/HY-MT1.5-1.8B-GGUF)、[HF Mirror](https://hf-mirror.com/tencent/HY-MT1.5-1.8B-GGUF)、[ModelScope](https://modelscope.cn/models/Tencent-Hunyuan/HY-MT1.5-1.8B-GGUF)、[备用 Hugging Face 仓库](https://huggingface.co/zanish-labs/HY-MT1.5-1.8B-GGUF)及其 HF Mirror、[Ollama Registry](https://registry.ollama.ai/v2/Dreagonmon/hy-mt1.5/manifests/1.8b)。遵守[腾讯模型许可](https://huggingface.co/tencent/HY-MT1.5-1.8B-GGUF/blob/0d49e6cb9e01f6c0896186fc3c6f261cac94f9dd/License.txt)。
- 中英双向的全部文件同时提供 Mozilla 和 NowSub 官网模型站直链。中→英的全部文件及英→中的权重和两套词表还有 Hugging Face 与镜像备用源。英→中的候选词表使用 Mozilla 和 NowSub 官网模型站提供的同一份文件。模型沿用 [MPL-2.0](https://www.mozilla.org/MPL/2.0/)。
- 粤语转普通话的腾讯原版文件另有 [hf-mirror.net](https://hf-mirror.net/) 和 [AI 快站](https://aifasthub.com/) 备用直链。
- 中日双向为 Marian INT8。中日双向共用的两套词表各有 11 个内置直链，来源包括 NowSub 官网模型站、Hugging Face、[HF-Mirror](https://hf-mirror.com/)、[hf-mirror.net](https://hf-mirror.net/) 和 [AI 快站](https://aifasthub.com/)。下载后校验 SHA-256。
- 四个 ONNX 权重在 [NowSub！模型下载](https://nowsub-models.magiconch.com/marian-int8/v1/index.html)、[GitHub 模型镜像](https://github.com/itorr/nowsub-models/releases/tag/marian-int8-v1) 和 [Hugging Face 模型仓库](https://huggingface.co/itorr/nowsub-models/tree/b40d74821d4b7fc4ba4cc7a3ec0e8b0f08c6c1c8) 单独分发。客户端还内置 `hf-mirror.com`、`hf-mirror.net` 和 `aifasthub.com` 的 ONNX 直链。所有入口提供相同文件，支持 Range 分块下载，完成后校验 SHA-256。
- 四个 ONNX 权重还可通过 [GH-Proxy](https://gh-proxy.com/) 和 [GHFast](https://ghfast.top/) 下载。两条线路均转发同一 GitHub Release 的文件，每个权重的完整文件已通过 SHA-256 校验。
- 模型域名使用 R2 标准存储。Cloudflare 仅对 `/marian-int8/v1/` 下的 ONNX 文件启用边缘缓存，并去除分块请求的查询参数，使同一文件的多个 Range 共用缓存。更新权重时使用新版本目录。
- 现用的四个 Marian INT8 ONNX 文件由原始权重导出，截至 2026-11-29，两个原仓库的公开提交和讨论中都没有这些 ONNX 文件。已用 HTTP Range 验证仍可下载[中→日原始权重](https://huggingface.co/shun89/opus-mt-zh-ja/blob/4d6641c993017ec68c740c138b57d8c93b26124f/pytorch_model.bin)和[日→中原始权重](https://huggingface.co/shun89/opus-mt-ja-zh/blob/0728b51b9be02330f7bce262a4d47f611fd3a2a4/pytorch_model.bin)，两者均为 PyTorch 格式。两个仓库都有未合并的 Safetensors 转换提交。
- 中→日首个包含权重的版本 `4d6641c` 标注 Apache-2.0。下一次提交只修改 README，删除了许可字段。上述版本与当前版本的 PyTorch 权重 SHA-256 均为 `e6917f037f89db37dc3c2779d17471d9b3de24d601364242398a9a64c1be8fc6`，与本地原始文件一致。日→中当前版本仍标注 Apache-2.0。
- 下载入口提供现用 ONNX、转换说明与许可证。客户端使用 ONNX 权重和词表。

维护者可选用 `-TranslationSources` 增补提供相同 SHA-256 的 HTTPS 镜像。键的格式为 `方向/文件名`，例如 `zh-ja/encoder_model.onnx` 或 `zh-en/model.zhen.intgemm.alphas.bin`，每个值为直链数组。

构建时可用 `-ZhJaRuntime`、`-JaZhRuntime` 指定中日翻译程序目录。打包复制其中的原生 ONNX 可执行文件。开发测试可通过 `NOWSUB_ZH_JA_HOME`、`NOWSUB_JA_ZH_HOME` 复用已准备好的中日引擎与模型。
