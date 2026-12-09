(function(){
  const root=document.getElementById('repeater-workbench'),page=root.closest('[data-page]');
  const M=window.RepeaterModel,{esc,pad}=window.SlotViews,devices=M.devices;
  const names={live:'在线补包',weak:'链路较弱',lost:'无应答',standby:'待命',off:'已暂停',empty:'空闲'};
  const issues={busy:'USB 无法打开',legacy:'固件不支持中继',reading:'正在读取角色'};
  const state=()=>M.current;
  const dev=i=>devices[i].name;
  const id=i=>devices[i].serial;
  const which=i=>i===0?'a':'b';
  const btn=(op,label,data='',style='')=>`<button type="button" class="rp-btn ${style}" data-rp="${op}" ${data}>${label}</button>`;
  const options=Object.entries(M.scenes).map(([k,v])=>`<option value="${k}">${v}</option>`).join('');
  const toolbar=document.createElement('label');toolbar.className='rp-demo';toolbar.innerHTML=`模拟场景 <select aria-label="中继模拟场景">${options}</select>`;
  WorkbenchUI.headerTools(page, toolbar);
  const selector=toolbar.querySelector('select');
  root.innerHTML='<div class="rp-body"></div>';
  const body=root.firstElementChild;
  const surface=WorkbenchUI.createDialog('rp-dialog-title','rp-dialog',root),dialog=surface.element;
  let openDetails=new Set(),placementTimer=0;
  const facts=data=>`<dl class="rp-facts">${data.map(([k,v])=>`<div><dt>${k}</dt><dd>${v}</dd></div>`).join('')}</dl>`;
  const flag=(kind,label)=>`<span class="rp-flag ${kind}"><i></i>${label}</span>`;
  const details=(key,title,content)=>`<details data-rp-fold="${key}" ${openDetails.has(key)?'open':''}><summary>${title}</summary>${content}</details>`;
  const signal=x=>x==null?'—':x+' dBm';
  const pc=x=>x.toFixed(1)+'%';
  function selfStatus(i) {
    const ref=state().nodes[i].parent;
    if(!ref) return '';
    const h=state().nodes[ref.host],p=h.ports[ref.slot];
    if(p?.health==='starting') return '正在启动';
    if(['searching','lost'].includes(p?.health)) return '搜索主机';
    return !p?.on&&M.reachable(ref.host)?'主机已暂停':'跟随主机';
  }
  function routePort(host,k) {
    const p=state().nodes[host].ports[k], status=M.portState(p),peer=p?.peer;
    const target=`data-host="${host}" data-slot="${k}"`;
    if(!p) {
      const why=M.reason(host,1-host,k);
      return `<section class="rp-port vacant"><div class="rp-port-id">R${k+1}</div><div><h4>空闲中继位</h4><small>${why||'可关联 USB 接收器'}</small></div>
        ${!why?btn('link','关联设备',target):''}</section>`;
    }
    const [last,asked,answered,taken]=M.telemetry(p);
    const descr=p.auto?'自动加入': '手动关联';
    const usb=peer!=null&&state().nodes[peer].usb;
    const label=peer==null?(p.auto?'无线中继器':'已记录的中继器'):dev(peer);
    const extras=p.auto?[[ '中继接收主机',signal(status==='weak'?-79:-55)],['主机接收中继',signal(status==='weak'?-77:-57)]]:[];
    const advice=p.auto?(status==='weak'?'中继听到的设备太少，请调整位置。':status==='standby'?'主机当前无需补包，中继在等待请求。':'主机按需保留自动加入的中继。'):p.peer==null&&!p.on?'主机会保留最近应答过的手动中继位，距最后应答 10 分钟后释放。':'';
    const knownId=peer!=null?` · ${id(peer)}`:'';
    return `<section class="rp-port ${status} ${peer!=null?which(peer):''}"><div class="rp-port-id">R${k+1}</div>
      <div class="rp-port-body"><h4>${label} ${flag(status,names[status])}</h4><small>中继器 · ${descr} · ${usb?'USB 直连':'无线'}${knownId}</small>
      ${details('port-'+host+k,'链路读数',facts([['最近应答',last==null?'—':last+' s 前'],['请求',asked+' 次/s'],['应答',answered+' 次/s'],['采纳',taken+' 次/s'],...extras])+(advice?`<p>${advice}</p>`:'')+(p.auto?btn('leave','模拟自动离开',target):''))}</div>
      ${!p.auto?btn('switch',p.on?'暂停请求':'启用请求',target+' aria-label="R'+(k+1)+' '+(p.on?'暂停请求':'启用请求')+'"'):''}</section>`;
  }
  function topology(host) {
    const h=state().nodes[host];
    const hostChoices=state().nodes.map((n,i)=>!n.parent&&M.reachable(i)?`<option value="${i}">${dev(i)} · ${M.role(i)}</option>`:'').join('');
    const mainCount=state().nodes.filter((n,i)=>!n.parent&&M.reachable(i)).length;
    const n=h.ports.filter(p=>p?.on).length;
    const online=M.online(host);
    const {reserve,cycle}=M.cycleReadings(host);
    const has=M.reachable(host);
    const main=`<div class="rp-hub ${which(host)}"><div class="rp-hub-label"><span class="rp-dot"></span>${M.role(host)}${has?' · USB':' · 未连接 USB'}</div>
      <img alt="" src="${devices[host].art}"><h3>${dev(host)}</h3><small>${devices[host].model} · <code>${id(host)}</code></small>
      <div class="rp-hub-meta">${has?`${online} 台在线 <i></i> ${M.paired(host)} 个配对`:'等待主机重新连接'}</div></div>`;
    return `<section class="rp-panel rp-map"><header><h2>中继链路</h2>${mainCount>1?`<label>查看主机 <select aria-label="查看主机">${hostChoices}</select></label>`:btn('place',state().placement?'收起放置指南':'放置指南')}</header>
      <div class="rp-diagram">${main}<div class="rp-branches" aria-hidden="true"><i></i><i></i></div>
      <div class="rp-ports">${has?[0,1].map(k=>routePort(host,k)).join(''):'<div class="rp-empty">主机离线，无法读取 R1 / R2。中继器的 USB 读数见设备详情。</div>'}</div></div>
      <div class="rp-map-meta"><span>主机网络 <code>${M.network[host]}</code></span>${has?`<span>中继预留 <b>${reserve} µs</b> ${n?'· '+(100*reserve/cycle).toFixed(1)+'% 周期':''}</span>`:''}${mainCount>1?btn('place',state().placement?'收起放置指南':'放置指南'):''}</div></section>`;
  }
  function lossChart(m) {
    const pct=x=>Math.min(100,x/30*100);
    return `<span class="rp-loss-chart" role="img" aria-label="主机单独 ${pc(m.own)}，补回 ${pc(m.saved)} 个百分点，剩余 ${pc(m.merged)}">
      <i style="width:${pct(m.own)}%"><b style="width:${m.own?Math.min(100,m.merged/Math.min(30,m.own)*100):0}%"></b></i></span>`;
  }
  function lossTable(host) {
    if(!M.reachable(host)) return '';
    const active=state().nodes[host].ports.some(p=>['live','weak','standby'].includes(M.portState(p)));
    const rows=M.rows(host).map((s,i)=>{
      if(!s) return '';
      const m=M.loss(host,i), name=esc(s.nickname||s.model), rssi=active&&s.online?signal(-53-i*6):'—';
      return `<tr><th><span class="rp-index">${pad(i)}</span>${name}</th><td>${s.online?(s.signal&&s.signal!=='—'?signal(esc(s.signal)):'—'):'离线'}</td>
        <td>${m?`${lossChart(m)}<span>${pc(m.own)} → <b>${pc(m.merged)}</b></span>`:'—'}</td><td>${m?`${Math.round(m.polls*m.saved/100)} / ${Math.round(m.polls*m.own/100)}`:'—'}</td><td>${rssi}</td></tr>`;
    }).join('');
    const sampleRows=M.rows(host).map((s,i)=>s?`<tr><th>${pad(i)} · ${esc(s.nickname||s.model)}</th>${[1,0].map(k=>`<td data-rp-mean="${i}/${k}">${mean(host,i,k)}</td>`).join('')}</tr>`:'').join('');
    return `<section class="rp-panel rp-loss"><header><h2>逐槽补包效果</h2><small>主机 ${dev(host).slice(-1)} · ${M.paired(host)} 个配对设备</small></header>
      ${rows?`<div class="rp-legend"><span>主机单独</span><span>中继补回</span><span>仍丢失</span><small>量程 0–30%</small></div>
      <div class="rp-scroll"><table><thead><tr><th>槽位 / 设备</th><th>主机信号</th><th>单独 → 实际丢包</th><th>补回 / 漏收每秒</th><th>中继信号</th></tr></thead><tbody>${rows}</tbody></table></div>
      ${details('averages','本次会话 · 开启与关闭中继的平均丢包',`<p>按主机实际启用的中继位分组，累计 5 秒有效样本后显示均值。</p><div class="rp-scroll"><table><thead><tr><th>槽位 / 设备</th><th>开启时</th><th>关闭时</th></tr></thead><tbody>${sampleRows}</tbody></table></div>`)}`:'<p class="rp-empty">尚无配对设备。</p>'}</section>`;
  }
  function mean(host,i,k) {
    const s=M.rows(host)[i];if(!s) return '—';
    const {n,sum}=M.bucket(host,i,s)[k];
    if(n>=5) return `${pc(sum/n)} · ${n} s`;
    if(!s.online) return '离线';
    if(!M.loss(host,i)) return '等待丢包读数';
    const current=Number(state().nodes[host].ports.some(p=>p?.on))===k;
    return current?`采集中 ${n}/5 s`:n?`已采 ${n}/5 s`:'尚无样本';
  }
  function equipment() {
    const choices=state().nodes.map((n,i)=>{
      const role=n.access==='ready'?M.role(i):issues[n.access];
      const route=n.parent?' · R'+(n.parent.slot+1):'';
      return `<button type="button" data-ui="surface" class="rp-device ${which(i)}" data-rp="inspect" data-peer="${i}" aria-pressed="${i===state().inspect}">
        <img src="${devices[i].art}" alt=""><span><strong>${dev(i)}</strong><small>${role}${route} · ${n.usb?'USB':'未接 USB'}</small></span><span class="rp-select-icon" aria-hidden="true">›</span></button>`;
    }).join('');
    const peer=state().inspect,d=state().nodes[peer],ref=d.parent;
    const desc=issues[d.access]||(!d.usb?'设备未接 USB':null);
    const about=`<p class="rp-idline">${devices[peer].model} · <code>${id(peer)}</code> · 固件 ${d.access==='legacy'?'旧版':devices[peer].fw}</p>`;
    const allow=btn('allow',d.allow?'禁用':'启用',`data-peer="${peer}" aria-label="${dev(peer)}${d.allow?'禁用':'启用'}成为中继"`);
    let info=about;
    if(desc) {
      info+=`<p class="rp-empty">${desc}。${!d.usb?'接入 USB 可查看设备本机读数。':''}</p>${d.access==='legacy'?btn('firmware','查看设备固件',`data-peer="${peer}"`):!d.usb?btn('usb','模拟接入 USB',`data-peer="${peer}"`):''}`;
    } else {
      info+=`<div class="rp-permission"><span>允许成为中继 <b>${d.allow?'已启用':'已禁用'}</b></span>${allow}</div>`;
      if(ref) {
        info+=selfPanel(peer,ref)+btn('return','恢复独立接收器',`data-peer="${peer}"`,'rp-subtle');
      } else {
        info+=`<p>${M.role(peer)==='备用机'?'空闲备用机。允许成为中继时，可在有设备的主机附近自动加入。':`独立接收 · ${M.paired(peer)} 个配对，${M.online(peer)} 台在线。`}</p>`;
        if(peer!==state().host && M.reachable(state().host)) {
          const slot=state().nodes[state().host].ports.findIndex(p=>!p);
          if(slot>=0&&!M.reason(state().host,peer,slot)) {
            const target=`data-host="${state().host}" data-slot="${slot}"`;
            info+=btn('link','关联到'+dev(state().host),target);
            if(!M.paired(peer)&&M.online(state().host)) info+=btn('auto-join','模拟自动加入',target);
          }
        }
      }
    }
    return `<section class="rp-panel rp-hardware"><header><h2>接收器详情</h2><small>${state().nodes.filter(n=>n.usb).length} 只 USB</small></header>
      <div data-ui="surface" class="rp-device-list">${choices}</div><div class="rp-hw-body">${info}</div></section>`;
  }
  function selfPanel(peer,ref) {
    const host=ref.host,connected=M.reachable(host),p=state().nodes[host].ports[ref.slot];
    const status=selfStatus(peer),hearing=['跟随主机','主机已暂停'].includes(status);
    const cycles=hearing?M.cycleReadings(host).frequency:0;
    const sign=hearing?signal(-52):'—';
    const hrows=M.rows(host).map((s,i)=>{
      if(!s||(!connected&&(!s.online||!hearing))) return '';
      const frac=hearing&&s.online?Math.max(.34,.97-i*.08):0;
      return `<tr><th>${pad(i)} · ${connected?esc(s.nickname||s.model):'槽位 '+pad(i)}</th><td>${hearing&&s.online?Math.round(frac*100)+'%':s.online?'—':'离线'}</td><td>${hearing&&s.online?Math.round(cycles*frac)+' / '+cycles:'—'}</td><td>${frac?signal(-53-i*6):'—'}</td></tr>`;
    }).join('');
    const [,asked,answered]=M.telemetry(p);
    return `<div class="rp-self"><div class="rp-self-title"><h3>中继 R${ref.slot+1}</h3>${flag(status==='搜索主机'?'weak':hearing?'live':'standby',status)}</div>
      <p>跟随的主机　${dev(host)}${connected?'':' · 未接 USB'} <span>·</span> ${M.network[host]}</p>
      ${facts([['主机信号',sign],['工作信道',hearing?(devices[host].diagnostics.mhz-2400):'—'],['周期',hearing?cycles+' 次/s':'—'],['请求 / 应答',asked+' / '+answered+' 次/s']])}
      ${details('heard-'+peer,'逐槽接收率与 LED',`<p>本机网络 ${M.network[peer]} · LED ${status==='搜索主机'?'4 Hz 快闪':status==='正在启动'?'等待读数':'常亮，每秒短灭一次'}</p><div class="rp-scroll"><table><thead><tr><th>槽位 / 设备</th><th>听到</th><th>收到 / 周期每秒</th><th>信号</th></tr></thead><tbody>${hrows||'<tr><td colspan="4">尚无设备读数</td></tr>'}</tbody></table></div>`)}</div>`;
  }
  function placement() {
    const st=state().setup,h=state().nodes[state().host];
    const lost=h.ports.some(p=>p&&!p.auto&&M.portState(p)==='lost'&&(p.peer==null||!state().nodes[p.peer].usb));
    return `<section class="rp-panel rp-place"><header><h2>放置中继器</h2>${btn('place','收起指南')}</header>
      <ol><li>拔下电脑 USB</li><li>接入 USB 充电器</li><li>放在房间另一侧，与头部等高</li></ol>
      <p class="rp-led"><b>LED</b> 常亮、每秒短灭表示跟随；4 Hz 快闪表示搜索；周期短亮表示独立运行。</p>
      ${lost?'<p class="rp-caution">主机没有收到应答，请将中继器移近后再查看链路。</p>':''}
      ${st?`<div class="rp-stage">${st.stage==='usb'?dev(st.peer)+' 正通过 USB 连接。 '+btn('unplug','模拟拔下并接充电器'):st.stage==='waiting'?'等待主机收到无线应答。 '+btn('answer','模拟收到无线应答'):'已收到无线应答，放置完成。'}</div>`:''}</section>`;
  }
  function render(focus) {
    const s=state(),host=s.host;
    body.innerHTML=`<div class="rp-layout"><div class="rp-main">${topology(host)}${s.placement?placement():''}${lossTable(host)}</div><div class="rp-side">${equipment()}</div></div>`;
    const hs=body.querySelector('[aria-label="查看主机"]');if(hs) hs.value=host;
    selector.value=s.scene;
    const lost=s.nodes.some((h,i)=>M.reachable(i)&&h.ports.some(p=>M.portState(p)==='lost'));
    const nav=document.querySelector('a.nav-item[href="#repeater"]');
    nav.dataset.rpAlert=lost?'lost':s.setup?'setup':'';
    nav.title=lost?'中继器 · 有链路无应答':s.setup?'中继器 · 正在放置':'中继器';
    const bound=s.nodes.reduce((n,d)=>n+d.ports.filter(p=>p&&(p.on||p.auto||p.peer!=null)).length,0);
    page.querySelector('.page-head p').textContent=s.nodes.filter(n=>n.usb).length+' 只 USB 接收器 · '+bound+' 个已关联中继位';
    if(s.notice) {const n=document.createElement('p');n.className='rp-notice';n.setAttribute('role','status');n.textContent=s.notice;body.prepend(n);}
    updateUsbMenu();
    if(focus) body.querySelector(focus)?.focus({preventScroll:true});
  }
  function updateUsbMenu() {
    const active=location.hash==='#repeater';
    const menu=document.querySelector('.night-devices'),count=menu?.querySelector('summary b');
    if(count) count.textContent=active?state().nodes.filter(n=>n.usb).length:devices.length;
    devices.forEach((d,i)=>{
      const entry=menu?.querySelector(`[data-jump="${d.serial}"]`);
      if(entry) entry.hidden=active&&!state().nodes[i].usb;
      const line=document.querySelectorAll('.attached>div')[i];
      if(line) line.hidden=active&&!state().nodes[i].usb;
    });
  }
  function firmware(i) {
    document.dispatchEvent(new CustomEvent('firmware-legacy-target',{detail:{source:'repeater',serial:id(i)}}));
    location.hash='firmware';
    requestAnimationFrame(()=>{const el=document.getElementById('firmware-'+id(i))?.closest('article');if(el) {el.tabIndex=-1;el.focus();}});
  }
  function confirmAction(op,peer,host,slot,el) {
    const n=state().nodes[peer],ref=n.parent;
    const title=op==='link'?'关联为中继器':op==='return'?'恢复独立接收器':'禁用中继模式';
    const why=op==='link'?M.reason(host,peer,slot):'';
    const message=op==='link'?`${dev(peer)} 将成为 ${dev(host)} 的 R${slot+1}。`:op==='return'?`${dev(peer)} 将退出 R${ref.slot+1}，恢复独立接收。`:`${dev(peer)} 将停止自动加入，也无法被手动关联。`;
    const note=op==='link'&&M.paired(peer)?`成为中继期间，原来配对的 ${M.paired(peer)} 台设备将无法通过它连接。`:ref&&(op==='allow'||!M.reachable(ref.host))?`请在主机上确认 R${ref.slot+1} 已停止请求。`:'';
    dialog.innerHTML=`<h2 id="rp-dialog-title">${title}</h2><small>${dev(peer)} · ${id(peer)}</small><p>${message}</p>${note?`<p class="rp-caution">${note}</p>`:''}${why?`<p>${why}</p>`:''}${WorkbenchUI.dialogActions(op==='link'?'确认关联':op==='return'?'确认恢复':'确认禁用',{disabled:!!why,danger:op==='allow'})}`;
    surface.open(()=>{
      const s=state(),target=s.nodes[peer];
      if(!M.reachable(peer)) s.notice='设备已断开，操作未执行。';
      else if(op==='link') {s.notice=M.link(host,peer,slot);s.inspect=peer;}
      else if(op==='return'&&target.parent) {M.detach(peer,true);s.notice=dev(peer)+' 已恢复独立接收。';}
      else if(op==='allow'){if(target.parent) M.detach(peer,false);target.allow=false;s.notice=dev(peer)+' 已禁用中继模式。';}
      M.save();render(`[data-rp="inspect"][data-peer="${peer}"]`);
    },el);
  }
  function act(el) {
    const s=state(),op=el.dataset.rp;
    const host=Number(el.dataset.host??s.host),peer=Number(el.dataset.peer??(1-host)),k=Number(el.dataset.slot??0);
    const h=s.nodes[host],d=s.nodes[peer];
    const focusKey=`[data-rp="${op}"]${['host','peer','slot'].filter(key=>el.dataset[key]!=null).map(key=>`[data-${key}="${el.dataset[key]}"]`).join('')}`;
    if(op==='link'||op==='return'||(op==='allow'&&d.allow)) {confirmAction(op,peer,host,k,el);return;}
    s.notice='';
    switch(op) {
      case 'inspect':s.inspect=peer;break;
      case 'auto-join':if(M.autoJoin(host,peer,k))s.notice=dev(peer)+' 已自动加入 R'+(k+1)+'。';break;
      case 'leave':{
        const port=h.ports[k];
        if(!port?.auto) return;
        if(port.peer!=null)s.nodes[port.peer].parent=null;
        h.ports[k]=null;s.notice='自动加入的中继已离开，R'+(k+1)+' 已释放。';break;
      }
      case 'switch': {
        const p=h.ports[k];if(!p||p.auto||!M.reachable(host)) return;
        const age=M.telemetry(p)[0];if(p.on&&age!=null)p.lastAnswerAt=Date.now()-age*1000;
        p.on=!p.on;s.notice=`${dev(host)} 已${p.on?'启用':'暂停'} R${k+1} 的补包请求。`;
        if(p.on&&p.needsActivation&&p.peer!=null) {
          delete p.needsActivation;s.setup={host,peer:p.peer,slot:k,stage:'usb'};s.placement=true;
        }
        break;
      }
      case 'place':s.placement=!s.placement;if(!s.placement&&s.setup&&!s.nodes[s.setup.peer].usb)s.setup=null;break;
      case 'allow':if(M.reachable(peer)) d.allow=true;break;
      case 'usb':d.usb=true;if(s.setup?.peer===peer&&s.setup.stage!=='done')s.setup.stage='usb';break;
      case 'firmware':firmware(peer);return;
      case 'unplug':if(s.setup){s.nodes[s.setup.peer].usb=false;s.nodes[s.setup.host].ports[s.setup.slot].health='searching';s.setup.stage='waiting';}break;
      case 'answer':if(s.setup){s.nodes[s.setup.host].ports[s.setup.slot].health='live';s.setup.stage='done';scheduleDone();}break;
      default:return;
    }
    M.save();render(focusKey);
  }
  function scheduleDone() {
    clearTimeout(placementTimer);
    placementTimer=setTimeout(()=>{if(state().setup?.stage==='done'){state().setup=null;M.save();render();}},10000);
  }
  root.addEventListener('click',e=>{const el=e.target.closest('[data-rp]');if(el&&!el.disabled) act(el);});
  toolbar.addEventListener('change',()=>{clearTimeout(placementTimer);M.choose(selector.value);openDetails.clear();render();});
  body.addEventListener('change',e=>{if(e.target.matches('[aria-label="查看主机"]')){state().host=Number(e.target.value);state().notice='';openDetails.clear();M.save();render('[aria-label="查看主机"]');}});
  body.addEventListener('toggle',e=>{const key=e.target.dataset.rpFold;if(key&&e.target.isConnected) {if(e.target.open)openDetails.add(key);else openDetails.delete(key);}},true);
  document.addEventListener('receiver-slots-changed',({detail})=>{const d=devices.find(x=>x.serial===detail.serial);if(d){d.slots=detail.slots;render();}});
  setInterval(()=>{
    if(document.hidden)return;
    if(M.expireKnownPorts()){M.save();render();}
    M.sample();
    if(location.hash!=='#repeater'||!openDetails.has('averages'))return;
    for(const el of body.querySelectorAll('[data-rp-mean]')){
      const [i,k]=el.dataset.rpMean.split('/').map(Number);
      el.textContent=mean(state().host,i,k);
    }
  },1000);
  window.addEventListener('hashchange',updateUsbMenu);
  document.addEventListener('firmware-update-readback',({detail})=>{
    if(detail.source!=='repeater')return;
    const i=devices.findIndex(d=>d.serial===detail.serial),s=state();
    if(i<0||s.nodes[i].access!=='legacy')return;
    s.nodes[i].access='ready';devices[i].fw=String(detail.version);
    if(s.scene==='legacy')s.scene='independent';
    s.notice=dev(i)+' 已更新固件，已重新读取中继角色。';M.save();render();
  });
  render();if(state().setup?.stage==='done')scheduleDone();
})();
