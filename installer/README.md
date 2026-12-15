# Windows 安装包

先用 `scripts/build.ps1` 准备运行目录，再用 PowerShell 7 运行 `scripts/package-install.ps1`。安装包由 Inno Setup 6.5 或更高版本生成。可用 `-Compiler` 指定 `ISCC.exe`，用 `-SetupOnly` 单独生成安装包，或用 `-PortableOnly` 单独生成便携包。简体中文沿用声核随仓库保存的 Inno Setup 翻译，英文、日文、韩文使用编译器附带的翻译。

默认读取 `dist/runtime`，在 `dist` 生成带实际版本号的安装包和便携 ZIP。安装包将 `nowsub.exe` 和运行模块安装到当前用户的 `%LOCALAPPDATA%\NowSub\runtime`。便携包解压后运行其中带版本号的 `-portable.exe`。

两个包都从相同清单取程序、模块和许可文件。运行目录已准备中日 ONNX 程序时，也会收录中日双向翻译程序。粤语 CPU 翻译引擎和各方向的模型由 NowSub 按需安装，安装和卸载保留另行下载的模型。

随包附带初雪来信、月夜来信、樱雨物语、草莓奶油、薄荷汽水、星轨协议、命令提示行、漫画对话框和雪夜铃语。打包时用程序校验皮肤包，首次启动把独立副本添加到用户的皮肤库。升级时只添加新版本，保留已有文件和当前选择。

正式发布先在 `web/updates/index.html` 编写面向用户的更新记录，再运行 `./scripts/publish-release.ps1 -Installer ./dist/NowSub-v<版本>-setup.exe`。脚本使用与安装版公钥匹配的 Ed25519 私钥（默认 `%USERPROFILE%\.nowsub-release\key.pem`），校验安装包的实际版本，上传并校验官网可下载的安装包，然后发布官网和更新清单。妥善保存签名私钥，后续版本继续使用同一密钥。安装版可在「关于」开启自动检查，确认后下载、验证并安装新版。
