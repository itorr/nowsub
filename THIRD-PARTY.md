# 源码与第三方资源

NowSub！的初始实现来自同一作者的实时字幕和本地识别桥。NowSub！自有源码采用 [Apache-2.0](LICENSE)。第三方代码、模型、字体及其他资源各自沿用原许可。

- [sherpa-onnx 1.13.2](https://github.com/k2-fsa/sherpa-onnx/blob/v1.13.2/LICENSE) 提供 VAD、重采样及 SenseVoice 推理绑定。其静态包还含 [ONNX Runtime](https://github.com/microsoft/onnxruntime/blob/main/LICENSE)、[Kaldi](https://github.com/kaldi-asr/kaldi/blob/master/COPYING) 等第三方代码，分发二进制时应一并附上原生依赖的许可与声明。
- [SenseVoice](https://github.com/FunAudioLLM/SenseVoice) 的 ONNX 模型资源沿用下载包中的说明，该资源指向 [FunASR 模型许可说明](https://github.com/modelscope/FunASR#license)。
- [Silero VAD](https://github.com/snakers4/silero-vad/blob/master/LICENSE) 的模型许可及版权声明见上游仓库。
- [Aud-IO](https://github.com/audcore/aud-io/tree/9a824ba03b43110b3a7f616e9ca278cb0f96cdac) SDK 使用 MIT 许可，完整声明随 Aud-IO 输入模块打包。
- [Steinberg VST 3 SDK](https://github.com/steinbergmedia/vst3sdk) 的接口代码采用 MIT 许可，许可全文随 NowSub！ VST3 包附带。
- [Spout2](https://github.com/leadedge/Spout2/tree/39ad8b1e14a30926bb00d9d9edf7c152976753b1) 的 DirectX 11 SDK 采用 BSD-2-Clause 许可，Copyright (c) 2014–2025 Lynn Jarvis。SDK 内的像素转换代码源自 [ANGLE](https://chromium.googlesource.com/angle/angle/+/main/LICENSE)，Copyright (c) 2002–2010 The ANGLE Project Authors。两份许可全文均随桌面版打包。本地修订让共享内存锁在收到 `WAIT_ABANDONED` 时仍按已取得所有权处理。
- 粤语翻译按需获取 [llama.cpp 的 Windows CPU 版](https://github.com/ggml-org/llama.cpp/releases/tag/b12843)，引擎采用 [MIT 许可](https://github.com/ggml-org/llama.cpp/blob/b12843/LICENSE)，随引擎保留 [OpenMP 许可](https://github.com/llvm/llvm-project/blob/main/openmp/LICENSE.TXT)。
- 中英双向翻译使用 [Mozilla Firefox Translations 的模型](https://github.com/mozilla/translations)，由 [Bergamot](https://github.com/browsermt/bergamot-translator) 推理。Windows 包使用 [BergamotTranslatorSharp 0.7.0 的原生 DLL](https://www.nuget.org/packages/BergamotTranslatorSharp/0.7.0)，可从[对应源码](https://github.com/Freeesia/BergamotTranslatorSharp/tree/v0.7.0)和其中的 Bergamot 子模块获取源代码。[MPL-2.0 许可全文](https://www.mozilla.org/MPL/2.0/)。
- [RustFFT](https://github.com/ejmahler/RustFFT) 为输入降噪提供傅里叶变换，采用 MIT 或 Apache-2.0 许可。
- [Coolicons 的 book-open 图标](https://coolicons.cool/icons/book-open) 用于学习环境噪声按钮，采用 [MIT 许可](https://github.com/krystonschwarze/coolicons/blob/main/LICENSE)，声明见下文。
- Rust 依赖与 [Microsoft WebView2 SDK](https://learn.microsoft.com/en-us/microsoft-edge/webview2/) 各自保留原许可。模型、音频样本和编译产物不进入 Git 历史。

## Coolicons

MIT License

Copyright (c) 2026 Kryston Schwarze

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
