<div align="center">

<img src="docs/图标.png" width="96" alt="禁漫书架图标" />

# 禁漫书架 · JMComic Shelf

禁漫天堂（JMComic）第三方客户端：广告屏蔽、收藏夹检索、画廊、本地历史、多端

[![最新版本](https://img.shields.io/github/v/release/Slumber999/JMComic-Shelf?style=flat-square&label=Release&color=F97316)](https://github.com/Slumber999/JMComic-Shelf/releases)
![支持平台](https://img.shields.io/badge/Windows_10_%2F_11-Android_8%2B-3DDC84?style=flat-square)
[![MIT 许可证](https://img.shields.io/badge/License-MIT-5271C4?style=flat-square)](LICENSE)

**[下载最新版本](https://github.com/Slumber999/JMComic-Shelf/releases/latest)**　·　[桌面端](#桌面端)　·　[安卓端](#安卓端)　·　[本地构建](#本地构建)　·　[反馈问题](https://github.com/Slumber999/JMComic-Shelf/issues)

</div>

## 下载安装

在 [Releases](https://github.com/Slumber999/JMComic-Shelf/releases) 中展开对应版本的 **Assets**，按设备选择文件。

| 平台 | 下载与使用 |
| --- | --- |
| Windows 10 / 11（x64） | 免安装版可直接运行 `.exe`。 |
| Android 8 及以上（arm64） | 下载 `.apk`，在手机上打开并安装。 |

作者尚未在 macOS、Linux、iOS 等其他系统上验证运行情况。如有需要，可参考[本地构建](#本地构建)自行构建并测试。

## 桌面端

### 搜索与收藏夹

| 搜索 | 收藏夹 |
| :---: | :---: |
| [![搜索首页，包含关键词筛选、官方标签、收藏标签和本地标签](docs/搜索.png)](docs/搜索.png) | [![收藏夹，可按收藏时间排序、切换分组和展开常用标签](docs/收藏夹.png)](docs/收藏夹.png) |

- **组合搜索**　点击首页标签即可搜索。想缩小范围，可以用「包含」和「排除」组合条件，例如 `纯爱 +校园 -奇幻`，再按分类、年份或月份筛选。
- **收藏标签**　在漫画详情的「收藏」菜单里选择「收藏标签」，勾选喜欢的标签。回到搜索首页，点击「收藏」旁的齿轮即可管理。
- **查找收藏**　建立本地索引后，可以按标题、作者或禁漫号快速查找。选中多个标签时，只显示同时包含这些标签的漫画。首次筛选可能需要联网补全标签。
- **整理与迁移**　用本地分组整理收藏，未登录时也能使用临时收藏夹。收藏索引可以导出备份，导入后作品会进入临时收藏夹。

### 下载与本地库存

| 下载与导出任务 | 本地库存 |
| :---: | :---: |
| [![任务抽屉，显示下载速度、各任务进度和排队状态](docs/下载.png)](docs/下载.png) | [![本地库存，包含下载目录、导出目录、标签云和检查更新入口](docs/本地库存.png)](docs/本地库存.png) |

- **直接导出**　选择 CBZ 或 PDF 即可开始，无需手动预先下载。导出会保留已有的本地图片。
- **查看进度**　打开「任务」查看下载速度和排队状态，按名称或章节查找任务，也可以只看失败项。
- **查找本地漫画**　在「下载目录」与「导出目录」之间切换，按关键词或标签云查找。新增本地文件后点「刷新」，想知道连载有没有新章节则点「检查更新」。

### 评论与设置

| 全站评论 | 设置 |
| :---: | :---: |
| [![全站最新评论，可添加屏蔽关键词或开启高频关键词过滤](docs/全站评论.png)](docs/全站评论.png) | [![设置抽屉，包含账号、界面语言、历史来源、本地历史上限和下载格式](docs/设置.png)](docs/设置.png) |

- **评论过滤**　点击评论可查看对应漫画。打开「屏蔽」添加关键词，或启用「屏蔽高频关键词」过滤常见广告。
- **浏览历史**　官方历史跟随账号同步。本地历史仅保存在当前设备，上限可选 **500、1000 或 1500 本**。
- **文件管理**　在设置中分别指定下载与导出目录。下载图片可选 JPG、PNG 或 WebP。

## 安卓端

### 搜索与立体书架

从左到右依次为 **搜索首页、收藏夹、立体书架、全站评论**。

[![安卓端搜索首页、收藏夹、本地立体书架和全站评论](docs/安卓.png)](docs/安卓.png)

### 筛选、回看与画廊

从左到右依次为 **收藏夹标签筛选、评论关键词屏蔽、浏览历史日历、画廊**。

[![安卓端标签筛选抽屉、评论屏蔽面板、历史日历和双列画廊](docs/安卓2.png)](docs/安卓2.png)

## 本地构建

项目使用 Tauri 2、Vue 3 和 Rust。请先安装 [Rust](https://www.rust-lang.org/tools/install)、[Node.js](https://nodejs.org/)、[pnpm](https://pnpm.io/installation)，并按 [Tauri 开发环境指南](https://v2.tauri.app/start/prerequisites/) 配置对应平台的依赖。

```bash
git clone https://github.com/Slumber999/JMComic-Shelf.git
cd JMComic-Shelf
pnpm install
pnpm tauri dev
```

在 Windows 上按需选择一种打包方式。

```bash
# 免安装版，生成 src-tauri/target/release/jmcomic-shelf.exe
pnpm tauri build --no-bundle

# 同时生成 NSIS 安装包
pnpm tauri build --bundles nsis
```

## 反馈与贡献

欢迎提交 [Issue](https://github.com/Slumber999/JMComic-Shelf/issues) 或 Pull Request。报告问题时，请附上系统版本、软件版本和复现步骤，截图或日志中请隐去账号等个人信息。

如果禁漫书架对你有帮助，欢迎点亮 ⭐ Star。

## 免责声明

- 本工具仅供学习、研究、交流使用，请勿用于商业用途
- 使用者应自行承担使用风险；作者不对使用本工具造成的任何损失、法律纠纷或其他后果负责
- 请遵守你所在地区的法律法规，支持正版

## Star History

<a href="https://www.star-history.com/?repos=Slumber999%2FJMComic-Shelf&type=date&legend=top-left">
 <picture>
   <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/chart?repos=Slumber999/JMComic-Shelf&type=date&theme=dark&legend=top-left" />
   <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/chart?repos=Slumber999/JMComic-Shelf&type=date&legend=top-left" />
   <img alt="Star History Chart" src="https://api.star-history.com/chart?repos=Slumber999/JMComic-Shelf&type=date&legend=top-left" />
 </picture>
</a>

## 许可证与致谢

- [MIT License](./LICENSE)
- 基于 [lanyeeee/jmcomic-downloader](https://github.com/lanyeeee/jmcomic-downloader) 二次开发：原始版权、核心下载逻辑与界面设计归原作者所有
- 本项目新增部分同样以 MIT 协议开源
