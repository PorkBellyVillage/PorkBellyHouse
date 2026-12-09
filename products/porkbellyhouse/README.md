# PorkBellyHouse 桌面工作台

Windows 工作台默认连接本机 Doorman 接收器。右上角接收器菜单可以在「真实设备」与「模拟数据」之间切换。模拟器中的配对和重装只作用于演示会话。主题、语言、动效与槽位偏好由两种数据源共用。

## 运行

完整解压便携包后，Windows 打开顶层的 `PorkBellyHouse.exe`，Linux 运行顶层的 `PorkBellyHouse`。工作台、原生适配器和离线驱动位于 `versions/<版本>/`。在「设置 → 工作台更新」查看产品版本和检查更新。需要在线升级时，请把便携包放在当前用户可写的固定目录。移动目录后，从新位置修复驱动即可刷新系统入口。

总览支持同时展开多只接收器，驱动遥测状态显示在右下角。在接收器标题行选择「配对设备」可指定空槽，设备详情可取消配对。「安装与维护 → 安装或更新驱动」根据当前版本提供安装、更新或重装。「卸载驱动」检查原版备份，确认后恢复 SteamVR 的 Lighthouse 驱动并读回校验。

维护首页和左栏提供相同的六个入口。「安装或更新固件」和「恢复固件」可直接选择已识别的设备，也可按设备类型查看连接方法并检测。「接收器更新队列」汇总逐台与批量任务。「设备转换器」通过 USB 读取追踪器或控制器的当前角色，确认后备份配置、转换并核验。


「追踪与空间 → 房间地图」显示已定位的基站和有效追踪设备。拖动旋转，滚轮或加减按钮缩放，点击标记查看三轴坐标。「重置视角」让当前设备重新入镜。「俯视图」可切换到水平面视图。切换至模拟数据可直接体验设备移动。

从源码构建时，在本目录使用带 CMake 和 Rust 的开发者终端执行以下命令。CMake 可通过工具链找到 hidapi、nlohmann-json 和 zlib；也可传 `-DPBH_DEPS=<绝对路径>`，指定含 `hidapi`（0.15.0）、`json`（3.11.3）和 `zlib`（1.3.1）源码的目录。该目录中若还有 `googletest`（1.16.0），CTest 会一并构建上游设备测试。

```powershell
cmake -S adapters/native -B target/native-release -DCMAKE_BUILD_TYPE=Release
cmake --build target/native-release --config Release
ctest --test-dir target/native-release -C Release --output-on-failure
cmake --install target/native-release --config Release --prefix target/release
cargo build --release --locked -p porkbellyhouse --bins
cargo run --release --locked -p porkbellyhouse
```

仅运行模拟器时可以直接执行 `cargo run --release --locked -p porkbellyhouse -- --demo`。历史版本回归使用 `python adapters/native/check_upstream.py --deps <依赖源码目录>`。脚本在 `target/upstream-compat` 中分别编译两版历史源码，使用当前工作台的同一版本快照契约。

源码运行时也可将匹配版本的完整安装包放在 `pbh-reader.exe` 旁的 `payload/`。工作台还可使用原安装器留在本机的同版本离线缓存。

## 生成统一发行包

在本目录运行以下命令。`--payload` 指向已解压、含驱动和全部工具的原生发行目录，`--reader` 指向本平台编译的原生适配器。Python 需要 3.12 或以上。

```powershell
python packaging/package.py --platform windows-x64 --binaries target/release --reader target/release/pbh-reader.exe --payload target/input/openhouse-windows-x64 --output target/release-assets
python packaging/verify.py target/release-assets/PorkBellyHouse-windows-x64.zip
```

Linux 使用 `--platform linux-x64`，生成的便携包扩展名为 `.tar.gz`。两平台都额外生成供应用内升级的 `-update.tar.gz`。发行清单记录工作台与原生代码的来源、驱动版本及文件摘要。[CI 构建与验证](../../.github/workflows/workbench-package.yml) · [第 6 项评审与发布说明](../../docs/desktop-stage-6-review.md)

## 模拟场景试用路径

