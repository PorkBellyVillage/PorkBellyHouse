const actions = [
  ['repair', '重新安装驱动', '重新安装 PorkBellyHouse v1.0.5'],
  ['remove', '卸载驱动', '恢复 SteamVR 的 Lighthouse 驱动'],
  ['tools', '工具', '接收器管理器与设备转换器'],
  ['chip', '安装或更新固件', '适用于基站、接收器、追踪器和控制器'],
  ['restore', '恢复固件', '将设备恢复为原厂固件'],
  ['usb', '更新接收器', '接收器固件已是最新版本']
];
const shapes = {
  repair: '<path d="M4 11a8 8 0 1 1 1 6M4 4v7h7"/>',
  remove: '<path d="M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13M10 10v7m4-7v7"/>',
  tools: '<path d="m14 7 3 3 4-4a6 6 0 0 1-8 8l-6 6a2 2 0 0 1-3-3l6-6a6 6 0 0 1 8-8z"/>',
  chip: '<rect x="6" y="6" width="12" height="12" rx="2"/><rect x="9" y="9" width="6" height="6" rx="1"/><path d="M9 3v3m6-3v3M9 18v3m6-3v3M3 9h3m-3 6h3m12-6h3m-3 6h3"/>',
  restore: '<path d="M3 10a9 9 0 1 1 1 7M3 4v6h6m3-3v5l4 2"/>',
  usb: '<rect x="7" y="9" width="10" height="12" rx="3"/><path d="M9 9V3h6v6m-3 4v3"/>',
  arrow: '<path d="m9 6 6 6-6 6"/>', back: '<path d="m14 6-6 6 6 6"/>',
  folder: '<path d="M3 7V5h7l2 2h9v12H3z"/>', alert: '<path d="m12 3 10 17H2zM12 9v4m0 2v1"/>',
  check: '<path d="m4 12 5 5L20 6"/>', grid: '<rect x="3" y="3" width="7" height="7" rx="1"/><rect x="14" y="3" width="7" height="7" rx="1"/><rect x="3" y="14" width="7" height="7" rx="1"/><rect x="14" y="14" width="7" height="7" rx="1"/>',
  down: '<path d="m6 9 6 6 6-6"/>'
};
const icon = (name, size = 20) => `<svg aria-hidden="true" width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round">${shapes[name]}</svg>`;
const brand = `<div class="brand"><span class="brand-mark"><svg aria-hidden="true" width="35" height="35" viewBox="0 0 40 40" fill="none" stroke-width="2.4" stroke-linecap="round"><path d="M20 23V5" stroke="#70bd96"/><path d="m20 23-15 9" stroke="#60a6dc"/><path d="m20 23 15 9" stroke="#e78b70"/><circle cx="20" cy="23" r="2.4" fill="currentColor" stroke="none"/></svg><img src="pig.svg" alt=""></span><b>PorkBellyHouse</b></div>`;
const settings = `<div class="settings"><span>简体中文 ${icon('down',13)}</span><span>自动 (150%) ${icon('down',13)}</span></div>`;
const path = 'D:\\Steam\\steamapps\\common\\SteamVR';
const installed = '<span class="installed"><i></i>已安装 v1.0.5</span>';
const links = (page) => '#' + theme + '/' + page;
const foot = () => `<footer>${installed}<span class="path">${icon('folder',16)}<span>SteamVR</span> <code>${path}</code></span><span class="folder-link">更改文件夹</span></footer>`;
const header = () => `<header class="app-head">${brand}<span class="app-name">安装程序 <small>v1.0.5</small></span>${settings}</header>`;
function card(index) {
  const [id, title, desc] = actions[index];
  const tag = index === 0 ? 'a' : 'div';
  return `<${tag} ${index === 0 ? 'href="'+links('repair')+'"' : ''} class="card ${id}"><span class="glyph">${icon(id,24)}</span><div class="card-copy"><h3>${title}</h3><p>${desc}</p></div><span class="arr">${icon('arrow',15)}</span></${tag}>`;
}
function orbitHome() {
  return `<div class="intro orbital"><div><h1>你想做什么？</h1><p>管理 SteamVR 驱动、设备固件与接收器。</p></div><div class="orbits" aria-hidden="true"><i></i><i></i><i></i></div></div><div class="tiles">${actions.map((_, i) => card(i)).join('')}</div>`;
}
function sageRail() {
  return `<aside>${brand}<div class="rail-sub">安装程序 <small>v1.0.5</small></div><nav aria-label="安装器导航"><a href="${links('home')}" ${page==='home'?'aria-current="page"':''}>${icon('grid')}操作总览</a><a href="${links('repair')}" ${page==='repair'?'aria-current="page"':''}>${icon('repair')}重新安装驱动</a></nav><div class="rail-settings"><small>显示设置</small>${settings}</div></aside>`;
}
function sageHome() {
  const group = (title, ids) => `<section class="group"><h2>${title}</h2>${ids.map(card).join('')}</section>`;
  return `<div class="intro"><h1>操作总览</h1><p>管理此电脑上的驱动与连接设备。</p></div><div class="groups">${group('驱动管理',[0,1])}${group('设备与固件',[3,4,5,2])}</div>`;
}
// A static line drawing echoes the three axes in the PorkBellyHouse mark.
const axes = `<svg class="axes" aria-hidden="true" viewBox="0 0 240 145" fill="none"><g stroke="currentColor" stroke-width="1.4" stroke-linejoin="round"><path d="m120 13 62 35v56l-62 35-62-35V48zM58 48l62 35 62-35m-62 35v56"/><path opacity=".5" d="m120 30 46 26v38l-46 26-46-26V56zM74 56l46 26 46-26"/><path stroke-dasharray="3 5" opacity=".65" d="M120 1v81L30 134m90-52 90 52"/></g><g fill="currentColor"><circle cx="120" cy="82" r="3"/><circle cx="58" cy="48" r="2"/><circle cx="182" cy="48" r="2"/></g></svg>`;
function emberHome() {
  return `<div class="intro"><h1>安装与维护</h1><p>SteamVR 驱动及硬件管理</p></div><div class="split"><section class="feature">${axes}<div class="feature-body"><h2>驱动管理</h2><p>当前已安装 PorkBellyHouse v1.0.5</p><a class="primary" href="${links('repair')}">${icon('repair',17)}重新安装驱动</a><div class="secondary-action">${icon('remove',16)}卸载驱动</div></div></section><section class="device-list"><h2>固件与工具</h2>${[3,4,5,2].map(card).join('')}</section></div>`;
}
function details() {
  const versions = `<div class="versions"><div><small>当前版本</small><b>PorkBellyHouse v1.0.5</b></div><div><small>安装包版本</small><b>PorkBellyHouse v1.0.5</b></div></div>`;
  const states = [
    ['请先关闭占用程序','以下进程正在使用 SteamVR，关闭后可继续。','关闭占用程序'],
    ['可以开始安装','已完成进程检查，安装包已就绪。','开始重新安装'],
    ['重新安装完成','示例流程已完成。','返回首页']
  ];
  const [title, note, button] = states[stage];
  return `<a class="back" href="${links('home')}">${icon('back',15)}返回首页</a><div class="intro"><h1>重新安装驱动</h1><p>将安装包中的 PorkBellyHouse 驱动重新安装到 SteamVR。</p></div><div class="detail-grid">${versions}<section class="notice ${stage ? 'ready' : ''}"><div class="notice-title">${icon(stage?'check':'alert',22)}<h2>${title}</h2></div><p>${note}</p>${stage===0?'<div class="process"><code>steam.exe</code><code>steamwebhelper.exe</code></div>':''}<button class="primary" id="advance">${button}</button></section></div>`;
}
let theme, page, stage = 0;
let recheckTimer, simulateRecheck = false;
function render() {
  clearTimeout(recheckTimer);
  const [t, p, variant, snapshot] = location.hash.slice(1).split('/');
  theme = ['atlas','duo','rack','sage','ember'].includes(t) ? t : 'rack';
  page = p === 'repair' ? 'repair' : 'home';
  document.querySelector('#icon-review').hidden = theme !== 'rack' || page !== 'home';
  const repairPreview = theme === 'rack' && page === 'repair';
  const layout = repairLayouts.includes(variant) ? variant : 'steps';
  const timeline = repairPreview && layout === 'steps';
  const state = stepSnapshots.includes(snapshot) ? snapshot : 'blocked';
  document.querySelector('#step-review').hidden = !timeline;
  document.querySelectorAll('#step-review [data-state]').forEach(link => {
    link.setAttribute('aria-current', String(link.dataset.state === state));
  });
  document.querySelector('#repair-review').hidden = !repairPreview;
  document.querySelectorAll('#repair-review [data-layout]').forEach(link => {
    link.setAttribute('aria-current', String(link.dataset.layout === layout));
  });
  document.querySelectorAll('.review a').forEach(a => {
    const selected = a.dataset.style === theme || a.dataset.page === page;
    a.setAttribute('aria-current', selected ? 'true' : 'false');
    a.href = '#' + (a.dataset.style || theme) + '/' + (a.dataset.page || page);
  });
  const app = document.querySelector('#app');
  const midnight = ['atlas','duo','rack'].includes(theme);
  app.className = midnight ? 'orbit midnight ' + theme : theme;
  const content = page === 'repair'
    ? (timeline ? repairSteps(state) : repairPreview ? repairDesign(layout) : details())
    : midnight ? midnightHome(theme) : ({sage:sageHome,ember:emberHome}[theme])();
  app.innerHTML = `<div class="window ${page}">${theme === 'sage' ? sageRail() : header()}<div class="content">${content}</div>${foot()}</div>`;
  const advance = document.querySelector('#advance');
  if(theme==='rack'&&page==='home'&&variant==='update-dongles'){
    const entry=app.querySelector('.action-usb');
    if(entry){entry.tabIndex=-1;entry.focus();entry.scrollIntoView({block:'nearest'});}
  }
  if (timeline) {
    const next = stepSnapshots[stepSnapshots.indexOf(state)+1];
    if (advance) advance.onclick = () => {
      simulateRecheck = state === 'blocked';
      location.hash = next ? '#rack/repair/steps/'+next : links('home');
    };
    if (state === 'closed' && simulateRecheck) {
      recheckTimer = setTimeout(() => { location.hash = '#rack/repair/steps/ready'; }, 1400);
    }
    simulateRecheck = false;
    return;
  }
  simulateRecheck = false;
  if (advance) advance.onclick = () => {
    if (stage === 2) location.hash = links('home');
    else { stage++; render(); document.querySelector('#advance').focus(); }
  };
}
window.addEventListener('hashchange', () => { stage = 0; render(); });
document.querySelector('#study').addEventListener('change', event => {
  selectedStudy = event.target.value;
  render();
});
render();
