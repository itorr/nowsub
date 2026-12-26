Aud-IO 的头文件、实现和 MIT 许可证取自 [Aud-IO](https://github.com/audcore/aud-io) 提交 `10e54a2650c98d14edc2f8cb66a60846ec21652f`。NowSub 的 Rust 适配层使用 Apache-2.0。

本地保留 `aud_io_list_source_aliases` 同步查询接口，供输入模块获取当前快照。更新 SDK 时需保留其声明和实现，与订阅接口共用音源枚举和别名读取逻辑。