- 在总览分别展开 A 和 B 的槽位，比较两台设备的状态。在「槽位与配对」中进入任一已配对设备详情，使用返回按钮或 Esc 回到原列表。右上角接收器菜单可切换连接组合和单只读取失败。
- 点右上角「主题」选择六套配色，或关闭界面动效。窗口保留当前展开项和页面，重新打开应用会恢复配色与动效偏好。
- 在接收器标题行点「配对设备」，可模拟设备响应或停止配对。结果提示显示 5 秒。安装与维护分组可进入维护首页，选择「重新安装驱动」，依次关闭占用、重新检查、开始安装，在确认弹窗中取消或继续。确认后可以观察写入百分比和读回校验，切换页面后仍可返回查看结果。

## 设置与语言

从侧栏底部进入「设置」，窄窗口先打开左上角导航。语言菜单支持简体中文和 English。切换立即生效，正在配对的接收器、目标槽位和倒计时继续沿用当前会话。概览与槽位页默认收起全部记录，槽位页默认显示空槽。槽位列表的三个开关分别控制每只接收器首个已配对槽位的展开，以及槽位页和总览是否显示空槽。

工作台使用 Slint 的 `@tr` 和 gettext。共享页面和控件直接绑定消息，接收器模型提供槽号、身份和读数。构建时从已有的 `resources/locales/zh-Hans` 读取工作台实际使用的词条。原版功能以其英文原文为消息键，中文沿用仓库已校订的译文。工作台新增内容使用 `@tr("workbench" => "已定稿中文")`。对应英文统一存放在 `i18n/en/LC_MESSAGES/porkbellyhouse.po`。主题名称也通过同一词库切换，主题标识与用户选择独立于语言。

语言注册在 `desktop/src/language.rs`。需要补充工作台专属译文时，在 `i18n/<语言代码>/LC_MESSAGES/porkbellyhouse.po` 中按相同上下文添加条目。构建脚本检查已校订中文、工作台英文覆盖和格式参数，再将语言资源编入可执行文件。Windows 偏好使用原有的 `%APPDATA%/PorkBellyHouse/appearance.json`，旧配置会保留主题与动效并补上新增设置的默认值。

## 进度页面

[任务进度组件](ui/task-progress.slint) 导出 `TaskProgress` 和带图标、名称、副标题的 `TaskIdentity`。页面传入 `kind`、本地化的 `caption` 以及可选的 `percent`（0–100）。进度未知时省略百分比，将 `active` 绑定到页面是否可见。组件从工作台统一读取主题、动效和系统减少动态效果偏好。重装流程的模拟数据由 [Rust 模拟任务](desktop/src/repair_demo.rs) 提供。

## 验证与工程位置

`cargo test --workspace --locked` 覆盖双机同号槽位、热插拔、读取权限、模拟配对和偏好持久化。原生交互测试通过 Slint 的软件窗口注入鼠标与键盘输入，并检查渲染帧、弹窗及焦点归还。Windows 是本次验证平台。

[接收器状态模型](core/src/lib.rs) · [模拟数据源](desktop/src/demo.rs) · [窗口与页面](ui/workbench.slint) · [公共控件与动效](ui/design.slint) · [主题目录](ui/themes.json) · [完整实施顺序](../../docs/desktop-integration-plan.md)

Windows 真机读数、历史版本兼容结果和性能复测方法见[第 2 项验收记录](../../docs/desktop-stage-2-review.md)。首批写操作的验证范围见[第 3 项验收记录](../../docs/desktop-stage-3-review.md)。射频、信道、时序、中继器以及概览图表的试用入口和验证范围见[第 4 项验收记录](../../docs/desktop-stage-4-review.md)。第 5 项的 12 个工作台页面、固件作业交接、原工具与实物验证范围见[固件、空间和工具评审记录](../../docs/desktop-stage-5-review.md)。同目录的 `pbh-tool-host.exe` 管理采集与无头会话子进程，`pbh-firmware-link.exe` 把 SteamVR 的固件更新链接转到工作台。原工具位于 `payload/apps/`，从源码试用这些功能需要一份包含这些程序的完整 `payload/`。

协议入口见[原生会话](adapters/native/session.cpp)，快照到页面的映射见[真机数据源](desktop/src/live.rs)。
