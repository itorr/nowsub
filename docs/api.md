# 字幕 WebSocket API v1

默认从 `ws://127.0.0.1:45261/v1/captions` 开始监听。端口不可用时，按端口号依次尝试，直到成功绑定。可用桌面端的 `--api-port` 或独立服务的 `--port` 指定起始端口。监听范围为本机回环，连接无需 Token。OBS 网页源与本机客户端使用同一个端点。浏览器来源 `https://nowsub.magiconch.com` 可读取字幕和样式。本机程序可以发控制消息。

多开时，从对应实例的设置复制 OBS 网页源地址。监听 `45261` 的实例使用 `https://nowsub.magiconch.com/s/`，其他实例的地址包含实际端口。

连接后接收 UTF-8 JSON 文本帧。`channel` 默认是 `speech`。`final` 为 `false` 时，字幕会在后续帧中更新。正式结果可携带 Unix 毫秒时间 `t0` 和时长 `dur`。

```json
{"type":"caption","channel":"speech","data":{"text":"你好","lang":"zh","final":false,"at":1795913095000}}
```

`at` 是发布字幕时的 Unix 毫秒时间，可用于同步停留时长。连接建立时先推送样式快照，然后在有未过期字幕时补发该字幕。样式变化会主动推送。

```json
{"type":"style","data":{"font":null,"size":50,"hold":4,"outline":8,"shadow":55,"blur":5,"distance":3,"textColor":"#ffffff","outlineColor":"#000000"}}
{"type":"set_style","data":{"size":64,"textColor":"#fff0cf"}}
```

字号、描边、模糊和投影距离使用像素。停留使用秒，投影浓度使用百分比。发送 `{"type":"get_style"}` 可以读取当前样式。

`translationMode` 控制字幕输出，可设为 `both`（默认，同时显示）、`source`（仅原文）或 `target`（仅译文）。`target` 模式等待实际译文，不以原文占位。`showPreview` 控制设置打开时字幕浮窗是否显示示例，默认为 `true`。两项均通过 `style` 消息同步，`caption` 消息继续传递原文及译文。

以 `--live-language` 启动时，可以发送语言设置。支持 `auto`、`zh`、`ja`、`yue`、`en`、`ko`。返回同一语言表示已经应用。需要翻译的字幕会先发送 `final: false` 和 `translation.pending: true`，客户端可在译文位置显示原文。译文到达后，字幕的 `translation` 包含 `text` 和目标语种 `lang`。翻译未返回文本时，字幕会携带 `translation.unavailable: true`，可以继续展示原文。

```json
{"type":"set_language","lang":"ja"}
{"type":"language","lang":"ja"}
```

本机可查询并切换系统设备及 Aud-IO 音源。`get_inputs` 返回 `type` 为 `inputs` 的快照，此后 Aud-IO 音源变化会推送更新。在 `set_input` 中传入列表中的 `id`。`default` 表示系统默认设备，Aud-IO 音源使用 `aud-io:共享名`。由宿主提供的 PCM 输入返回 `selectable: false`。

```json
{"type":"get_inputs"}
{"type":"set_input","id":"default"}
```

`inputs` 中的 `inputMeter: true` 表示支持电平表。本机客户端可发送 `{"type":"set_input_meter","enabled":true}` 订阅单声道峰值。测量点在噪声门与频谱降噪之后、压缩与限幅之前。仅订阅连接收到 `{"type":"inputLevel","peak":0.5}`，`peak` 为最近约 60 毫秒内的最大绝对振幅，范围为 0 到 1。若噪声门在此期间拦截了输入，消息还会附带 `blockedPeak`，表示门关闭期间增益后的门前峰值（0 到 1），仅用于显示被拦截的活动。发送 `enabled: false` 或断开连接即可停止。

```json
{"type":"set_input_dsp","gateDb":-36,"gainDb":6}
{"type":"set_input_dsp","learnNoise":true}
{"type":"set_input_dsp","denoise":false}
```

`gateDb` 为噪声门限（-60 到 0 dBFS，-60 为关闭），`gainDb` 为输入增益（-9 到 +32 dB）。`learnNoise: true` 从增益前的单声道信号学习 2 秒环境噪声，成功后自动在噪声门之后开启频谱降噪。`denoise: false` 可取消学习或关闭降噪，保留已有频谱，发送 `denoise: true` 可恢复。设置窗口关闭后，输入处理仍然生效。

`inputs` 快照和本机 `inputDsp` 推送均包含 `gateDb`、`gainDb`、`denoise`、`hasNoiseProfile`、`learning`、`learnFailed` 和 `saveFailed`。学习失败保留原频谱。桌面版将设置及频谱保存到 `nowsub.json` 的 `input-dsp` 项，原始音频与频谱均不通过 WebSocket 发送。

`set_input_dsp` 可附带本连接内递增的整数 `editId`。仅发送方收到的 `inputDsp` 带有 `ack`，表示已处理到该编号。多个客户端同时操作时，快照为本轮最终值，可能与提交值不同。

门限和增益立即生效，连续调整时合并保存。`savePending: true` 表示仍在等待写入。松开滑块时可发送 `{"type":"set_input_dsp","flush":true}` 立即保存当前值，无须重复设置。学习成功后立即保存频谱和降噪开关。`saveFailed: true` 表示保存失败，排除故障后可重新发送相同的值或 `flush`。

可以查询或切换实时翻译。启用时按识别语种选择方向。翻译模块需由客户端或部署程序先准备。

```json
{"type":"get_translation"}
{"type":"set_translation","enabled":true}
{"type":"translation","enabled":true}
```

也可用 `directions` 指定多条方向。支持 `yue-zh`、`zh-ja`、`ja-zh`、`zh-en` 和 `en-zh`。

```json
{"type":"set_translation","enabled":true,"directions":["zh-en","en-zh"]}
```

同一条字幕有多个译文时，首个译文仍在 `data.translation.text`，其余在 `data.translation.additional`，数组中的每项含 `text` 和 `lang`。等待多条译文时，`data.translation.count` 表示译文数量。

## 绘动挂件

绘动中的网页源优先使用宿主提供的 `window.edo`。宿主按挂件所属角色提供数据，网页可以按主题订阅。同一个挂件在联动双方都接收原所属角色的数据。

- `window.edo.version` 当前为 `1`。`window.edo.subscribe(topic, callback)` 返回取消订阅的方法。
- `captions` 主题传递字幕或样式消息数组。第一次回调表示绘动已接管，空数组表示目前没有可显示的数据。每条样式消息是当前角色的样式快照。
- 绘动管理的挂件地址带 `edo=1`，只等待绘动的数据。普通浏览器、OBS 和旧版绘动不支持该 API 时，会连接原来的 NowSub！本机 WebSocket。

## 框内 API

内置页面可从 `window.nowsub.getState()` 取得消息数组，再用 `window.nowsub.subscribe(callback)` 接收变化。订阅函数返回取消订阅的方法。OBS 和普通浏览器中的网页源直接连接 WebSocket。

```js
const state = await window.nowsub.getState();
const unsubscribe = window.nowsub.subscribe(message => console.log(message.type));
await window.nowsub.setStyle({ size: 64 });
// 窗体卸载时结束订阅。
unsubscribe();
```

设置页使用 `setLanguage(lang)`、`getInputs()`、`setInput(id)` 和 `setTranslation(enabled)` 管理识别与翻译。窗口与网页源操作使用 `showSettings()`、`hideWindow()`、`copySource()` 和 `openApiDocs()`。
