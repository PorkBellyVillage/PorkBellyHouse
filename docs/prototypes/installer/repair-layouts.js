const repairLayouts = ['split', 'steps', 'sheet'];
const repairArt = '<img class="rp-art" src="icons/driver-c.svg" width="124" height="96" alt="">';
const repairStates = [
  ['请先退出 Steam', '以下两个进程正在使用 SteamVR。关闭后即可继续。', '关闭占用程序'],
  ['可以重新安装驱动', '占用程序已关闭，安装包已就绪。', '开始重新安装'],
  ['驱动已重新安装', '已完成 PorkBellyHouse v1.0.5 的模拟安装。', '返回首页']
];
const repairVersions = '<dl class="rp-versions"><div><dt>已安装版本</dt><dd>v1.0.5</dd></div><div><dt>安装包版本</dt><dd>v1.0.5</dd></div></dl>';
const stepSnapshots = ['blocked','closed','ready','complete'];
function repairSteps(state) {
  const copy = {
    blocked: ['关闭占用程序','以下两个进程正在使用 SteamVR，关闭后即可继续。','关闭占用程序'],
    closed: ['占用程序已关闭','steam.exe 和 steamwebhelper.exe 已退出，正在复查占用情况。',''],
    ready: ['可以开始安装','SteamVR 已解除占用，将重新安装 PorkBellyHouse v1.0.5。','开始重新安装'],
    complete: ['安装完成','PorkBellyHouse v1.0.5 已重新安装到 SteamVR。','返回首页']
  };
  const [title, note, action] = copy[state];
  const active = state === 'blocked' || state === 'closed' ? 2 : 3;
  const rows = [
    ['核对驱动版本','<span class="rp-version-line">已安装 <b>v1.0.5</b><i> / </i>安装包 <b>v1.0.5</b></span>'],
    ['关闭占用程序','进程检查通过，SteamVR 已解除占用。'],
    ['安装驱动',state==='blocked'?'退出 Steam 后可继续。':'等待进程检查完成。']
  ];
  const steps = rows.map(([name,summary],i) => {
    const n = i+1;
    const expanded = n === active;
    const checked = n < active || (expanded && (state === 'closed' || state === 'complete'));
    const marker = checked ? icon('check',14) : '';
    return `<li class="rp-step ${expanded?'current':''} ${checked?'done':''}" ${expanded && state!=='complete'?'aria-current="step"':''}>
      <span class="rp-node" aria-hidden="true">${marker}</span><section>
      ${expanded ? `<h2>${title}</h2><p>${note}</p>
        ${state==='blocked'?repairProcessList():''}
        ${action?`<button id="advance" class="primary">${action}${icon(state==='complete'?'back':'arrow',15)}</button>`:''}`
        : `<h2>${name}</h2>${i===0?summary:'<p>'+summary+'</p>'}`}
      </section></li>`;
  }).join('');
  return `<article class="rp rp-steps ${state==='blocked'?'':'rp-clear'}" data-state="${state}">
    <a class="back" href="${links('home')}">${icon('back',15)}返回首页</a>
    <div class="rp-heading">${repairArt}<div><h1>重新安装驱动</h1><p>PorkBellyHouse · SteamVR</p></div></div>
    <ol aria-label="重新安装驱动步骤">${steps}</ol></article>`;
}
function repairProcessList() {
  if (stage > 0) return '';
  return `<ul class="rp-processes" aria-label="占用进程">${['steam.exe','steamwebhelper.exe'].map(name=>`<li><svg width="17" height="17" aria-hidden="true" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.25"><rect x="2" y="3" width="16" height="14" rx="2"/><path d="M2 7h16m-12 3 2 2-2 2m4 0h4"/></svg><code>${name}</code></li>`).join('')}</ul>`;
}
function repairDesign(layout) {
  const [title,note,action] = repairStates[stage];
  const back = `<a class="back" href="${links('home')}">${icon('back',15)}返回首页</a>`;
  const button = `<button id="advance" class="primary">${action}${icon('arrow',14)}</button>`;
  const stateMark = icon(stage ? 'check' : 'alert',22);
  const stateTitle = `<div class="rp-state-title">${stateMark}<h2>${title}</h2></div>`;
  const processes = repairProcessList();
  let body;
  if (layout === 'split') {
    body = `<div class="rp-split"><section class="rp-identity">
      <div class="rp-drawing">${repairArt}</div><div class="rp-identity-text"><h1>重新安装驱动</h1><p>PorkBellyHouse · SteamVR</p>${repairVersions}</div>
      </section><section class="rp-task">${stateTitle}<p>${note}</p>${processes}<div class="rp-task-action">${button}</div></section></div>`;
  } else {
    body = `<div class="rp-heading"><h1>重新安装驱动</h1></div><section class="rp-sheet">
      <div class="rp-package">${repairArt}<div class="rp-package-name"><h2>PorkBellyHouse</h2><p>SteamVR 驱动</p></div>${repairVersions}</div>
      <div class="rp-review-row"><h3>安装位置</h3><div class="rp-location">${icon('folder',18)}<code>${path}</code></div></div>
      <div class="rp-review-row"><h3>进程检查</h3><div>${stateTitle}<p>${note}</p>${processes}</div></div>
      <div class="rp-command"><span>${stage === 0?'等待解除占用':stage === 1?'准备就绪':'安装完成'}</span>${button}</div></section>`;
  }
  return `<article class="rp rp-${layout} ${stage?'rp-clear':''}">${back}${body}</article>`;
}
