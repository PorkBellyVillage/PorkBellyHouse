import { readFile } from 'node:fs/promises';
import { pageHeader } from './page-header.mjs';

const dongleIcon = (await readFile(new URL('../../../products/porkbellyhouse/ui/assets/nav-dongle.svg', import.meta.url), 'utf8')).trim();

const groups = [
  ['receivers','接收器','receiver',[['overview','接收器总览'],['slots','槽位与配对'],['radio','射频'],['channels','信道'],['timing','时序'],['repeater','中继器'],['firmware','设备固件']]],
  ['space','追踪与空间','space',[['devices','追踪设备'],['bases','基站'],['room','房间地图']]],
  ['maintenance','安装与维护','maintain',[['install','维护首页'],['queue','固件更新队列']]],
  ['diagnostics','诊断与工具','diagnose',[['log','运行日志'],['reports','故障报告'],['capture','采集与回放'],['advanced','高级工具']]],
];
const paths = {
  space:'m12 2 9 5v10l-9 5-9-5V7z M3 7l9 5 9-5 M12 12v10',
  maintain:'M4 8h16v12H4z M8 8V5.5A1.5 1.5 0 0 1 9.5 4h5A1.5 1.5 0 0 1 16 5.5V8 M4 12h16 M10 12v2h4v-2',
  diagnose:'M3 5h18v13H3z M5 12h3l2-4 3 7 2-4h4 M9 21h6 M12 18v3',
  arrow:'m9 5 7 7-7 7', download:'M12 3v12 M7 10l5 5 5-5 M4 16v4h16v-4',
  repair:'M4 5v6h6 M4 11a8 8 0 1 1 1 7', trash:'M4 6h16 M9 6V3h6v3 M6 6l1 15h10l1-15 M10 10v7 M14 10v7',
  chip:'M6 6h12v12H6z M9 9h6v6H9z M9 3v3m6-3v3M9 18v3m6-3v3M3 9h3m-3 6h3m12-6h3m-3 6h3',
  restore:'M3 5v6h6 M3 11a9 9 0 1 1 2 7 M12 7v5l3 2', tools:'M14 7a5 5 0 0 0-6 6l-5 5a2 2 0 0 0 3 3l5-5a5 5 0 0 0 6-6l-3 3-3-3 3-3z',
};
const glyph = key => `<svg aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linejoin="round" stroke-linecap="round"><path d="${paths[key]}"/></svg>`;
export function desktopNav(icon) {
  const items = groups.map(([key,title,art,links],i) => `<div class="desk-group" data-group="${key}">
    <button data-ui="surface" class="desk-section" type="button" aria-expanded="${i===0}" aria-controls="sub-${key}">${art === 'receiver' ? dongleIcon : glyph(art)}<span>${title}</span>${glyph('arrow')}</button>
    <div class="desk-fold" id="sub-${key}" ${i?'inert':''}><div class="desk-fold-clip"><div class="desk-sub">${links.map(([id,label])=>`<a class="nav-item" href="#${id}">${label}</a>`).join('')}</div></div></div></div>`).join('');
  return `<button type="button" data-ui="surface" class="desk-mobile" aria-expanded="false" aria-controls="desk-nav">☰　工作区</button><nav id="desk-nav" aria-label="应用导航"><div class="desk-groups">${items}</div><a class="nav-item desk-settings" href="#settings">${icon('settings')}设置</a></nav>`;
}
function page(key,title,note,body,parent=key) {
  return `<section data-page="${key}" data-parent-page="${parent}" hidden>${pageHeader(title, note)}${body}</section>`;
}
const link = (key,title) => `<a data-ui="button" class="desk-btn" href="#${key}">${title}</a>`;
const panel = (title,body) => `<article class="desk-panel"><h2>${title}</h2>${body}</article>`;
const entries = [
  ['驱动管理','driver-c',[['repair','重新安装驱动','重新部署 PorkBellyHouse 驱动','repair'],['uninstall','卸载驱动','恢复 SteamVR 的 Lighthouse 驱动','trash']]],
  ['设备固件','firmware-d',[['flash','安装或更新固件','选择目标设备和固件来源','chip'],['restore','恢复固件','恢复设备的原厂固件','restore']]],
  ['接收器与工具','receiver-e',[['queue','更新接收器','查看接收器、无线电和中继器的更新','download'],['utilities','接收器管理与设备转换','打开接收器总览或转换追踪设备类型','tools']]],
];
const maintenance = entries.map(([name,art,rows])=>`<article class="desk-rack"><header><img src="../installer/icons/${art}.svg" alt=""><h2>${name}</h2></header><div>${rows.map(([route,title,detail,icon])=>`<a href="#${route}">${glyph(icon)}<span><strong>${title}</strong><small>${detail}</small></span>${glyph('arrow')}</a>`).join('')}</div></article>`).join('');
const envBar = `<div class="desk-env"><span class="desk-status" data-install-status>已安装 v1.0.5</span><span>SteamVR</span><code data-steam-path>D:\\Steam\\steamapps\\common\\SteamVR</code><button class="desk-text" data-tone="text" data-size="compact" data-work="path">更改目录</button></div>`;
const selectDevice = `<label>目标设备<select name="target"><option>VIVE Tracker 3.0 · LHR-3D80AA61</option><option>Tundra Tracker · LHR-4F2B16C8</option></select></label>`;
const form = (op,title,desc,controls,action) => panel(title,`<p>${desc}</p><form class="desk-form" data-operation="${op}">${controls}<button class="desk-btn primary" data-tone="primary">${action}</button><output aria-live="polite"></output></form>`);
export function desktopPages() {
  return [
    page('devices','追踪设备','按硬件序列号识别设备',`<div id="desk-devices"></div>`),
    page('bases','基站','Lighthouse 2.0',`<div id="desk-bases"></div>`),
    page('room','房间地图','俯视图 · 米',`<div id="desk-room"></div>`),
    page('install','安装与维护','SteamVR 驱动与硬件工具',`<div class="desk-racks">${maintenance}</div>${envBar}`),
    page('repair','重新安装驱动','SteamVR · v1.0.5',`<div id="desk-repair"></div>${envBar}`,'install'),
    page('uninstall','卸载驱动','恢复 SteamVR 原厂驱动',form('uninstall','恢复 Lighthouse 驱动','从安装备份恢复原版驱动文件，完成后可从维护首页重新安装。',`<label><input type="checkbox" required> 已退出 SteamVR</label>`,'恢复原驱动')+envBar,'install'),
    page('flash','安装或更新固件','设备维护',form('flash','选择固件目标','接收器本体、配对设备无线电和中继器也可以从更新队列集中维护。',selectDevice+`<label>固件来源<select><option>发行包中的匹配固件</option><option>本地固件文件</option></select></label><label hidden>选择文件<input type="file"></label>`,'核对并应用')+link('queue','查看固件更新队列'),'install'),
    page('restore','恢复固件','设备维护',form('restore','恢复原厂固件','选择已保存原厂镜像的目标，核对后进入恢复步骤。',selectDevice,'恢复所选设备'),'install'),
    page('utilities','工具','接收器与工具',panel('接收器管理',`<p>查看每只接收器的状态、槽位和链路。</p>${link('overview','打开接收器总览')}`)+form('convert','设备类型转换','选择设备及目标类型，确认后预览转换结果。',selectDevice+`<label>目标类型<select><option>追踪器</option><option>控制器</option></select></label>`,'转换设备类型'),'install'),
    page('queue','固件更新队列','接收器本体、设备无线电与中继器',`<div id="desk-queue"></div>`),
    page('reports','故障报告','当前驱动会话',panel('导出诊断报告',`<p>包含所选接收器的设备状态和本次会话日志。</p><form id="desk-report" class="desk-form"><label>接收器<select name="source"></select></label><label>记录范围<select name="period"><option>最近五分钟</option><option>本次会话</option></select></label><button class="desk-btn primary" data-tone="primary">导出报告</button><output aria-live="polite"></output></form>`)),
    page('capture','采集与回放','原始 USB 数据与会话记录',`<div id="desk-capture"></div>`),
    page('advanced','高级工具','本机会话',`<div id="desk-advanced"></div>`),
  ].join('');
}
