# 模块接口 v1

核心只从运行目录下的 `modules/` 加载本机信任的 DLL。模块名使用 ASCII 字母、数字、连字符和下划线。

| 后缀 | 导出入口 | 职责 |
| --- | --- | --- |
| `.in.nowsub` | `nowsub_input_v1` | 打开音频源，提供单声道 Float32 PCM 块，可选枚举设备 |
| `.asr.nowsub` | `nowsub_asr_v1` | 接受单声道 Float32 PCM 和采样率，回传识别 JSON |
| `.tr.nowsub` | `nowsub_translate_v1` | 接受字幕 JSON，返回译文 JSON |

布局见 [C 头文件](../input-api/nowsub.h)。Windows DLL 需要用 `__declspec(dllexport)` 或 `.def` 文件导出对应入口。描述符中的 `size` 是结构大小，`abi` 为 `1`。`open` 失败返回空句柄，句柄由创建它的模块关闭。调用在工作线程串行执行。输入的样本指针借用到下一次 `read`。其他回调中的数据借用到回调返回，核心会及时复制。

输入模块接收 UTF-8 配置。可用 `--input 名称 --input-config '配置'` 指定。`read` 返回 `1` 表示数据可用，`0` 表示超时，`-1` 表示断开。输入源格式或连续性变化时设置 `discontinuity`。

可选入口 `nowsub_input_block_age_ns_v1` 在成功读取后返回当前块首个样本距今的纳秒数，未知时返回 `UINT64_MAX`。学习噪声时，核心只采纳请求之后的音频。未提供该入口的模块仍按原接口读取，队列清空后从第二个块开始学习，以避开正在采集的块。所有音频仍用于识别。

`aud-io.in.nowsub` 提供 Windows 上的 Aud-IO 共享音源。可选发现接口 `nowsub_input_watch_v1` 在列表变化时通知核心，列表仍由原有 `list` 接口读取。结束订阅后，模块须停止使用回调和调用方传入的上下文。

识别模块的初始化 JSON 包含 `language`、`threads`、`model`、`tokens`、`use_itn` 和 `debug`。输出 JSON 包含 `text`、可选的 `lang`、`emotion`、`event`，以及布尔值 `ends_sentence`。模块按自身能力使用配置字段。

翻译模块由 `--translator 名称 --target-language en` 启用。初始化 JSON 含 `target`，单次请求含 `text` 和 `lang`。结果含 `text` 和 `lang`。译文作为字幕消息的 `translation` 字段输出。翻译未产生结果时原文仍然发出。
