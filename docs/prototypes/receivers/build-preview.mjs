// Build the offline browser review from the same mock measurements as the Slint window.
import { readFile, readdir, writeFile } from 'node:fs/promises';
import slotViews from './slot-views.js';
import { renderWorkspacePages } from './workspace-pages.mjs';
import { desktopNav, desktopPages } from './desktop-shell.mjs';
import { pageHeader } from './page-header.mjs';
const here = name => new URL(name, import.meta.url);
const boardRoot = here('../../../doorman/boards/');
const boardNames = (await readdir(boardRoot)).filter(name => name.endsWith('.json')).sort();
const firmwareBoards = await Promise.all(boardNames.map(async file => {
  const {id, display, softdevice = false, bootloader, kind} = JSON.parse(await readFile(new URL(file, boardRoot), 'utf8'));
  return {id, display, softdevice, bootloader, indexRadio:kind==='index_radio', name:file.slice(0,-5)};
}));
const versions = await readFile(here('../../../doorman/common/doorman_versions.h'), 'utf8');
const packagedVersion = Number(versions.match(/^#define\s+DONGLE_FW_VERSION\s+(0x[\da-f]+)/im)[1]);
const fixture = await readFile(here('data.slint'), 'utf8');
const sidebar = await readFile(here('sidebar.slint'), 'utf8');
const literal = fixture.match(/receivers:\s*(\[[\s\S]+\]);/)[1];
const receivers = JSON.parse(literal
  .replace(/@image-url\(("[^"]+")\)/g, '$1')
  .replace(/([{,]\s*)([\w-]+)(\s*:)/g, '$1"$2"$3')
  .replace(/,\s*([}\]])/g, '$1'));
const icons = new Map([...sidebar.matchAll(/property <string> (\w+): "([^"]+)";/g)].map(m => [m[1], m[2]]));
const escape = value => String(value).replaceAll('&','&amp;').replaceAll('<','&lt;').replaceAll('>','&gt;').replaceAll('"','&quot;');

function icon(name) {
  return `<svg viewBox="0 0 24 24" aria-hidden="true"><path d="${icons.get(name)}"/></svg>`;
}
function menuItem(name, title, href = '#' + name) {
  return `<a class="nav-item" href="${href}" ${name === 'overview' ? 'aria-current="page"' : ''}>${icon(name)}${escape(title)}</a>`;
}
function metric(label, value, unit='', tone='') {
  return `<div><dt>${label}</dt><dd class="${tone}">${value} <small>${unit}</small></dd></div>`;
}
const { slotMap, slotList, lossChart, receiverModel } = slotViews;
function slots(d, scope = 'overview') { return slotList(receiverModel(d),scope); }
function deviceHead(d, scope, controls = '') {
  return `<header class="receiver-head"><img alt="" width="44" height="36" src="${d.art}">
    <div class="identity"><h2 id="${scope}-${d.serial}">${escape(d.name)}</h2><span>${escape(d.model)}</span><code>${d.serial}</code></div>
    <div class="actions">${slotMap(receiverModel(d))}<span class="usb">USB 已连接</span>${controls}</div></header>`;
}
function pairButton(d) {
  return `<button type="button" class="pair" data-tone="primary" data-size="compact" data-receiver="${d.serial}" aria-pressed="false" aria-label="${d.name} 模拟配对">配对设备</button>`;
}
function deviceCard(d) {
  const diag = d.diagnostics;
  const meta = [
    ['射频信道', `${diag.channels} / 16`], ['当前频率', `${diag.mhz} MHz`],
    ['应答大小', `${diag['answer-bytes']} B`], ['周期', `${diag['cycle-ms']} ms`],
    ['饱和度', `${diag.saturation}%`], ['时序模式', diag.timing],
    ['固件版本', d.fw], ['运行时间', diag.uptime],
  ].map(([k,v]) => `<div><dt>${k}</dt><dd${k==='时序模式'?' data-live-timing="mode"':k==='周期'?' data-live-timing="cycle"':''}>${escape(v)}${k === '时序模式' && diag['default-mode'] ? ' <small>默认</small>' : ''}</dd></div>`).join('');
  return `<article class="receiver" aria-labelledby="receiver-${d.serial}">
    ${deviceHead(d, 'receiver', pairButton(d)).replace('</h2>', '</h2><span class="night-online" hidden>'+d.online+' 台在线</span>')}
    <div class="receiver-body"><section class="summary" aria-label="${d.name}运行指标"><dl class="metrics">
      ${metric('已连接设备', d.online, '/ '+d.capacity)}${metric('已配对槽位', d.slots.length)}
      ${metric('设备传入', diag['rx-history'].at(-1).toFixed(1), 'kB/s', d.online ? 'on' : '')}${metric('射频丢包（已重发）', diag.loss, diag.loss === '—' ? '' : '%')}
      </dl>${lossChart(d.diagnostics['loss-history'],d.name)}</section>${slots(d)}</div><dl class="meta">${meta}</dl></article>`;
}

const svgMark = '<svg width="35" height="35" viewBox="0 0 40 40" fill="none" stroke-width="2.4" stroke-linecap="round" aria-hidden="true"><path d="M20 23V4" stroke="#70bd96"/><path d="M20 23L4 33" stroke="#60a6dc"/><path d="M20 23L36 33" stroke="#e78b70"/></svg>';
const count = receivers.reduce((s,d)=>s+d.slots.length,0);
const online = receivers.reduce((s,d)=>s+d.online,0);
const makeWorkspace = (integrated = false) => `<!doctype html>
<html lang="zh-CN"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>PorkBellyHouse · 接收器总览</title><script src="workbench-motion.js"></script><script src="workbench-components.js"></script><link rel="stylesheet" href="dashboard.css"><link rel="stylesheet" href="workspace-pages.css"><link rel="stylesheet" href="channels.css"><link rel="stylesheet" href="slots.css"><link rel="stylesheet" href="radio.css"><link rel="stylesheet" href="timing.css"><link rel="stylesheet" href="repeater.css"><link rel="stylesheet" href="firmware.css"></head>
<body><header class="app-head"><div class="brand"><span class="mark">${svgMark}<img alt="" src="../installer/pig.svg"></span>PorkBellyHouse</div><span class="app-name">设备管理</span><div class="display"><span>简体中文</span><span>自动 (150%)</span></div></header>
<div class="workspace"><aside>${integrated ? desktopNav(icon) : `<nav aria-label="应用导航"><div class="nav-group"><p>接收器管理</p>
${menuItem('overview','接收器总览','#overview')}${menuItem('slots','槽位与配对','#slots')}${menuItem('radio','射频')}${menuItem('channels','信道')}${menuItem('timing','时序')}${menuItem('repeater','中继器')}
</div><div class="nav-group"><p>维护</p>${menuItem('firmware','设备固件')}${menuItem('install','安装与维护')}</div>
<div class="nav-bottom">${menuItem('log','运行日志')}${menuItem('settings','设置')}</div></nav>`}</aside>
<main><section data-page="overview">${pageHeader('接收器总览', `<b>${receivers.length}</b> 只接收器 <i></i> <b>${count}</b> 个已配对槽位 <i></i> <b>${online}</b> 台设备在线`)}
<div class="groups">${receivers.map(deviceCard).join('')}</div></section>
${renderWorkspacePages({ receivers, slots, deviceHead, pairButton, metric, icon, integrated })}${integrated ? desktopPages() : ''}</main></div>
<footer><span class="driver">驱动已连接</span><code>v1.0.5</code><span class="simulation">模拟数据</span><a href="layouts.html#compare">原布局对照</a></footer>
<script type="application/json" id="slot-samples">${JSON.stringify(receivers).replaceAll('<','\\u003c')}</script><script src="dashboard-controls.js"></script><script src="slot-views.js"></script><script src="radio-workbench.js"></script><script src="timing-workbench.js"></script><script src="repeater-model.js"></script><script src="repeater-workbench.js"></script><script type="application/json" id="firmware-catalog">${JSON.stringify({boards:firmwareBoards,version:packagedVersion}).replaceAll('<','\\u003c')}</script><script src="firmware-workbench.js"></script><script src="slot-workbench.js"></script><script src="channel-model.js"></script><script src="channel-workbench.js"></script></body></html>`;

const variants = '<div class="study-switch" role="group" aria-label="切换视觉方案"><button data-variant="A">A 青瓷</button><button data-variant="B">B 远航星</button><button data-variant="C">C 朱砂</button></div>';
const asStudy = workspace => workspace
  .replace('</head>', '<link rel="stylesheet" href="visual-study.css"><link rel="stylesheet" href="night.css"></head>')
  .replace('<body>', '<body data-variant="A">')
  .replace('<div class="display">', variants+'<div class="display">')
  .replace('<script src="dashboard-controls.js">','<script src="visual-study.js"></script><script src="dashboard-controls.js">')
  .replace('<a href="layouts.html#compare">原布局对照</a>', '<a href="visual-directions.html">三版并排看</a>');
const themes = JSON.parse(await readFile(here('../../../products/porkbellyhouse/ui/themes.json'), 'utf8'));
const workspace = makeWorkspace().replace('</head>', '<link rel="stylesheet" href="workbench-components.css"></head>');
const study = asStudy(workspace);
const themedWorkbench = asStudy(makeWorkspace(true)).replace('<body data-variant="A">','<body data-variant="B" class="night-app">').replace(variants,'')
  .replace('<a href="visual-directions.html">三版并排看</a>', '')
  .replace('</head>', '<link rel="stylesheet" href="appearance.css"><link rel="stylesheet" href="desktop-shell.css"><link rel="stylesheet" href="task-progress.css"></head>')
  // Keep each page's layout rules together; shared controls own the final visual contract.
  .replace(/(?:<link rel="stylesheet" href="[^"]+">)+/, links => {
    const imports = Array.from(links.matchAll(/href="([^"]+)"/g), ([, file]) => `@import url("${file}") layer(pages);`);
    return '<style>'+imports.join('\n')+'</style><link rel="stylesheet" href="workbench-components.css"><link rel="stylesheet" href="workbench-motion.css">';
  })
  .replace('</body>', `<script type="application/json" id="theme-catalog">${JSON.stringify(themes).replaceAll('<','\\u003c')}</script><script src="appearance.js"></script><script src="desktop-shell.js"></script><script src="../installer/progress/scenarios.js"></script><script src="task-progress.js"></script><script src="desktop-tasks.js"></script></body>`);
await Promise.all([
  writeFile(here('index.html'), workspace.replace('<a href="layouts.html#compare">','<a href="visual-directions.html">新版视觉试稿</a><a href="layouts.html#compare">')),
  writeFile(here('visual-study.html'), study),
  writeFile(here('night.html'), themedWorkbench),
]);
