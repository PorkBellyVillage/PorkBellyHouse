<div align="center">

<img src="tools/horrible-logo-to-be-replaced.svg" alt="PorkBellyHouse logo" width="128">

# PorkBellyHouse

基于上游 [YusufOzmen01/openhouse](https://github.com/YusufOzmen01/openhouse) 定制优化的 SteamVR Lighthouse 开源替代驱动：自带 **1.0 基站多站固件（lhbs，支持最多 4 台 1.0 基站）**、**Doorman 无线协议（单接收器最多连 10 台设备 + 支持中继器补信号）**、**大白话简体中文界面 + 微软雅黑字体**，以及独立工具 **「日志记录器」**。

<a href="https://github.com/PorkBellyVillage/PorkBellyHouse/releases"><img src="https://img.shields.io/badge/下载-Windows%20整合包-0078D6?style=for-the-badge&logo=windows&logoColor=white" alt="下载 Windows 版"></a>
&nbsp;
<a href="https://github.com/PorkBellyVillage/PorkBellyHouse/releases"><img src="https://img.shields.io/badge/全部版本-Releases-2563EB?style=for-the-badge&logo=github&logoColor=white" alt="全部 Releases"></a>

[全部 Releases](https://github.com/PorkBellyVillage/PorkBellyHouse/releases) · [上游仓库 (openhouse)](https://github.com/YusufOzmen01/openhouse) · [问题反馈](#反馈问题)

</div>

---

## PorkBellyHouse 定制特性

本分支（`PorkBellyHouse`）在完整同步上游驱动与固件能力的基础上，重点做了中文体验与实用工具增强：
- **大白话简体中文汉化**：重写全部 5 个简体中文语言包（Overlay、接收器管理器、安装器、固件更新器与公共文案），修复多处误翻、漏翻与晦涩机翻。
- **微软雅黑字体**：Windows 简体中文界面统一切换为系统自带微软雅黑（`msyh.ttc`），告别像素字与系统字混排违和感。
- **附带独立工具「日志记录器」（[tools/DoormanLossMonitor](tools/DoormanLossMonitor)）**：无需打开开发工具即可实时监控并记录所有 Doorman 接收器丢包率、双向信号强度和追踪器电量变化。

---

## 简介

PorkBellyHouse（基于 openhouse）可直接替换 SteamVR 原版 Lighthouse 驱动，负责追踪所有 Lighthouse 定位设备，支持 Windows 与 Linux 下的 SteamVR 及 Monado，也可脱离 VR 运行时单独作为 C++ 追踪库使用（参见 [示例项目](apps/example_app) 和 [开发文档](docs/development.md)）。

除核心驱动外，项目还内置两套开源固件与配套工具：
- **lhbs**：HTC 1.0 基站开源固件，突破原厂最多 2 台限制，支持 **最多 4 台 1.0 基站同时工作**。
- **Doorman**：开源 2.4 GHz 无线协议，抗干扰更强，**单个接收器最多支持连接 10 台定位设备**；多余的接收器还可自动作为**中继器**，插在房间另一侧充电头上帮忙补信号。
- **日志记录器（`日志记录器.exe`）**：暗黑微圆角独立监控工具，用于排查 2.4G 无线丢包和记录追踪器掉电曲线。

<div align="center">
<img src="images/overlay-overview.png" width="800">
</div>

---

## 目录
- [PorkBellyHouse 定制特性](#porkbellyhouse-定制特性)
- [日志记录器（DoormanLossMonitor）功能与用法](#日志记录器doormanlossmonitor功能与用法)
- [设备与硬件兼容性](#设备与硬件兼容性)
  - [头显、手柄与追踪器](#头显手柄与追踪器)
  - [基站](#基站)
  - [Doorman 无线协议](#doorman-无线协议)
- [与 SteamVR 原版驱动对比](#与-steamvr-原版驱动对比)
- [安装驱动](#安装驱动)
  - [Monado / WiVRn](#monado--wivrn)
  - [更新与 SteamVR 覆盖修复](#更新与-steamvr-覆盖修复)
- [刷入固件](#刷入固件)
  - [1.0 基站固件（lhbs）](#10-基站固件lhbs)
  - [Doorman 接收器固件](#doorman-接收器固件)
  - [追踪器与手柄无线固件](#追踪器与手柄无线固件)
- [日常使用](#日常使用)
  - [openhouse-overlay 管理端](#openhouse-overlay-管理端)
  - [配置文件路径](#配置文件路径)
- [反馈问题](#反馈问题)
- [更多文档](#更多文档)
- [致谢与开源协议](#致谢与开源协议)

---

## 日志记录器（DoormanLossMonitor）功能与用法

在 [Releases](https://github.com/PorkBellyVillage/PorkBellyHouse/releases) 下载日志记录器。单文件版只需 **`日志记录器.exe`**，目录版需完整解压并保留同级 `_internal` 文件夹。两种版本都使用 Windows WebView2 运行时，并共享当前用户的历史记录和设置。构建与校验见[发布说明](tools/DoormanLossMonitor/RELEASE.md)，或直接运行源码目录中的 [启动丢包监控.bat](tools/DoormanLossMonitor/启动丢包监控.bat)。

### 首次优化信道

在日志记录器首页点击「一键测试优化」，检查确认框里的配置路径。五花肉、OpenHouse 和 XJBHouse 在同一 Windows 用户下默认读取 `%APPDATA%\lh\settings.json`。确认开始时，记录器会按需创建目录和空 JSON 对象，不需要先启动驱动。预览、取消确认和仅环境扫描都不会创建该文件。

「配置路径」支持选择已有的 `settings.json`、选择目录、立即创建或恢复默认路径。自选路径只影响记录器的信道优化，不能更改驱动的读取位置。正常安装请保持默认。已有配置损坏或只读时，记录器会提示并停止写入。

只有验证达标的方案才会写入目标接收器的白名单。记录器保留其他设置和另外两套驱动的扩展字段。为兼容三套驱动，新白名单每台至少 5 个频点，旧固件按更高要求处理。其他软件重新保存策略时，可能舍弃它不认识的扩展字段，如 `fourWaySplit` 或 `wiredPair`。

### 核心功能
1. **实时丢包监控（第一页：丢包监控）**
   - 自动发现本机插入的所有 Doorman 接收器及全部已配对槽位，实时统计每轮丢包率、丢失/轮询包数与双向信号强度（`dBm`）。
   - 支持 **`1s` / `2s` / `5s`** 三档采样频率随时切换。
   - 顶部 4 张 KPI 卡片实时汇总当前丢包、累计均值、峰值时间与最低丢包/信号强度，并按 `<3% 绿 / 3–10% 黄 / ≥10% 红` 自动着色。
2. **结束自动多接收器分色对比**
   - 点击「■ 停止」结束后，图表自动切换为 **「★ 全部接收器对比（按接收器分色）」**，每台主接收器分配不同颜色同图对比，鼠标悬停可同时查看同一时间点所有接收器的丢包率。
   - 随时可通过下拉框或点击下方表格任意行，切换查看单个接收器或单个设备的详细曲线。
3. **类 Premiere Pro（PR）时间轴无级缩放与平移**
   - **鼠标滚轮**：在主图上滚动即可以光标位置为中心无级放大/缩小。
   - **底部 PR 风格缩略时间轴滑条**：显示整段曲线微缩图，拖拽左右蓝色手柄自由缩放局部时间段，拖拽中间高亮区（或在主图按住左键拖拽）左右平移时间轴。
   - **一键复位**：双击图表或点击右上角 **`全览 100%`** 恢复完整时间范围。
4. **追踪器电量监控（第二页：追踪器电量）**
   - 顶部页签一键切换到 **`追踪器电量`**，自动连接 OpenHouse 本地遥测端口（`127.0.0.1:36840`），在记录丢包的同时同步记录所有在线追踪器与手柄的电量曲线、起始/当前电量、掉电变化量及充电状态（⚡），并同步显示你在 Overlay 中自定义的追踪器名称。
5. **一键导出 CSV**
   - 停止记录后点击 **`导出 CSV`**：在「丢包监控」页导出完整丢包明细（含最高/最低极值标记），在「追踪器电量」页导出各设备电量变化记录（UTF-8 带 BOM，Excel 直接打开不乱码）。

### 基本用法
1. 插入 Doorman 接收器并开启追踪器/手柄（如需同步记录电量，请同时启动 SteamVR）。
2. 双击打开 **`日志记录器.exe`**，在右上角选择采样频率（推荐 `2s` 或 `5s`），点击 **`▶ 开始记录`**。
3. 正常游玩或静置测试一段时间后，点击 **`■ 停止`**，程序会自动生成多接收器分色对比图；用滚轮或底部 PR 滑条放大排查丢包尖峰，切到 **`追踪器电量`** 查看各设备掉电曲线，按需点击 **`导出 CSV`** 保存。

---

## 设备与硬件兼容性

### 头显、手柄与追踪器

| 设备 | 支持状态 |
|---|---|
| HTC Vive、Valve Index、Bigscreen Beyond 1/2/2e、Pimax 头显 | 支持（Pimax 仅在 Sboy3 驱动或 Linux Monado 下充分测试，原厂 Pimax 驱动未完整测试） |
| Valve Index 手柄（Knuckles）、Vive 手柄（2016 / Pro） | 支持 |
| HTC Vive 1.0 / 2.0 / 3.0 追踪器 | 支持 |
| Tundra 追踪器 | 支持 |
| Shiftall FlipVR 手柄 | 支持 |
| EOZ 手套 | 支持 |

### 基站

| 基站类型 | 支持状态 |
|---|---|
| Lighthouse 1.0 | 支持；刷入内置 **lhbs** 固件后支持最多 4 台同时使用 |
| Lighthouse 2.0 | 支持 |
| 1.0 与 2.0 混用 | 实验性支持，需在 Overlay 设置中开启 |

### Doorman 无线协议

Doorman 是替代原厂 Watchman 的开源无线协议，抗干扰更强，**单个接收器最多连接 10 台设备**；闲置接收器会自动作为**中继器**补盲信号。详细说明见 [docs/doorman.md](docs/doorman.md)。

> [!IMPORTANT]
> **使用 Doorman 时，接收器和要连接它的追踪器/手柄必须同时刷入 Doorman 固件。** 只刷接收器不刷设备无法配对，刷回原厂后即可重新连回原装 Watchman 接收器。

> [!NOTE]
> 不强制要求使用 Doorman：你原有的 Watchman 接收器不刷任何固件也能直接配合本驱动使用。但强烈推荐升级 Doorman 以显著减少 2.4G 干扰并省下大量 USB 口。

| 接收器型号 | 说明 |
|---|---|
| **Holyiot 21017**（推荐） | Nordic DFU 引导，安装器通过 USB 一键刷入 |
| Nordic nRF52840 Dongle (PCA10059) | Nordic DFU 引导，安装器一键刷入 |
| Pro Micro nRF52840（及兼容板） | Adafruit UF2 引导（若为 Nordic DFU 版请在「其他接收器」选 `Generic nRF52840 (Nordic DFU)`）；强烈建议焊天线 |
| Kuroshin | 首次需拆壳短接焊盘 1 和 5 进 DFU（仅测试过印有二次元图案版本） |
| 通用 nRF52840 / nRF52833 接收器 | 支持 UF2 或 Nordic DFU，在安装器「其他接收器」中选择 |
| SlimeVR nRF52840 / nRF52833 接收器 | Butterfly、FoxDongle、NekoNya、Dawn、AeroRX 等，安装器自动识别并切入 DFU |
| Valve Index 头显内置无线 | 仅刷头显内 2 个无线模块之一，另一个保留原厂以保证麦克风正常（**仅限 Valve Index**） |

| 支持刷入 Doorman 无线固件的设备 | 状态 |
|---|---|
| Valve Index 手柄（含 EV2） | 支持 |
| HTC Vive 1.0 / 2.0 / 3.0 追踪器、Tundra 追踪器 | 支持 |
| Vive 手柄 2016 / Pro | 支持 |
| Shiftall FlipVR 手柄、EOZ 手套 | 支持 |

> [!NOTE]
> 头显本体不需要刷无线固件，只有追踪器、手柄和接收器需要刷 Doorman 固件。

---

## 与 SteamVR 原版驱动对比

| 项目 | SteamVR 原版驱动 | PorkBellyHouse (openhouse) |
|---|---|---|
| 房间学习 | 每台设备各自单独算房间，容易出现某台设备飘到错误位置 | 所有设备共享同一套房间与基站位姿；基站学稳后自动锁定，不再随时间漂移 |
| 丢追踪恢复 | 丢追踪后需重新引导基站，最差需等待数秒 | 只要任意一台已学习基站扫到即瞬间恢复追踪 |
| 反光与遮挡 | 镜面反光或传感器遮挡容易把设备甩飞 | 自动识别并剔除异常反光，坐姿/躺姿/部分遮挡时依然稳定 |
| 高速甩动 | 剧烈挥动容易冲坏 IMU 标定导致丢追踪 | 剧烈运动时自动保护滤波慢状态，大幅减少 Beat Saber 等音游丢追踪 |
| 抖动与卡顿 | 追踪校正容易带来瞬间跳动 | 预测平滑输出、晚到的无线光脉冲照样利用、静止时锁定防微抖 |
| 1.0 基站数量 | 最多 2 台 | 刷入内置 lhbs 固件后最多 **4 台** |
| 2.0 基站切换 | 最多 4 台同时使用 | 同样 4 台，但基站遮挡切换几乎无延迟 |
| 基站电源控制 | 依赖头显蓝牙控制 | 直接通过电脑蓝牙开关基站，并支持蓝牙修改 2.0 基站信道 |
| 1.0 与 2.0 混用 | 不支持 | 实验性支持同一房间混用 |
| 无线连接 | Watchman 易受干扰且 1 个接收器只能连 1 台设备 | Doorman 抗干扰更强，1 个接收器最多连 **10 台**，还支持中继器补盲 |

---

## 安装驱动

**安装前请先关闭 SteamVR（以及 Monado / WiVRn）。**

1. 从顶部 [Releases](https://github.com/PorkBellyVillage/PorkBellyHouse/releases) 下载 `PorkBellyHouse-windows-x64.zip` 并**完整解压**（不要在压缩包里直接点运行）。
2. 双击运行 **`openhouse-installer.exe`**。
3. 点击 **安装驱动（或更新驱动）**。

<div align="center">
<img src="images/installer-home.png" alt="安装程序主页" width="640">
</div>

安装程序会自动定位 SteamVR 路径；如果装在其他库目录，可点右下角 **更改 SteamVR 文件夹** 手动选择。需要卸载还原 SteamVR 原版驱动时，点击主页的 **卸载驱动** 即可。

### Monado / WiVRn
先按上述步骤安装到 SteamVR 目录，启动 Monado 时开启 `steamvr_lh` 驱动（`STEAMVR_LH_ENABLE=1`）。

### 更新与 SteamVR 覆盖修复
SteamVR 自身更新或校验游戏完整性时，可能会把原版 `driver_lighthouse.dll` 覆盖回来。下次启动 SteamVR 时会收到弹窗和 Overlay 顶部红条提示，点击 **修复** 即可离线秒恢复（房间与所有设置都会保留）。

---

## 刷入固件

**只用驱动本身不需要刷任何固件。** 只有想用 3~4 台 1.0 基站，或想用 Doorman 无线协议时才需要刷机。所有刷机与恢复原厂操作都在安装器的 **安装或更新固件** / **恢复固件** 中完成。

<div align="center">
<img src="images/installer-firmware.png" alt="固件刷写页面" width="640">
</div>

### 1.0 基站固件（lhbs）

> [!CAUTION]
> **仅限 HTC Vive 1.0 基站！绝对不要给 2.0 基站刷入，否则会变砖。** 如果你不打算同时使用超过 2 台 1.0 基站，无需刷此固件。

在安装器进入 **安装或更新固件 > 1.0 基站**，按界面指引先拔电源 → 按住背面按钮插 Micro-USB 并通电 → 松开按钮即可自动刷入并校验。随时可通过 **恢复固件 > 1.0 基站** 还原原厂固件。

### Doorman 接收器固件

> [!IMPORTANT]
> 必须**先刷接收器，再刷追踪器/手柄**，两端都刷好 Doorman 固件后才能配对连接。

1. 在安装器进入 **安装或更新固件 > Doorman > 接收器**，选择对应板型：
   - **Holyiot 21017**：通电状态下用附带磁铁靠近 USB 口附近进 DFU
   - **PCA10059**：按板载 RESET 键
   - **Pro Micro**：快按两次短接 RST 与 GND（若为 Nordic DFU 引导版本，请进「其他接收器」选 `Generic nRF52840 (Nordic DFU)`）
   - **Kuroshin**：拆壳短暂短接焊盘 1 和 5
2. 首次刷完后，日后有新版固件直接点主页 **更新接收器** 即可通过 USB 自动升级（无需再手动进 DFU）。

<div align="center">
<img src="images/installer-dongle-boards.png" alt="选择接收器板型" width="640">
</div>

### 追踪器与手柄无线固件

1. 在安装器进入 **安装或更新固件 > Doorman > 追踪器与手柄**。
2. 首次刷机选择 **有线**，用 USB 线接电脑勾选设备刷入（安装器会自动按硬件 ID 区分设备平台，不会刷错）。
3. 刷完后即可通过 SteamVR 配对菜单或 `apps/doorman-dongle-manager.exe` 配对到 Doorman 接收器；后续更新支持直接**无线 OTA 升级**。
4. 随时可通过 **恢复固件 > 追踪器与手柄**，自动从本机 SteamVR 目录读取原厂 `.fw` 无损恢复回 Watchman 原厂无线固件。

---

## 日常使用

安装完成后启动 SteamVR，首次运行会自动学习房间内各基站位置（约 1–2 分钟），学习完成后自动锁定，只要不挪动基站后续启动无需重复学习。

### openhouse-overlay 管理端
启动 SteamVR 后会自动在头显 Dashboard 中显示管理面板，也可以在桌面直接运行 `apps/openhouse-overlay.exe` 查看设备状态、电量、基站位姿、3D 房间地图、接收器与中继器状态、调整平滑参数、蓝牙开关基站或重置房间。详见 [docs/overlay.md](docs/overlay.md)。

<div align="center">
<img src="images/overlay-room-map.png" alt="3D 房间地图" width="720">
</div>

### 配置文件路径
- **Windows**：`%APPDATA%\lh\`
- **Linux**：`~/.config/lh/`

详见 [docs/configuration.md](docs/configuration.md)。

---

## 反馈问题
遇到追踪异常时，在 `openhouse-overlay` 左侧点 **保存最近 5 分钟**（或用 **录制数据 / 停止录制** 录一段过程），程序会自动把日志、房间配置与原始追踪数据打包到 `文档\openhouse reports` 目录，提交 Issue 时附上该压缩包即可。

---

## 更多文档

| 文档 | 内容 |
|---|---|
| [Doorman](docs/doorman.md) | 协议原理、配对、中继器、刷机、更新与恢复详解 |
| [openhouse-overlay](docs/overlay.md) | 管理界面各页面功能说明 |
| [Base stations](docs/basestations.md) | 蓝牙开关基站、lhbs 固件与 1.0/2.0 混用说明 |
| [Configuration](docs/configuration.md) | 配置文件、`settings.json`、设备角色与环境变量 |
| [Development](docs/development.md) | C++ 核心库、命令行工具、录制回放与源码编译指南 |

---

## 致谢与开源协议
- 核心驱动与固件上游项目：[YusufOzmen01/openhouse](https://github.com/YusufOzmen01/openhouse)
- 致谢 [libsurvive](https://github.com/collabora/libsurvive) 项目在 Watchman 协议、光脉冲解码与 2.0 基站研究方面的先驱工作。
- **隐私政策**：见 [PRIVACY.md](PRIVACY.md)
- **开源协议**：MIT License，见 [LICENSE](LICENSE)
- **免责声明**：本项目与 Valve Corporation 或 HTC Corporation 无任何隶属、背书或赞助关系。Valve、SteamVR、Lighthouse 为 Valve 商标；HTC、VIVE 为 HTC 商标。本仓库不包含任何 Valve 或 HTC 专有代码。
