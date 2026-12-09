(() => {
  const root=document.getElementById('timing-workbench');
  const page=root.closest('[data-page]');
  const {receiverModel,esc,pad}=window.SlotViews;
  const receivers=JSON.parse(document.getElementById('slot-samples').textContent).map(receiverModel);
  const [first,second]=receivers;
  const names={3:'自适应',1:'经典'};
  const offered=m=>m===1||m===3;
  const modeName=m=>offered(m)?`${m} · ${names[m]}`:m==null?'待读取':`${m} · 自定义`;
  const storageKey='pbh-prototype/timing-pins/v1';
  let pins={};
  try {
    pins=Object.fromEntries(Object.entries(JSON.parse(localStorage.getItem(storageKey))||{}).filter(([,v])=>offered(v)));
  } catch { /* The prototype still works when storage is unavailable. */ }
  const scenarios={normal:'双主机直连',repeater:'B 作为中继器',missing:'B 的主机未连接',changing:'B 正在切换角色',
    role:'等待 B 的角色',reading:'等待 B 的时序回读',stale:'B 的读数过期',custom:'B 运行外部自定义模式',
    external:'B 收到外部自定义请求',legacy:'B 使用旧固件',empty:'B 无配对设备',error:'B 写入无应答'};
  let scene='normal',lastTick=Date.now(),timer=null;
  const role=d=>d===second && ['repeater','missing','changing'].includes(scene)?'repeater':'main';
  const is=(d,key)=>d===second && scene===key;
  const ready=d=>!['legacy','reading','role'].some(k=>is(d,k))&&role(d)==='main';
  const slotsOf=d=>is(d,'empty')?[]:d.slots;
  const modeTitle=(d,m)=>is(d,'legacy')?'固件不支持':is(d,'reading')?'读取中':d.now===m&&d.requested===m?'生效中':
    d.requested===m?'切换中':d.now===m?'即将切出':'待用';
  const validLoss=s=>s?.online&&Number.isFinite(parseFloat(s.loss))&&parseFloat(s.loss)>=0;
  const nameOf=s=>s.nickname||s.model||s['device-id']||'未知设备';

  function sampleLoss(d,index,s,mode,loss) {
    if(!offered(mode)||!Number.isFinite(loss)||loss<0) return;
    const id=s.pairId||s['device-id'];
    if(d.means[index]?.id!==id) d.means[index]={id,1:{n:0,sum:0},3:{n:0,sum:0}};
    const mean=d.means[index][mode];
    mean.n++;mean.sum+=loss;
  }
  function resetConnection(d,at) {
    d.now=3;d.requested=3;d.confirmAt=0;d.draft=null;d.note='';d.selected=null;d.play=false;d.lastRead=at;
    if(is(d,'stale')) d.lastRead=at-15000;
    if(is(d,'custom')) {d.now=2;d.requested=2;return;}
    if(is(d,'external')) {d.requested=0;return;}
    if(ready(d)&&pins[d.serial]===1) {
      if(is(d,'error')) {d.note='重连时未收到应答，固定的模式尚未恢复。';return;}
      d.requested=1;d.confirmAt=at+1100;d.note='重连后正在恢复固定模式。';
    }
  }
  for(const d of receivers) {
    d.means={};resetConnection(d,Date.now());
    // Prior samples from the current mock session, attributed to the mode in effect.
    d.slots.forEach((s,i)=>{
      if(!validLoss(s)) return;
      for(let n=0;n<8;n++) sampleLoss(d,i,s,3,parseFloat(s.loss));
      for(let n=0;n<6;n++) sampleLoss(d,i,s,1,parseFloat(s.loss)+(i%2?-.1:.15));
    });
  }
  function readCycle(d) {
    // Mock exchange timings in microseconds. The protocol's join window is 700 µs.
    const slot=d.now===1?1490:1450, avg=d.now===1?940:915, max=d.now===1?1260:1205;
    const reserve=d===first && scene==='repeater'?500:0;
    const list=[];
    slotsOf(d).forEach((s,i)=>{
      if(s?.online) list.push({key:'s'+i,kind:'slot',width:slot,label:'槽 '+pad(i),
        detail:`${nameOf(s)} · 槽宽 ${slot} µs · 平均交换 ${avg} µs · 最长 ${max} µs · 最大应答 ${d.diagnostics['answer-bytes']} B`});
    });
    const n=list.length;
    list.push({key:'join',kind:'join',width:700,label:'入网',detail:'新设备入网窗口 · 700 µs'});
    if(reserve) list.push({key:'reserve',kind:'reserve',width:reserve,label:'R1',detail:'中继器 R1 的预留时段'});
    const used=n*slot+700+reserve;
    const cycle=n||reserve?used+200:100;
    if(cycle>used) list.push({key:'rest',kind:'rest',width:cycle-used,label:'余量',detail:`周期余量 · ${cycle-used} µs`});
    if(reserve) list.find(s=>s.kind==='reserve').detail+=` · ${reserve} µs · 周期占比 ${(100*reserve/cycle).toFixed(1)}%`;
    return {n,cycle,total:Math.max(used,cycle),list,avg,max,slot};
  }
  const btn=(action,label,attrs='')=>`<button type="button" data-tm="${action}" ${attrs}>${label}</button>`;
  function glyph(m) {
    return `<span class="tm-glyph m${m}" aria-hidden="true">${'<i><b></b></i>'.repeat(3)}</span>`;
  }
  function modeSettings(d) {
    const draft=d.draft, read=ready(d), pin=pins[d.serial];
    const changed=draft&&(draft.mode!==d.requested||draftPin(d)!==pin);
    const actions=draft?btn('cancel','取消')+btn('apply','应用',(!changed?'disabled ':'')+'class="tm-primary" data-tone="primary"'):
      btn('edit','编辑时序',read?'':'disabled');
    const options=[3,1].map(m=>{
      const state=modeTitle(d,m);
      const field=draft?`<input aria-label="${d.name} 模式 ${m} ${names[m]}" type="radio" name="tm-${d.serial}" data-tm-mode="${m}" ${draft.mode===m?'checked':''}>`:'';
      const tag=draft?'label':'div';
      return `<${tag} class="tm-mode ${m===d.now&&read?'in-use':''}" data-state="${state}">
        <span class="tm-mode-title">${field}<b>${m} · ${names[m]}</b><small>${m===3?'默认':'排障'}</small></span>
        ${glyph(m)}<span class="tm-mode-info">${m===3?'硬件定时启动':'软件启动'}<em>${state}</em></span></${tag}>`;
    }).join('');
    const custom=read && (!offered(d.now)||!offered(d.requested));
    const canReset=draft && (d.requested!==3||draft.mode!==3||pin===1||custom);
    return `<section class="tm-settings"><div class="tm-section-title"><h3>时序模式</h3><div>${actions}</div></div>
      <div class="tm-options" ${draft?'role="radiogroup" aria-label="选择时序模式"':''}>${options}</div>
      <div class="tm-pin">${draft?`<label><input type="checkbox" data-tm-pin ${draft.pin?'checked':''} ${offered(draft.mode)||draft.pin?'':'disabled'}>${!offered(draft.mode)&&offered(pin)?'重连时恢复 '+modeName(pin):'重连时恢复所选模式'}</label>`:
        `重连设置 <b>${offered(pin)?'固定 '+modeName(pin):'使用固件默认'}</b>`}
        ${canReset?btn('reset','恢复模式 3 并取消固定'):''}</div>
      ${custom?`<p class="tm-note">外部工具${!offered(d.now)?'已设置 '+modeName(d.now):'已请求 '+modeName(d.requested)}。</p>`:''}
      ${d.requested!==d.now&&read?`<p class="tm-note">已请求 ${modeName(d.requested)}，当前生效 ${modeName(d.now)}。</p>`:''}</section>`;
  }


  function age(d) {
    const sec=Math.max(0,Math.floor((Date.now()-d.lastRead)/1000));
    return (sec>12?'读数过期 · ':'')+sec+' 秒前回读';
  }
  function timeline(d) {
    if(is(d,'reading')) return '<section class="tm-cycle"><h3>实时周期</h3><p>等待读取周期和时序模式…</p></section>';
    const c=readCycle(d),stale=Date.now()-d.lastRead>12000;
    const picked=c.list.find(seg=>seg.key===d.selected)||c.list[0];
    const pieces=c.list.map(seg=>{
      const slot=seg.kind==='slot';
      return `<button type="button" data-ui="surface" class="tm-segment ${seg.kind}" data-tm="segment" data-key="${seg.key}" style="flex:${seg.width} 1 0"
        title="${esc(seg.detail)}" aria-label="${esc(seg.detail)}" aria-pressed="${seg===picked}">
        ${slot?`<i class="tm-exchange" style="width:${100*c.avg/c.slot}%"></i><i class="tm-peak" style="left:${100*c.max/c.slot}%"></i>`:''}
        <span>${seg.label}</span></button>`;
    }).join('');
    return `<section class="tm-cycle ${stale?'stale':''}"><div class="tm-section-title"><h3>实时周期</h3>
      <div><span class="tm-age" data-age>${age(d)}</span>${c.n&&!stale?btn('play',d.play?'暂停回放':'回放周期',`aria-pressed="${d.play}" title="将一个周期放慢到一秒演示"`):''}</div></div><div class="tm-rates">
      <div><b>${c.n?Math.round(1e6/c.cycle).toLocaleString('en-US'):'—'}</b><small>周期/秒</small></div>
      <div><b>${c.n?(c.cycle/1000).toFixed(1):'—'}</b><small>ms / 周期</small></div>
      <span>${c.n} / ${d.capacity} 在线${c.n?'':' · 空闲'}</span></div>
      <div class="tm-axis"><span>0</span><span>${c.total.toLocaleString('en-US')} µs</span></div>
      <div class="tm-track ${d.play&&c.n&&!stale?'playing':''}">${pieces}</div>
      <div class="tm-legend"><span>轮询</span><span>设备应答</span><span>最长交换</span><span>入网</span>${c.list.some(seg=>seg.kind==='reserve')?'<span>中继预留</span>':''}</div>
      <p class="tm-seg-detail">${esc(picked.detail)}${!c.n&&picked.kind==='join'?' · 等待设备加入轮询':''}</p>
      <div class="tm-cycle-meta"><span>应答上限 <b>${d.diagnostics['answer-bytes']} B</b></span><span>周期饱和度 <b>${d.diagnostics.saturation}%</b></span><span>${c.n?'回读周期':'空闲回读'} <b>${c.cycle} µs</b></span></div></section>`;
  }
  function average(d,index,s,m) {
    const item=d.means[index],sample=item?.id===(s.pairId||s['device-id'])?item[m]:null;
    if(!sample||sample.n<5) return `<span class="tm-muted" title="至少需要 5 秒有效样本">${sample?.n?sample.n+'/5 s':'—'}</span>`;
    return `${(sample.sum/sample.n).toFixed(1)}% <small>${sample.n} s</small>`;
  }
  function deviceTable(d) {
    const rows=slotsOf(d).map((s,i)=>{
      if(!s) return '';
      const loss=parseFloat(s.loss);
      const bar=validLoss(s)?`<i class="tm-loss-track" aria-hidden="true"><i style="width:${Math.min(100,loss*4)}%"></i></i>${loss.toFixed(1)}%`:'—';
      return `<tr class="${s.online?'':'offline'}"><td><code>${pad(i)}</code> ${esc(nameOf(s))}</td><td>${s.online&&s.signal!=='—'?esc(s.signal)+' dBm':s.online?'—':'离线'}</td>
        <td>${bar}</td><td data-mean="${i}-3">${s.online?average(d,i,s,3):'—'}</td><td data-mean="${i}-1">${s.online?average(d,i,s,1):'—'}</td></tr>`;
    }).join('');
    return `<section class="tm-devices"><div class="tm-section-title"><h3>设备链路</h3><small>本次会话 · 按生效模式统计</small></div>
      ${rows?`<div class="tm-scroll"><table><thead><tr>${['槽位 / 设备','信号','当前丢包','模式 3 均值','模式 1 均值'].map(x=>'<th>'+x+'</th>').join('')}</tr></thead><tbody>${rows}</tbody></table></div>`:'<p class="tm-empty">尚未配对设备</p>'}</section>`;
  }
  function repeaterView(d) {
    if(is(d,'changing')) return '<p class="tm-empty">已请求中继角色，等待读回运行角色…</p>';
    const missing=is(d,'missing');
    return `<section class="tm-route"><h3>跟随主机周期</h3>
      <div class="tm-route-nodes"><b>中继 R1 <small>${esc(d.serial)}</small></b><span aria-hidden="true">→</span>
      <b>${missing?'主机未连接':esc(first.name)} <small>${missing?'时序不可读':esc(first.serial)+' · '+modeName(first.now)}</small></b></div>
      ${missing?'<p>连接配对的主机后可查看时序。</p>':btn('main','查看主机时序 ›')}</section>`;
  }
  const scenariosHtml=Object.entries(scenarios).map(([k,v])=>`<option value="${k}">${v}</option>`).join('');
  root.innerHTML=`<div class="tm-demo"><label>模拟场景 <select aria-label="时序模拟场景">${scenariosHtml}</select></label>${btn('reconnect','模拟 B 重连')}</div>
    <div class="tm-grid">${receivers.map((d,i)=>`<article class="receiver tm-card device-${i}" data-tm-device="${esc(d.serial)}" tabindex="-1" aria-label="${esc(d.name)}时序"></article>`).join('')}</div>`;
  WorkbenchUI.headerTools(page, root.querySelector('.tm-demo'));
  const card=d=>root.querySelector(`[data-tm-device="${d.serial}"]`);
  const owner=el=>receivers.find(d=>d.serial===el.closest('[data-tm-device]')?.dataset.tmDevice);
  function publishOverview(d) {
    const article=document.getElementById('receiver-'+d.serial)?.closest('article');
    if(!article) return;
    const mode=article.querySelector('[data-live-timing="mode"]'), cycle=article.querySelector('[data-live-timing="cycle"]');
    if(mode) mode.textContent=ready(d)?modeName(d.now)+(d.now===3?' · 默认':''):role(d)==='repeater'?'跟随主机':'—';
    if(cycle) cycle.textContent=ready(d)?(readCycle(d).cycle/1000).toFixed(1)+' ms':'—';
  }
  function draw(d) {
    const host=card(d),el=document.activeElement;
    const focusKey=host.contains(el)?['data-tm-mode','data-tm-pin','data-key','data-tm'].find(k=>el.hasAttribute(k)):null;
    const x=host.querySelector('.tm-scroll')?.scrollLeft||0;
    const desc=is(d,'role')?'角色读取中':is(d,'legacy')?'旧固件':role(d)==='repeater'?'中继器':'主机';
    let body;
    if(is(d,'role')) body='<p class="tm-empty">正在读取接收器角色…</p>';
    else if(role(d)==='repeater') body=repeaterView(d);
    else if(is(d,'legacy')) body=modeSettings(d)+'<div class="tm-empty">此固件不支持时序模式。 '+btn('firmware','查看设备固件 ›')+'</div>';
    else body=modeSettings(d)+timeline(d)+deviceTable(d);
    host.innerHTML=`<header class="tm-head"><img alt="" src="${esc(d.art)}"><div><h2>${esc(d.name)}</h2><small>${esc(d.model)} · <code>${esc(d.serial)}</code></small></div><span>${desc}</span></header>
      ${d.note?`<p class="tm-note tm-feedback" role="status">${esc(d.note)}</p>`:''}${body}`;
    if(focusKey) host.querySelector(`[${focusKey}="${el.getAttribute(focusKey)}"]`)?.focus({preventScroll:true});
    if(x && host.querySelector('.tm-scroll')) host.querySelector('.tm-scroll').scrollLeft=x;
    publishOverview(d);
  }
  function storePin(d,mode) {
    if(offered(mode)) pins[d.serial]=mode;else delete pins[d.serial];
    try {localStorage.setItem(storageKey,JSON.stringify(pins));}
    catch {d.note+=' 固定设置仅在本次会话有效。';}
  }
  function draftPin(d) {
    if(!d.draft.pin) return undefined;
    return offered(d.draft.mode)?d.draft.mode:pins[d.serial];
  }
  function apply(d) {
    const draft=d.draft;
    if(!draft || !ready(d)) return;
    const change=draft.mode!==d.requested;
    if(change && !offered(draft.mode)) return;
    if(change && (is(d,'error')||is(d,'stale'))) {d.note='未收到接收器应答，设置未应用。';return;}
    if(change) {
      d.requested=draft.mode;
      d.confirmAt=d.now===d.requested?0:Date.now()+1100;
    }
    d.note=d.confirmAt?'已发送请求，等待设备确认。':'时序设置已应用。';
    storePin(d,draftPin(d));
    d.draft=null;
  }
  page.addEventListener('change',e=>{
    const field=e.target;
    if(field.matches('.tm-demo select')) {
      scene=field.value;resetConnection(second,Date.now());
      receivers.forEach(draw);return;
    }
    const d=owner(field);
    if(!d?.draft) return;
    if(field.hasAttribute('data-tm-mode')) d.draft.mode=Number(field.dataset.tmMode);
    else if(field.hasAttribute('data-tm-pin')) d.draft.pin=field.checked;
    else return;
    draw(d);
  });
  page.addEventListener('click',e=>{
    const button=e.target.closest('button[data-tm]');
    if(!button||button.disabled) return;
    if(button.dataset.tm==='reconnect') {resetConnection(second,Date.now());receivers.forEach(draw);return;}
    const d=owner(button);
    if(!d) return;
    switch(button.dataset.tm) {
      case 'edit':if(!ready(d)) return;d.note='';d.draft={mode:d.requested,pin:offered(pins[d.serial])};break;
      case 'cancel':d.draft=null;d.note='';break;
      case 'apply':apply(d);break;
      case 'reset':if(!d.draft) return;d.draft={mode:3,pin:false};break;
      case 'segment':d.selected=button.dataset.key;break;
      case 'play':d.play=!d.play;break;
      case 'main':card(first).focus();card(first).scrollIntoView({block:'nearest'});return;
      case 'firmware':document.dispatchEvent(new CustomEvent('firmware-legacy-target',{detail:{source:'timing',serial:d.serial}}));location.hash='firmware';requestAnimationFrame(()=>{
        const section=document.getElementById('firmware-'+d.serial)?.closest('article');
        section?.scrollIntoView({block:'nearest'});
        if(section) {section.tabIndex=-1;section.focus({preventScroll:true});}
      });return;
      default:return;
    }
    draw(d);
    if(button.dataset.tm==='edit') (card(d).querySelector('[data-tm-mode]:checked')||card(d).querySelector('[data-tm-mode]'))?.focus({preventScroll:true});
    if(!d.draft&&['apply','cancel'].includes(button.dataset.tm)) card(d).querySelector('[data-tm="edit"]')?.focus({preventScroll:true});
  });
  document.addEventListener('receiver-slots-changed',({detail})=>{
    const d=receivers.find(d=>d.serial===detail.serial);
    if(!d) return;
    detail.slots.forEach((s,i)=>{if(!s||d.means[i]?.id!==(s.pairId||s['device-id'])) delete d.means[i];});
    d.slots=detail.slots;draw(d);
  });
  function tick() {
    const now=Date.now(),active=location.hash==='#timing',observe=now-lastTick>=1000;
    if(observe) lastTick=now;
    for(const d of receivers) {
      if(d.confirmAt && now>=d.confirmAt) {
        d.now=d.requested;d.confirmAt=0;d.note=`设备已确认 ${modeName(d.now)}。`;draw(d);
        if(d===first&&role(second)==='repeater') draw(second);
      }
      if(!ready(d)||is(d,'stale')) continue;
      if(active&&now-d.lastRead>=2000) d.lastRead=now;
      if(!observe) continue;
      slotsOf(d).forEach((s,i)=>{
        if(!validLoss(s)||!offered(d.now)) return;
        sampleLoss(d,i,s,d.now,parseFloat(s.loss));
        const cell=active&&card(d).querySelector(`[data-mean="${i}-${d.now}"]`);
        if(cell) cell.innerHTML=average(d,i,s,d.now);
      });
    }
    if(active&&observe) for(const d of receivers) {
      const el=card(d).querySelector('[data-age]');
      if(el) el.textContent=age(d);
    }
  }
  function resume() {
    clearInterval(timer);
    if(document.hidden) return;
    const now=Date.now();lastTick=now;
    if(location.hash==='#timing') receivers.forEach(d=>{
      if(ready(d)&&!is(d,'stale')) d.lastRead=now;
      draw(d);
    });
    timer=setInterval(tick,500);
  }
  receivers.forEach(draw);
  window.addEventListener('hashchange',resume);
  document.addEventListener('firmware-update-readback',({detail})=>{
    if(detail.source!=='timing'||detail.serial!==second.serial||scene!=='legacy')return;
    scene='normal';page.querySelector('.tm-demo select').value=scene;
    resetConnection(second,Date.now());second.note='固件已更新，已重新读取时序。';draw(second);
  });
  document.addEventListener('visibilitychange',resume);
  resume();

})();
