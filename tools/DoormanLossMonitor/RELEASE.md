# 日志记录器 Windows x64 构建与发布

在 Windows x64、Python 3.12、Git 环境下从本仓库根目录执行。以下命令不会自动推送或发布。

## 准备依赖

使用 MSYS2 的 mingw-w64-ucrt-x86_64-hidapi 0.15.0-2 (UCRT64)。只复制该包 ucrt64/bin/libhidapi-0.dll。代码会在构建前后分别检查该文件的 SHA256。升级时需复核官方包及其来源并同步修改 package_release.py 的 HID_SHA256。也可复用同一构建产物，不必覆盖已有文件。

- 官方包 https://repo.msys2.org/mingw/ucrt64/mingw-w64-ucrt-x86_64-hidapi-0.15.0-2-any.pkg.tar.zst
- 包 SHA256 为 a514e6bfdc5b9b76798d6892905ae68d462a63e90ecb6b23c73510dbf10f028d
- DLL SHA256 为 e86e78a58b2711ac476826e6e0846a1ad80313fcad30c3c4b00b2b4ca92c28ae

```powershell
New-Item -ItemType Directory -Force build | Out-Null
# 按本机安装位置调整路径
if (!(Test-Path build/libhidapi-0.dll)) {
    Copy-Item D:/msys64/ucrt64/bin/libhidapi-0.dll build/libhidapi-0.dll
}
Set-Location tools/DoormanLossMonitor
py -3.12 -m venv build/env312
$py = ".\build\env312\Scripts\python.exe"
& $py -m pip install -r requirements-build.txt
& $py -m pip check
& $py -B -m unittest discover -s tests -v
```

## 本地测试

单文件版只需分享 `日志记录器.exe`。它将界面、Python 运行库及 HID 依赖打入 EXE，启动时在系统临时目录展开。Windows 仍需有 WebView2 运行时。设置与历史数据沿用原有用户目录。校验文件保存在 single 文件夹外。

```powershell
& $py package_release.py --unsigned --onefile
Get-FileHash dist/preview/single/日志记录器.exe -Algorithm SHA256
```

GitHub Release 的附件名沿用 `PorkBelly-LogRecorder.zip`。从 single 目录打包时只放入 `日志记录器.exe`。上传前解压核对 EXE 的 SHA256，并在附件说明中标明是否签名。

目录版仍可通过以下命令构建。

```powershell
& $py package_release.py --unsigned
Get-FileHash dist/preview/PorkBelly-LogRecorder-unsigned.zip -Algorithm SHA256
```

完整解压 ZIP 后保留同级 _internal 文件夹，运行日志记录器.exe。其 FileVersion 取自 PorkBellyHouse 桌面版 Cargo.toml 并补第四位。产品名和仓库名称取自 packaging/product.json。资源信息不证明发布者身份。

## 证书签名发布

使用已安装 Windows SDK SignTool 的开发者命令行。先提交构建输入并在当前用户的个人证书存储中配置项目授权的代码签名证书。设置 PBH_CERT_THUMBPRINT（证书指纹）和 PBH_TIMESTAMP_URL（受信任的 RFC 3161 时间戳服务 URL）。不要将私钥或密码放入仓库。

```powershell
& $py package_release.py --sign-thumbprint $env:PBH_CERT_THUMBPRINT --timestamp-url $env:PBH_TIMESTAMP_URL
```

签名单文件版在这条命令末尾加 `--onefile`，输出到 `dist/signed/single/日志记录器.exe`。

签名模式验证 EXE 的证书链、签名者指纹和时间戳。任何步骤失败都会停止，不会自动降级成未签名构建。发布前检查命令退出码，避免误用上次构建的输出。只有主 EXE 使用项目签名，依赖保持其原始文件。与主程序原有 SignPath 工作流独立。

## 核查成品

每次在新目录构建，正式输出位于 dist/signed，测试输出位于 dist/preview。单文件模式生成 single/日志记录器.exe、single.BUILD.json 和 single.sha256。目录模式生成 ZIP、BUILD.json 和 SHA256SUMS.txt。清单包含基础 Git 提交、输入文件修改状态、源文件哈希、打包依赖、签名情况和成品哈希。校验值只能检验文件一致性。

实际告警的复判对象是命中检测的原始样本。发布方可在获准后通过 https://www.microsoft.com/en-us/wdsi/filesubmission 提交核查。新签名和校验记录不能代替复判。
