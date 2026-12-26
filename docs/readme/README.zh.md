<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../../marka/solis-logo-koyu.svg">
  <img src="../../marka/solis-logo-acik.svg" alt="Solis" width="340">
</picture>

<h3>由你安排的 Windows 11 任务栏。</h3>

<p>挑选小组件，拖到想要的位置，选一个主题。关闭后，Windows 任务栏立即恢复。</p>

<p>
<a href="https://github.com/UmutCanYT2009/solis/releases/latest"><img src="https://img.shields.io/github/v/release/UmutCanYT2009/solis?style=flat-square&color=F95F41&label=solis" alt="Release"></a>
<img src="https://img.shields.io/badge/Windows-11-4A201E?style=flat-square" alt="Windows 11">
<img src="https://img.shields.io/badge/Rust-2024-4A201E?style=flat-square" alt="Rust">
<a href="../../LICENSE"><img src="https://img.shields.io/badge/GPL-3.0-F95F41?style=flat-square" alt="GPL-3.0"></a>
</p>

<h3><a href="https://github.com/UmutCanYT2009/solis/releases/latest">⬇ 下载 Windows 版</a></h3>

<sub><a href="../../README.md">English</a> · <a href="README.tr.md">Türkçe</a> · <a href="README.de.md">Deutsch</a> · <a href="README.es.md">Español</a> · <a href="README.fr.md">Français</a> · <a href="README.pt.md">Português</a> · <a href="README.ru.md">Русский</a> · <a href="README.ar.md">العربية</a> · <a href="README.fa.md">فارسی</a> · <b>中文</b></sub>

<br><br>

<img src="../../docs/img/solis-en.png" alt="Solis 任务栏、岛面板和快速设置" width="100%">

</div>

## 为什么选择 Solis

<table>
<tr>
<td width="50%" valign="top"><b>🧩 布局由你决定</b><br>100 多个小组件：时钟、天气、日历、待办、系统、市场、新闻、笔记等。拖到任务栏上即可添加，拖出即可移除。</td>
<td width="50%" valign="top"><b>🏝️ 岛</b><br>任务栏中央的时钟、音乐和计时器。悬停即可打开面板，太阳或月亮随你的一天移动。</td>
</tr>
<tr>
<td width="50%" valign="top"><b>🔎 一处查找</b><br>应用、文件、Windows 设置、计算和汇率都在一个搜索框里。也可以用 Win 键打开。</td>
<td width="50%" valign="top"><b>🎛️ 快速设置</b><br>声音、网络、蓝牙、亮度、电源模式和各应用音量。</td>
</tr>
<tr>
<td width="50%" valign="top"><b>📋 剪贴板历史记录</b><br>用 Win+V 查看文字、图片和文件。只保存在内存中；固定的内容会加密保存。</td>
<td width="50%" valign="top"><b>🪟 窗口工具</b><br>实时预览、已保存的布局、窗口切换器，以及工作、游戏、学习各用一套任务栏。</td>
</tr>
<tr>
<td width="50%" valign="top"><b>🎨 你的外观</b><br>18 个主题（含玻璃）、强调色、圆角和经典全宽样式。可放在底部、顶部、左侧或右侧，支持每个显示器。</td>
<td width="50%" valign="top"><b>🌍 10 种语言</b><br>应用跟随 Windows 语言，也可自行选择。</td>
</tr>
</table>

<img src="../../docs/img/duzen-en.png" alt="你的外观" width="100%">

## 安装

1. 从[最新版本](https://github.com/UmutCanYT2009/solis/releases/latest)下载 **solis.exe**。
2. 运行它，选择要让 Solis 接管的功能。如果设为随电脑启动，它会把自己复制到 `%USERPROFILE%\.solis\bin`。
3. 右键点击任务栏，选择**编辑任务栏**。

> [!NOTE]
> 该文件尚未进行代码签名，首次运行时 Windows 可能显示蓝色的 SmartScreen 警告。如果你是从本页下载的，请选择**更多信息 > 仍要运行**，或自行构建。

适用于 Windows 11（64 位）。 如需移除，请在“编辑 > 行为”中关闭**随电脑启动**，从右键菜单退出 Solis，然后删除 `.solis` 文件夹。

## 隐私

Solis 没有服务器、没有账户、没有遥测，不收集任何信息。小组件直接连接各自的来源，并且只在你使用时连接：

| 小组件 | 连接到 | 发送内容 |
| --- | --- | --- |
| 天气 | open-meteo.com | 你输入的城市及其坐标 |
| 新闻 | rss.dw.com, trthaber.com | 不含任何个人信息 |
| 价格 | Yahoo Finance | 你查看的代码 |
| 延迟 | 1.1.1.1 | 一次 ping |
| 更新 | github.com | 仅在点击“检查”时 |

## 自行构建

需要 [Rust](https://rustup.rs) 和 [w64devkit](https://github.com/skeeto/w64devkit/releases)（把它的 `bin` 文件夹加入 PATH）。`rust-toolchain.toml` 会选择正确的版本。

```powershell
# once, after installing w64devkit
Get-ChildItem "$(Split-Path (Split-Path (Get-Command gcc).Source))\lib\gcc\*\*\libgcc.a" | Copy-Item -Destination { "$($_.DirectoryName)\libgcc_eh.a" }

git clone https://github.com/UmutCanYT2009/solis.git
cd solis
cargo test
cargo build --release
```

生成的文件是 `target\release\solis.exe`。设置以纯文本文件保存在 `%USERPROFILE%\.solis`。

## 参与贡献

欢迎在 [Issues](https://github.com/UmutCanYT2009/solis/issues) 提交错误报告、想法和翻译修正。每种语言对应一个文件：`lang/<代码>/LC_MESSAGES/solis.po`。

## 许可证

Solis 是采用 [GNU GPL v3.0](../../LICENSE) 的自由软件。你可以使用、研究、修改和分享它；你分发的版本必须以相同许可证保持开源。所用库的声明见 [THIRD-PARTY.txt](../../THIRD-PARTY.txt)。

界面使用 [Slint](https://slint.dev) 制作。
