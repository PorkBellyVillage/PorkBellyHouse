import { radioDesk, channelDesk } from './diagnostics.mjs';
import { pageHeader } from './page-header.mjs';

function page(key, label, context, contents) {
  return `<section data-page="${key}" hidden>${pageHeader(label, context)}${contents}</section>`;
}

function facts(entries) {
  return `<dl class="facts">${entries.map(([label, value]) => `<div><dt>${label}</dt><dd>${value}</dd></div>`).join('')}</dl>`;
}

function logs(receivers) {
  const events = [];
  for (const d of receivers) {
    events.push([d, '08:42:00', 'USB 就绪', d.model], [d,'08:42:01','已读取槽位',d.slots.length+' 个配对记录']);
    d.slots.forEach((s,i) => { if (s.online) events.push([d,'08:42:0'+(i+2),'设备上线',s.model+' · '+s['device-id']]); });
  }
  events.sort((a,b) => b[1].localeCompare(a[1]));
  return `<div class="receiver"><div class="panel-toolbar"><h2>设备事件</h2><label>来源 <select id="log-source"><option value="">全部接收器</option>${receivers.map(d => `<option value="${d.serial}">${d.name} · ${d.serial}</option>`).join('')}</select></label></div>
    <div class="log-scroll"><table class="log-table"><thead><tr><th>时间</th><th>接收器</th><th>事件</th><th>详情</th></tr></thead><tbody>
    ${events.map(([d,time,title,detail]) => `<tr data-log-source="${d.serial}"><td><code>${time}</code></td><td>${d.name}</td><th scope="row">${title}</th><td>${detail}</td></tr>`).join('')}</tbody></table></div></div>`;
}

function settings() {
  return `<section class="receiver"><header class="panel-toolbar"><h2>槽位列表</h2><span class="subtle">本次预览生效</span></header>
    <label class="pref"><span>展开每只接收器的首个槽位<small>同时应用到总览和槽位页，其他行可单独展开。</small></span><input type="checkbox" id="first-slot"></label>
    <label class="pref"><span>槽位与配对中显示空槽</span><input type="checkbox" id="free-slots" checked></label>
    <label class="pref"><span>总览中显示空槽</span><input type="checkbox" id="overview-free-slots"></label></section>
    <section class="receiver"><header class="panel-toolbar"><h2>关于</h2></header>${facts([['应用','PorkBellyHouse'],['版本','v1.0.5'],['数据源','双接收器模拟快照']])}</section>`;
}

function maintenance(icon) {
  const root = '../installer/';
  const sections = [
    ['驱动、固件与工具','进入已安装驱动、设备固件和接收器工具的分组首页。','driver-c','index.html#rack/home','打开维护首页'],
    ['重新安装驱动','核对版本、关闭占用程序，随后开始安装。','driver','index.html#rack/repair/steps/blocked','查看重装步骤'],
  ];
  return sections.map(([title, desc, art, link, action]) => `<a class="receiver launch-row" href="${root+link}"><img src="${root}icons/${art}.svg" alt="" width="68" height="56"><div><h2>${title}</h2><p>${desc}</p></div><span>${action} ${icon('install')}</span></a>`).join('');
}

export function renderWorkspacePages({ receivers, slots, deviceHead, pairButton, icon, integrated }) {
  const receiverPage = (key, title, context, body, pair = false) => page(key, title, context,
    '<div class="groups">' + receivers.map(d => `<article class="receiver" aria-labelledby="${key}-${d.serial}">
      ${deviceHead(d, key, pair ? pairButton(d) : '')}${body(d)}</article>`).join('') + '</div>');
  return [
    receiverPage('slots','槽位与配对','按接收器分组 · 槽位从 00 开始',d => slots(d,'slots'),true),
    page('radio','射频',receivers.length+' 只接收器 · '+receivers.reduce((n,d)=>n+d.capacity,0)+' 个物理槽位',radioDesk()),
    page('channels','信道','2.4 GHz · 16 个跳频位置',channelDesk(receivers)),
    page('timing','时序',receivers.length+' 只接收器 · 链路周期与设备丢包','<div id="timing-workbench"></div>'),
    page('repeater','中继器','', '<div id="repeater-workbench"></div>'),
    page('firmware','设备固件',receivers.length+' 只接收器 · USB 维护','<div id="firmware-workbench"></div>'),
    integrated ? '' : page('install','安装与维护','SteamVR 驱动与硬件工具','<div class="groups">'+maintenance(icon)+'</div>'),
    page('log','运行日志','本次会话',logs(receivers)),
    page('settings','设置','工作台偏好','<div class="groups">'+settings()+'</div>'),
  ].join('');
}
