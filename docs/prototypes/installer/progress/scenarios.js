window.RepairScenarios = (() => {
// Each state owns its evidence and available transitions. Percentages are explicit mock samples.
const stages = ['核对驱动版本', '关闭占用程序', '安装驱动', '安装完成'];
const cases = [];
function group(stage, rows) {
  for (const [id, kind, title, status, description, evidence, action, alternate] of rows) {
    cases.push({ id, stage, kind, title, status, description, evidence, action, alternate });
  }
}
const checkAgain = ['重新检查', 'detect'];
const nextCheck = ['检查占用程序', 'scan'];
const tryAgain = ['重新检查安装环境', 'detect'];
const cancel = ['取消安装', 'cancelled'];
group(0, [
  ['idle','ready','准备检测驱动版本','等待检测','开始后将读取本机驱动，核对目标版本。',['目标组件','SteamVR Lighthouse','安装包版本','v1.0.5'],['开始检测','detect'],cancel],
  ['detect','busy','正在检测驱动版本','正在检测','读取 SteamVR 目录，核对已安装驱动与安装包的版本。',['目标组件','SteamVR Lighthouse','目标版本','v1.0.5'],['查看检测结果','matched'],cancel],
  ['matched','ready','驱动版本已核对','版本一致','当前驱动与安装包版本一致，可以重新安装。',['已安装','v1.0.5','目标版本','v1.0.5'],nextCheck,cancel],
  ['absent','ready','尚未安装驱动','可首次安装','检测到 SteamVR 原厂驱动，可以首次安装 PorkBellyHouse。',['当前驱动','SteamVR Lighthouse','目标版本','v1.0.5'],nextCheck,cancel],
  ['older','ready','可更新驱动','发现更新','安装包版本高于已安装版本。',['已安装','v1.0.4','目标版本','v1.0.5'],nextCheck,cancel],
  ['newer','attention','已安装版本较新','等待确认','继续将以安装包中的版本覆盖当前版本。',['已安装','v1.0.6','目标版本','v1.0.5'],['仍使用此安装包','scan'],cancel],
  ['replaced','attention','驱动已被 SteamVR 替换','可修复','检测到先前的安装记录，当前加载的是 SteamVR 原厂驱动。',['当前驱动','SteamVR Lighthouse','操作','恢复 PorkBellyHouse 驱动'],nextCheck,cancel],
  ['unranked','attention','无法比较两个构建的先后','等待选择','已读到构建标识，但无法确认版本顺序。可以重新检测，或确认使用当前安装包。',['本机驱动','开发构建','安装包','v1.0.5'],['使用此安装包','scan'],checkAgain],
  ['version-error','error','无法读取驱动版本','检测失败','读取版本信息失败。请检查文件是否可访问，再重新检测。',['失败位置','版本检测','目标文件','driver_lighthouse.dll'],checkAgain],
  ['no-steamvr','error','未找到 SteamVR','目录缺失','确认 SteamVR 已安装，再选择它的安装目录。',['检查项','SteamVR 安装目录','结果','未找到有效路径'],['模拟选定目录后复查','detect']],
  ['no-target','error','未找到 Lighthouse 驱动','驱动缺失','目录中缺少原厂驱动，请核对路径或在 Steam 中验证 SteamVR 文件。',['检查项','Lighthouse 驱动','目标文件','driver_lighthouse.dll'],checkAgain],
  ['package','error','安装包缺少驱动','安装包不完整','请完整解压安装包，再重新检查。',['检查项','安装源','缺少文件','driver_lighthouse.dll'],checkAgain],
]);
group(1, [
  ['scan','busy','正在检查占用程序','检查占用','查找正在使用驱动文件的 Steam 和 SteamVR 进程。',['检查范围','Steam / SteamVR','目标文件','driver_lighthouse.dll'],['查看检查结果','blocked'],cancel],
  ['blocked','wait','关闭占用程序','等待操作','请关闭以下程序再继续。',['占用程序','steam.exe','占用程序','steamwebhelper.exe'],['关闭占用程序','closing'],cancel],
  ['closing','busy','正在关闭占用程序','正在关闭','已请求程序退出，等待进程释放驱动文件。',['已退出','steam.exe','等待退出','steamwebhelper.exe'],['查看关闭结果','closed']],
  ['closed','ready','占用程序已关闭','等待复查','两个进程已退出，可重新检查占用。',['已退出','steam.exe','已退出','steamwebhelper.exe'],['重新检查','recheck'],cancel],
  ['recheck','busy','正在复查安装环境','正在复查','重新检查进程占用，并确认目标目录可以写入。',['检查项','进程与文件占用','目标目录','SteamVR'],['查看复查结果','ready'],cancel],
  ['still-busy','attention','程序仍在占用驱动','等待释放','请退出仍在运行的程序，然后复查。',['占用程序','vrserver.exe','检查项','进程仍在运行'],['重新检查','recheck'],cancel],
  ['close-failed','error','无法关闭占用程序','关闭失败','关闭请求未成功。请手动退出程序后重试。',['目标进程','steam.exe','系统返回','拒绝访问'],['重新检查','recheck'],cancel],
  ['no-access','error','SteamVR 目录不可写','权限不足','请检查目标目录的写入权限，然后重新检查。',['目标目录','SteamVR / drivers','结果','写入访问被拒绝'],['重新检查','recheck'],cancel],
]);
group(2, [
  ['ready','ready','可以开始安装','准备就绪','环境已就绪，可以开始安装。',['进程占用','已释放','目录检查','SteamVR 目录可以写入。'],['开始安装','confirm'],cancel],
  ['confirm','wait','确认重新安装驱动','等待确认','确认后，将把安装包中的 PorkBellyHouse 驱动写入 SteamVR。',['目标组件','SteamVR Lighthouse','安装版本','v1.0.5'],['确认安装','backup'],['取消确认','ready']],
  ['backup','busy','正在检查原厂备份','准备备份','检查已有备份；首次安装时会先保存原厂驱动。',['备份对象','SteamVR 原厂驱动','目标文件','driver_lighthouse.dll.stock'],['预览写入','writing']],
  ['writing','progress','正在写入驱动','正在写入','按已写入的数据量显示当前进度。',['目标文件','driver_lighthouse.dll','安装版本','v1.0.5'],['预览读回校验','verify']],
  ['writing-busy','busy','正在复制驱动文件','正在写入','此操作只报告执行状态，完成后进入读回校验。',['目标文件','driver_lighthouse.dll','安装版本','v1.0.5'],['预览读回校验','verify']],
  ['verify','busy','正在读回并校验驱动','正在校验','写入已结束，正在核对目标文件与安装包内容。',['写入','已完成','校验对象','已安装驱动与安装包'],['查看安装结果','success']],
  ['no-backup','error','缺少原厂驱动备份','备份缺失','检测到已有安装，却找不到原厂备份。请先在 Steam 中验证 SteamVR 文件。',['备份文件','driver_lighthouse.dll.stock','安装写入','尚未开始'],tryAgain],
  ['backup-error','error','无法保存原厂备份','备份失败','备份未成功，请检查目标目录的空间及权限。',['失败阶段','备份原厂驱动','安装写入','尚未开始'],tryAgain],
  ['locked','error','写入时文件被占用','写入受阻','驱动文件被重新打开。退出对应程序后，请重新检查。',['目标文件','driver_lighthouse.dll','系统返回','共享冲突'],['重新检查占用','recheck']],
  ['disk-full','error','磁盘空间不足','写入失败','请释放目标磁盘空间，并重新检查安装环境。',['目标磁盘','SteamVR 所在磁盘','系统返回','可用空间不足'],tryAgain],
  ['write-error','error','驱动写入失败','写入失败','复制目标文件失败。重新检测当前安装状态后再决定是否重试。',['失败阶段','复制驱动文件','目标文件','driver_lighthouse.dll'],tryAgain],
  ['readback-error','error','无法读回已写入文件','读回失败','目标文件无法读取，当前安装结果尚未确认。',['写入','已结束','读回','未能打开目标文件'],['重试校验','verify'],tryAgain],
  ['mismatch','error','驱动校验不一致','校验失败','已安装文件与安装包内容不一致，请关闭 Steam 与 SteamVR 后重试。',['目标版本','v1.0.5','内容校验','与安装包不一致'],tryAgain],
  ['config-error','error','安装配置写入失败','配置失败','驱动文件已复制，但配置未能写入。请检查目录权限后重新检测。',['驱动文件','已复制','失败阶段','登记组件配置'],tryAgain],
  ['interrupted','attention','安装意外中断','需要复查','上一次安装未正常结束。请检测本机驱动，再决定是否继续。',['中断位置','写入过程中','目标驱动','状态待确认'],tryAgain],
  ['unknown','error','安装遇到未识别错误','安装失败','请保留错误信息并重新检测当前驱动。',['失败阶段','安装驱动','错误信息','未分类的系统错误'],tryAgain],
]);
group(3, [
  ['success','success','安装完成','安装完成','已读回 PorkBellyHouse v1.0.5，可以重新启动 SteamVR。',['当前驱动','PorkBellyHouse v1.0.5','文件校验','与安装包一致'],['重新演示','detect']],
  ['tools-warning','warning','安装完成，工具未更新','完成，有提示','驱动已通过校验。部分配套工具可能正在运行，可关闭后再次安装。',['驱动校验','通过','配套工具','接收器管理器未更新'],['重新演示','detect']],
  ['shortcut-warning','warning','安装完成，快捷方式未添加','完成，有提示','驱动已安装，可从安装目录打开工具。',['驱动校验','通过','菜单快捷方式','创建失败'],['重新演示','detect']],
  ['link-warning','warning','安装完成，更新入口未注册','完成，有提示','驱动已安装。可从工作台进入设备固件页进行更新。',['驱动校验','通过','SteamVR 更新入口','注册失败'],['重新演示','detect']],
]);
// Cancellation happens before writing. The active marker stays at the point of cancellation.
cases.push({id:'cancelled',stage:2,kind:'cancelled',title:'安装已取消',status:'已取消',
  description:'本次模拟安装已结束，驱动写入尚未开始。',evidence:['驱动写入','尚未开始','原有安装','保留'],
  action:['重新开始','detect']});

return {stages,cases};
})();
