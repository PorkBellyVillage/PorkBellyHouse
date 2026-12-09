// Channel tools run entirely against the two local review fixtures.
(() => {
  const root=document.getElementById('channel-workbench');
  const M=ChannelSample, keys=M.hops;
  const devices=M.init(JSON.parse(document.getElementById('channel-samples').textContent));
  const storageKey='pbh-prototype/channels/v1';
  let config=M.fresh();
  // A first-time review opens with an inherited rule and a hand-tuned receiver.
  if (devices[1]) config.rules[devices[1].serial]={mode:'black',mask:1<<7};
  try {
    const saved=localStorage.getItem(storageKey);
    if (saved) config=M.validateConfig(JSON.parse(saved));
  } catch {}
  let draft=structuredClone(config), resetThresholds=false, editing=false;
  const automaticOverrides=new Set();
  const eligible=devices.filter(M.canPolicy);
  const checked=new Set(eligible.map(d=>d.serial));
  const initialDevice=devices.find(d=>d.online)||devices[0];
  let selected=(initialDevice.mhz-2404)/5, tab='compare', bin=4+5*selected;
  let timer=null;
  const tabs={compare:'频点对照',policy:'信道策略',scan:'射频扫描',debug:'连续诊断',tune:'跳频阈值'};
  const modeNames={auto:'跟随全局',black:'手动黑名单',white:'手动白名单'};
  const debugModes={hybrid:'混合 · 射频和丢包',passive:'仅跟踪丢包',rf:'连续射频扫描'};
  const bit=(mask,k)=>Boolean(mask&(1<<k));
  const disabled=value=>value?'disabled':'';
  const number=(v,digits=0)=>v==null?'—':Number(v).toFixed(digits);
  const pct=(v,digits=0)=>v==null?'—':number(v,digits)+'%';
  const mode=d=>config.rules[d.serial]?.mode||'auto';
  const mask=d=>M.allowed(config,d);
  const minimum=d=>Math.max(M.minAllowed(d),6);
  const adaptiveEnabled=(c,d)=>c.adaptive[d.serial]===true;
  const held=d=>d.adaptation?.held??0;
  const busyAt=(d,k)=>d.adaptation?.samples[k]?.busy??M.rfAt(d.scan,k)?.busy??null;
  const appliedState=(d,k)=>bit(held(d),k)?'动态暂避':bit(mask(d),k)?'允许':'屏蔽';
  function syncAdaptation() {
    for(const d of devices) {
      const base=mask(d), floor=Math.max(minimum(d),config.tuning.min);
      if(!adaptiveEnabled(config,d)||config.tuning.lock||!M.canPolicy(d)) {d.adaptation=null;continue;}
      if(d.adaptation?.base===base && d.adaptation.floor===floor) continue;
      d.adaptation={...M.newAdaptation(),base,floor,next:Date.now()+2000};
    }
  }
  const textState=(d,k)=>!bit(d.home,k)?'分配区外':!bit(d.measured,k)?'自适应暂停':M.mhz(k)===d.mhz?'当前频点':'参与跳频';
  const btn=(action,label,off=false,primary=false)=>`<button type="button" data-action="${action}" data-tone="${primary?'primary':'secondary'}" class="ch-btn ${primary?'primary':''}" ${disabled(off)}>${label}</button>`;
  const choices=(action,options,value,off=false)=>`<div class="ch-choice">${Object.entries(options).map(([id,label])=>`<button type="button" data-action="${action}" data-value="${id}" aria-pressed="${id===value}" ${disabled(off)}>${label}</button>`).join('')}</div>`;
  const title=(a,b='')=>`<header class="panel-toolbar"><h2>${a}</h2><span class="subtle">${b}</span></header>`;
  const definition=(pairs)=>`<dl class="ch-facts">${pairs.map(([a,b])=>`<div><dt>${a}</dt><dd>${b}</dd></div>`).join('')}</dl>`;
  function announce(msg) {root.querySelector('.ch-feedback').textContent=msg;}
  function persist(msg) {
    try {localStorage.setItem(storageKey,JSON.stringify(config));announce(msg);}
    catch {announce(msg+' · 本次预览有效');}
  }
  const pendingMask=d=>M.allowed(draft,d);
  const pendingMode=d=>draft.rules[d.serial]?.mode||'auto';
  function stageMask(d,next) {
    if (!M.canPolicy(d)||pendingMask(d)===next) return;
    if (pendingMode(d)==='auto') {
      M.setMode(draft,d,'black');
      automaticOverrides.add(d.serial);
    }
    M.setAllowed(draft,d,next);
    if (next===draft.global && automaticOverrides.delete(d.serial)) M.setMode(draft,d,'auto');
  }
  function restoreDraft() {
    draft=structuredClone(config);
    automaticOverrides.clear();
    resetThresholds=false;
  }
  function enterEditor() {
    if (editing) return;
    restoreDraft();
    checked.clear();
    for (const d of eligible) checked.add(d.serial);
    editing=true;
  }
  function differences() {
    const changed=devices.filter(d=>pendingMode(d)!==mode(d)||pendingMask(d)!==mask(d)||adaptiveEnabled(config,d)!==adaptiveEnabled(draft,d));
    const errors=eligible.filter(d=>M.count(pendingMask(d))<M.minAllowed(d));
    let bits=draft.global^config.global;
    for (const d of changed) bits|=pendingMask(d)^mask(d);
    // Reset may also remove a saved rule for a receiver that is unplugged.
    const dirty=draft.global!==config.global||resetThresholds||changed.length>0||
      Object.keys(config.rules).some(serial=>!draft.rules[serial]);
    return {changed,errors,bits,dirty};
  }
  const fw=d=>'0x'+d.fw.toString(16).toUpperCase().padStart(4,'0');
  function matrix() {
    return `<section class="receiver freq-matrix">${title('跳频分布','◆ 当前　━ 参与　Ⅱ 暂停　· 区外')}
      <div class="matrix-scroll"><table class="freq-table"><thead><tr><th>频率 MHz</th>${keys.map(k=>`<th data-pick="${k}" class="${k===selected?'chosen':''}"><button data-ui="surface" aria-pressed="${k===selected}" aria-label="查看 ${M.mhz(k)} MHz">${M.mhz(k)}</button></th>`).join('')}</tr></thead>
      <tbody>${devices.map(d=>`<tr><th scope="row">${d.name}<small>${M.count(d.measured)} / ${M.count(d.home)} 工作</small></th>${keys.map(k=>{
        const state=textState(d,k), symbol={'当前频点':'◆','参与跳频':'━','自适应暂停':'Ⅱ','分配区外':'·'}[state];
        return `<td data-pick="${k}" class="${k===selected?'chosen':''}" title="${d.name} · ${M.mhz(k)} MHz · ${state}"><span class="hop-state ${state==='当前频点'?'tuned':state==='参与跳频'?'in-hop':''}" aria-label="${state}">${symbol}</span></td>`;
      }).join('')}</tr>`).join('')}</tbody></table></div></section>`;
  }
  function compare() {
    if (typeof renderChannelStudy === 'function') {
      return renderChannelStudy({devices,selected,keys,mhz:M.mhz,reading:busyAt,textState,modeName:d=>modeNames[mode(d)],policyState:appliedState});
    }
    const maxBusy=Math.max(60,...devices.flatMap(d=>keys.map(k=>busyAt(d,k)??0)));
    return matrix()+`<div class="spectrum-workbench"><section class="receiver spectrum-panel">${title('频段占用率','两只接收器的最近采样')}
      <div class="spectrum-chart"><p class="bar-legend">${devices.map((d,i)=>`<span><i class="bar-${i}"></i>${d.name}</span>`).join('')}</p>
      <div class="scan-axis"><div class="scan-ticks"><span>${maxBusy}%</span><span>${maxBusy/2}%</span><span>0%</span></div><div class="scan-plot">
      ${keys.map(k=>`<button data-ui="surface" type="button" data-pick="${k}" class="scan-col ${k===selected?'chosen':''}" aria-pressed="${k===selected}" aria-label="查看 ${M.mhz(k)} MHz 占用率" title="${M.mhz(k)} MHz">${devices.map((d,i)=>`<i class="bar-${i}" style="height:${(busyAt(d,k)??0)/maxBusy*100}%"></i>`).join('')}</button>`).join('')}</div></div>
      <div class="scan-freq"><span>2404 MHz</span><span>2479 MHz</span></div></div></section>
      <section class="receiver frequency-reader"><div class="freq-number"><h2>选中频点</h2><strong>${M.mhz(selected)}</strong> MHz</div>
      ${devices.map(d=>`<div class="freq-device"><div class="freq-id"><h3>${d.name}</h3><code>${d.serial}</code></div>
        ${definition([['工作快照',textState(d,selected)],['采样占用率',pct(busyAt(d,selected))],['信道策略',modeNames[mode(d)]+' · '+appliedState(d,selected)]])}</div>`).join('')}<div class="ch-reader-tools">${btn('edit','编辑 '+M.mhz(selected)+' MHz 策略')}</div></section></div>`;
  }
  function lossChart(d) {
    const current=mask(d);
    return `<section class="receiver">${title('逐频点丢包','柱高为 2 秒丢包，横线为滚动峰值 · 纵轴 0–30%')}
      <div class="ch-horizontal"><div class="loss-chart">${keys.map(k=>{
        const s=d.stats[k], rf=M.rfAt(d.scan,k), blocked=!bit(current,k);
        const tag=blocked?'屏蔽':!bit(d.home,k)?'区外':!bit(d.measured,k)?'暂停':!d.online?'空闲':pct(s.current,1);
        return `<button data-ui="surface" type="button" data-pick="${k}" class="loss-hop ${k===selected?'chosen':''}" aria-pressed="${k===selected}" aria-label="查看 ${M.mhz(k)} MHz，${tag}" title="${M.mhz(k)} MHz · ${tag} · ${rf?M.grades[rf.grade]:'未扫描'}">
          <i class="congestion g${rf?.grade??'x'}"></i><span class="loss-well ${d.mhz===M.mhz(k)?'tuned':''}">${s.drops||s.seconds?'<b>•</b>':''}
          ${blocked?'<em>×</em>':`<i style="height:${Math.min(100,(s.current??0)/30*100)}%"></i>${s.samples&&s.peak?`<u style="bottom:${Math.min(96,s.peak/30*100)}%"></u>`:''}`}</span>
          <code>${M.mhz(k)}</code><small>${tag}</small></button>`;
      }).join('')}</div></div><p class="ch-note">工作 ${M.count(d.measured)} / 分配 ${M.count(d.home)} · 策略允许 ${M.count(current)} / 16 · ${d.online?'滚动窗口 '+d.sampleWindow+' 秒':'没有在线设备'} · 自适应暂停 ${M.count(d.home&~d.measured)} 个，本次会话 ${d.stats.reduce((n,x)=>n+x.drops,0)} 次</p>
      <p class="ch-note">顶部色带为拥塞等级，蓝框为当前频点，圆点表示曾自动暂停。选中频点可查看具体数值。</p></section>`;
  }

  const deviceColor=d=>devices.indexOf(d)%2?'var(--two,var(--blue))':'var(--one,var(--mint))';
  function deviceLabel(d) {
    return `<span class="ch-identity" style="--device:${deviceColor(d)}"><i></i>${d.name}</span>`;
  }
  function policyCell(d,k) {
    const serial=d?.serial||'global', current=d?mask(d):config.global, next=d?pendingMask(d):draft.global;
    const on=bit(next,k), changed=bit(current^next,k), inheriting=d && pendingMode(d)==='auto';
    const state=(d?.name||'全局默认')+' · '+M.mhz(k)+' MHz · '+(on?'允许':'屏蔽');
    if(!editing) {
      const paused=d && bit(held(d),k), label=paused?state+' · 动态暂避':state;
      return `<td class="${k===selected?'ch-column-on':''}" aria-label="${label}" title="${label}"><span class="ch-read-cell ${paused?'ch-held':on?'permitted':'blocked'}" aria-hidden="true">${paused?'Ⅱ':on?'✓':'×'}</span></td>`;
    }
    const label=state+'。'+
      (inheriting?'建立单独规则并':'')+(on?'屏蔽':'允许')+'此频点';
    return `<td class="${k===selected?'ch-column-on':''}"><button data-ui="surface" class="ch-cell ${on?'permitted':'blocked'} ${changed?'edited':''}"
      data-policy-cell="${serial}" data-k="${k}" aria-label="${label}" title="${label}" aria-pressed="${on}" ${disabled(d&&!M.canPolicy(d))}>${on?'✓':'×'}</button></td>`;
  }
  function devicePolicyRow(d) {
    return `<tr data-device="${d.serial}" class="ch-device-row" style="--device:${deviceColor(d)}"><th scope="row">
      ${editing?`<label class="ch-row-name"><input type="checkbox" data-check="${d.serial}" ${checked.has(d.serial)?'checked':''} ${disabled(!M.canPolicy(d))}>${deviceLabel(d)}</label>`:deviceLabel(d)}
      <small>${editing?'基础允许':'可用'} ${M.count(editing?pendingMask(d):mask(d)&~held(d))} / 16</small></th>
      ${keys.map(k=>policyCell(d,k)).join('')}</tr>`;
  }
  function policyModes() {
    const diff=differences();
    const controls=editing?btn('discard','取消编辑')+btn('apply','应用更改',!diff.dirty||diff.errors.length||M.count(draft.global)<5,true):btn('edit','编辑策略',false,true);
    return `<header class="panel-toolbar"><h2>${editing?'编辑信道策略':'信道策略'}</h2><div class="ch-choice">${controls}</div></header>
      <div class="ch-mode-strip"><h3>策略模式</h3><div class="ch-mode-devices">${devices.map(d=>{
        const m=pendingMode(d);
        const options=Object.entries(modeNames).map(([key,label])=>`<label><input type="radio" name="policy-mode-${d.serial}" data-mode="${d.serial}" value="${key}" data-value="${key}" ${m===key?'checked':''} ${disabled(!M.canPolicy(d))}><span>${label}</span></label>`).join('');
        const enabled=adaptiveEnabled(draft,d);
        const adaptStatus=!M.canPolicy(d)?'固件不支持':!enabled?'关闭':config.tuning.lock?'已锁定':'已开启';
        const toggle=editing?`<label class="ch-adapt-toggle"><input type="checkbox" data-adapt="${d.serial}" aria-label="${d.name}动态调优" ${enabled?'checked':''} ${disabled(!M.canPolicy(d))}>动态调优</label>`:
          `<span class="ch-adapt-status">动态调优 · ${adaptStatus}</span>`;
        return `<div class="ch-mode-device" data-device="${d.serial}">${deviceLabel(d)}${editing?`<div class="ch-mode-options" role="radiogroup" aria-label="${d.name}策略模式">${options}</div>`:`<strong>${modeNames[m]}</strong>`}${toggle}</div>`;
      }).join('')}</div>${editing?'<p class="ch-adapt-help">动态调优在基础规则允许的频点内避开持续干扰，环境恢复后自动重新启用。</p>':''}</div>`;
  }
  function previewBar() {
    const {changed,errors,bits,dirty}=differences(),badGlobal=M.count(draft.global)<5;
    const info=[];
    if (draft.global!==config.global) info.push('全局默认已修改');
    for (const d of changed) {
      if (mode(d)!==pendingMode(d)) {
        info.push(d.name+' → '+(pendingMode(d)==='auto'?'跟随全局':modeNames[pendingMode(d)]));
      }
      if (adaptiveEnabled(config,d)!==adaptiveEnabled(draft,d)) info.push(d.name+' · '+(adaptiveEnabled(draft,d)?'启用':'关闭')+'动态调优');
    }
    if (resetThresholds) info.push('重置全部策略与跳频阈值');
    if (badGlobal) info.push('全局默认至少保留 5 个频点');
    for (const d of errors) info.push(d.name+' 还需允许 '+(M.minAllowed(d)-M.count(pendingMask(d)))+' 个频点');
    if (!dirty) return '';
    const count=bits?' · '+M.count(bits)+' 个频点':'';
    return `<div class="ch-preview has-draft"><div><strong>待应用 · ${changed.length} 只接收器${count}</strong>
      ${info.length?`<small>${info.join('　·　')}</small>`:''}</div></div>`;
  }
  function adaptiveReadout() {
    const active=devices.filter(d=>adaptiveEnabled(config,d));
    if(editing||!active.length) return '';
    const rows=active.map(d=>{
      const s=d.adaptation, busy=d.scanJob||d.session, last=s?.events[0];
      const status=!s?'已暂停 · 使用基础规则':busy?'手动采集中 · 暂停调优采样':
        s.round?'第 '+s.round+' 次采样 · 暂避 '+M.count(s.held)+' 个频点':'等待首次采样';
      const eventText=e=>M.mhz(e.k)+' MHz · '+(e.restored?'恢复':'暂避')+' · '+(e.restored?'连续 4 次干扰较低':'连续 3 次干扰较高')+
        '，占用 '+pct(e.busy)+(e.loss==null?'':'，丢包 '+pct(e.loss,1));
      const reading=s?.samples[selected];
      return `<div class="ch-adapt-row" data-history-for="${d.serial}"><div>${deviceLabel(d)}<span>${status}</span></div>
        ${reading?`<small>${M.mhz(selected)} MHz · 最近调优采样：占用 ${pct(reading.busy)}${reading.loss==null?'':'，丢包 '+pct(reading.loss,1)}</small>`:''}
        ${last?`<details data-details="adapt-${d.serial}"><summary>${eventText(last)}</summary><ol>${s.events.map(e=>`<li><time>${new Date(e.at).toLocaleTimeString('zh-CN',{hour12:false})}</time> ${eventText(e)}</li>`).join('')}</ol></details>`:''}</div>`;
    }).join('');
    return `<div class="ch-adapt-live"><header><h3>动态调优</h3><small>模拟采样 · 每 2 秒</small></header><div class="ch-adapt-rows">${rows}</div></div>`;
  }
  function policy() {
    const all=eligible.length && checked.size===eligible.length;
    const freq=M.mhz(selected)+' MHz';
    const head=`<tr><th scope="col">频率 <small>MHz</small></th>${keys.map(k=>`<th scope="col" class="${selected===k?'ch-column-on':''}"><button data-ui="surface" data-pick="${k}" aria-pressed="${selected===k}" aria-label="查看 ${M.mhz(k)} MHz">${M.mhz(k)}</button></th>`).join('')}</tr>`;
    const levels=devices.map(d=>`<tr class="ch-level-row"><th scope="row">${deviceLabel(d)}<small>占用率 / %</small></th>${keys.map(k=>{
      const busy=busyAt(d,k);
      return `<td class="${k===selected?'ch-column-on':''}"><button data-ui="surface" class="ch-level" data-pick="${k}" aria-label="${d.name} ${M.mhz(k)} MHz 占用率 ${pct(busy)}" title="${textState(d,k)} · 丢包 ${pct(d.stats[k].current,1)}">
        <span>${busy??'—'}</span><i style="--level:${busy??0}%;--device:${deviceColor(d)}"></i></button></td>`;
    }).join('')}</tr>`).join('');
    const warnings=devices.flatMap(d=>{
      const msgs=[];
      if (!M.canPolicy(d)) msgs.push(fw(d)+' 固件不支持限制信道');
      else if (M.count(pendingMask(d))<M.minAllowed(d)) msgs.push(`只允许 ${M.count(pendingMask(d))} 个频点，至少需要 ${M.minAllowed(d)} 个`);
      if (pendingMode(d)==='white') for(const other of devices) {
        const overlap=M.count(pendingMask(d)&other.home);
        if(other!==d && overlap) msgs.push('白名单与 '+other.name+' 工作分配重叠 '+overlap+' 个频点');
      }
      return msgs.length?[`<p class="ch-note caution">${d.name} · ${msgs.join(' · ')}</p>`]:[];
    }).join('');
    return `<section class="receiver ch-policy-grid">${policyModes()}${adaptiveReadout()}
      <div class="matrix-scroll"><table class="ch-band-table"><thead>${head}</thead><tbody>${levels}
      <tr class="ch-global"><th scope="row"><b>全局默认</b><small>自动模式共用</small></th>${keys.map(k=>policyCell(null,k)).join('')}</tr>
      ${devices.map(devicePolicyRow).join('')}</tbody></table></div>
      ${editing?`<div class="ch-policy-tools"><label><input type="checkbox" data-check="all" ${all?'checked':''} ${disabled(!eligible.length)}>全选 (${checked.size}/${eligible.length})</label>
      <strong>${freq}</strong>${btn('batch-allow','允许所选',!checked.size)}${btn('batch-block','屏蔽所选',!checked.size)}
      <span>✓ 允许　× 屏蔽　<span class="ch-edited-key">描边</span> 待应用</span></div>`:`<div class="ch-policy-key">✓ 允许　× 屏蔽${devices.some(d=>adaptiveEnabled(config,d))?'　Ⅱ 动态暂避':''}</div>`}${warnings}${editing?previewBar():''}</section>
      <section class="receiver ch-readings">${title(freq+' 读数','跳频位 #'+selected+' · '+M.wifi(selected))}
      <div class="ch-horizontal"><table class="ch-read-table"><thead><tr>${['接收器','工作状态','当前丢包','均值 / 峰值','自动暂停','上次扫描拥塞 / 占用','峰值 / 平均 RSSI'].map(h=>'<th>'+h+'</th>').join('')}</tr></thead><tbody>${devices.map(d=>{
        const s=d.stats[selected],rf=M.rfAt(d.scan,selected);
        return '<tr>'+[deviceLabel(d),textState(d,selected),pct(s.current,1),s.samples?pct(s.avg,1)+' / '+pct(s.peak):'—',s.drops+' 次 / '+s.seconds+' 秒',rf?M.grades[rf.grade]+' / '+pct(rf.busy):'—',rf?rf.peak+' / '+rf.avg+' dBm':'—'].map(v=>'<td>'+v+'</td>').join('')+'</tr>';
      }).join('')}</tbody></table></div></section>
      <details class="receiver ch-extra" data-details="loss"><summary>逐频点丢包与滚动统计</summary>${devices.map(d=>
        `<div data-device="${d.serial}"><div class="ch-tools">${deviceLabel(d)}${editing?btn('high-loss','屏蔽高丢包频点',!M.canPolicy(d)||!d.sampleWindow)+btn('reset-stats','重置本机统计',!d.sampleWindow&&!d.stats.some(x=>x.drops)):''}
        <small>丢包门槛 ${Math.max(4,config.tuning.bad)}% · 自动筛选至少保留 ${minimum(d)} 个</small></div>${lossChart(d)}</div>`).join('')}</details>
      ${editing?`<div class="ch-maintenance">${btn('batch-high-loss','按各机丢包筛选',!eligible.some(d=>checked.has(d.serial)&&d.sampleWindow))}${btn('allow-all','允许所选接收器的全部频点',!checked.size)}${btn('reset-all','重置全部策略与阈值')}</div>`:''}`;
  }
  function gradeText(list) {
    return M.grades.map((g,i)=>g+' '+list.filter(v=>v===i).length).join('　');
  }
  function scanStatus(d) {
    if (d.scanJob) return '扫描中 · '+d.scanJob.done+' / '+d.scanJob.total+' 轮';
    if (!d.scan) return '尚未扫描';
    return '最近扫描 '+Math.max(0,Math.floor((Date.now()-d.scan.at)/1000))+' 秒前 · '+d.scan.passes+' 轮';
  }
  function binText(d,i) {
    const b=d.scan?.bins[i];
    if (!b) return (2400+i)+' MHz · 无采样';
    return (2400+i)+' MHz · '+(d.scan.passes===1?'射频噪声 '+b.peak+' dBm':'峰值 '+b.peak+' dBm · 均值 '+b.avg+' dBm · 占用 '+b.busy+'%');
  }
  function scan(d) {
    const busy=!!(d.scanJob||d.session), data=d.scan;
    return `<section class="receiver">${title(deviceLabel(d),d.serial)}
      <div class="ch-tools">${btn('scan','快速扫描 · 1 轮',busy,true)}${btn('deep','深度扫描 · 12 轮',busy)}${btn('clean','预览清洁频点策略',!data||!M.canPolicy(d))}</div>
      <p class="ch-note"><span data-scan-status>${scanStatus(d)}</span>${d.session?' · 请先结束本机连续诊断':''}</p></section>
      ${data?`<section class="receiver">${title('频谱 · 2400–2480 MHz','1 MHz / 格')}
        <div class="ch-pad"><div class="sweep-scroll"><div class="sweep-inner"><div class="wifi-bands"><span>Wi-Fi 1</span><span>Wi-Fi 6</span><span>Wi-Fi 11</span></div>
        <div class="sweep-body"><div class="db-axis"><span>−40</span><span>−70</span><span>−100 dBm</span></div><div class="sweep-bins">${data.bins.map((b,i)=>{
          const k=(i-4)/5,hop=Number.isInteger(k)&&k>=0&&k<16;
          return `<button data-ui="surface" data-bin="${i}" aria-label="${binText(d,i)}" title="${binText(d,i)}" aria-pressed="${bin===i}" tabindex="${bin===i?'0':'-1'}"><i style="height:${(100+b.peak)/60*100}%"></i>${data.passes>1?`<b style="height:${(100+b.avg)/60*100}%"></b>`:''}${hop?`<small class="${!bit(mask(d),k)?'blocked':bit(d.measured,k)?'active':''}">▴</small>`:''}</button>`;
        }).join('')}</div></div><div class="sweep-labels">${Array.from({length:9},(_,i)=>'<span>'+(2400+10*i)+'</span>').join('')}</div></div></div>
        <p class="bin-info" data-bin-info>${binText(d,bin)}</p><p class="ch-note">${data.passes>1?'浅色为峰值，实色为平均值。':'柱高为单次噪声。'} 三角标出跳频位，蓝色为工作、灰色为未工作、红色为屏蔽。</p>
        <p class="ch-note">${gradeText(keys.map(k=>M.rfAt(data,k)?.grade))} · 自动选择至少保留 ${minimum(d)} 个频点。</p></div></section>`:''}`;
  }
  function reportText(d) {
    const r=d.report;
    return ['接收器 '+d.serial+' · '+debugModes[r.mode]+' · '+r.elapsed+' s · '+r.rfPasses+' 轮 RF · '+r.lossTicks+' s 跟踪',
      ...r.rows.map(x=>[M.mhz(x.k)+' MHz',M.wifi(x.k),x.grade==null?'无数据':M.grades[x.grade]+' '+x.score+'分',
        x.rf?'RF '+M.grades[x.rf.grade]+' '+x.rf.peak+'/'+x.rf.avg+' dBm '+pct(x.rf.busy):'RF —',
        x.samples?'丢包 '+pct(x.avg,1)+' / '+pct(x.peak)+'（'+x.samples+' 个样本）':'丢包 —',
        '自动暂停 '+x.drops+' 次 / '+x.seconds+' s', bit(mask(d),x.k)?'允许':'屏蔽'].join(' | '))].join('\n');
  }
  function sessionStatus(d) {
    const s=d.session;
    return s?'进行中 · '+s.elapsed+' 秒 · 射频 '+s.rfPasses+' 轮 · 跟踪采样 '+s.lossTicks+' 秒':d.report?'诊断已结束':'尚无诊断报告';
  }
  function report(d) {
    const r=d.report;
    if (!r) return '';
    const rows=[...r.rows];
    if (d.sort) rows.sort((a,b)=>Number(b.grade!==null)-Number(a.grade!==null)||b.score-a.score||a.k-b.k);
    return `<section class="receiver">${title(d.name+' · 诊断报告',debugModes[r.mode]+' · '+r.elapsed+' 秒 · '+r.rfPasses+' 轮射频 · '+r.lossTicks+' 秒跟踪')}
        <p class="ch-note">${gradeText(rows.map(x=>x.grade))}　无数据 ${rows.filter(x=>x.grade===null).length}</p>
        <div class="ch-tools">${btn('recommend','预览策略建议',!M.canPolicy(d),true)}${btn('copy','复制摘要')}${btn('sort',d.sort?'排序：最差优先':'排序：按频率')}${btn('clear','清除报告')}</div>
        <div class="ch-horizontal"><table class="ch-report"><thead><tr>${['频点','Wi-Fi','射频拥塞 · 峰 / 均 / 占用','平均 / 峰值丢包','自动暂停','判定','策略操作'].map(x=>'<th>'+x+'</th>').join('')}</tr></thead>
        <tbody>${rows.map(x=>`<tr data-report-k="${x.k}"><th scope="row">${M.mhz(x.k)} MHz</th><td>${M.wifi(x.k)}</td>
        <td>${x.rf?M.grades[x.rf.grade]+' · '+x.rf.peak+'/'+x.rf.avg+' dBm · '+pct(x.rf.busy):'—'}</td><td>${x.samples?pct(x.avg,1)+' / '+pct(x.peak):'—'}</td>
        <td>${x.drops||x.seconds?x.drops+' 次 / '+x.seconds+' s':'—'}</td><td>${x.grade==null?'无数据':M.grades[x.grade]+' · '+(x.grade<2?'保留':'建议屏蔽')}</td>
        <td><button class="ch-btn" data-row-toggle="${x.k}" ${disabled(!M.canPolicy(d))}>${bit(pendingMask(d),x.k)?'预览屏蔽':'预览允许'}</button></td></tr>`).join('')}</tbody></table></div></section>`;
  }
  function debug(d) {
    const s=d.session;
    return `<section class="receiver">${title(deviceLabel(d),d.serial)}
      <div class="ch-tools">${choices('diag-mode',debugModes,d.mode,!!s)}${s?btn('stop','停止并汇总',false,true):btn('start','开始诊断',!!d.scanJob,true)}</div>
      <p class="ch-note" data-diag-status>${sessionStatus(d)}</p>${d.scanJob?'<p class="ch-note">本机射频扫描完成后可开始诊断。</p>':''}
      ${d.mode==='passive'&&!d.online?'<p class="ch-note caution">没有在线设备。打开追踪器，或选择包含射频的模式。</p>':''}</section>`;
  }
  function tuning() {
    const t=config.tuning, supported=devices.some(M.canTune), locked=!supported||t.lock;
    const control=(key,name,min,max,value,note,suffix)=>`<label class="ch-control"><span>${name}<small>${note}</small></span><input type="range" data-param="${key}" min="${min}" max="${max}" value="${value}" ${disabled(locked)}><output>${key==='min'&&value===2?'默认 8 / 4':value+suffix}</output></label>`;
    return `<section class="receiver">${title('固件自适应跳频','全局阈值 · 支持 0x0034 及以上固件')}
      <div class="ch-pad"><p class="subtle">参数由所有支持调参的接收器共用。</p>
      ${!supported?`<p class="caution">当前接收器均使用固定阈值。</p>`:''}
      <label class="ch-switch"><input type="checkbox" data-param="lock" ${t.lock?'checked':''} ${disabled(!supported)}>锁定允许信道，暂停固件自动剔除</label>
      <label class="ch-switch"><input type="checkbox" data-param="quartile" ${t.quartile?'checked':''} ${disabled(locked)}>使用清洁信道基线（第 25 百分位，默认中位数）</label>
      ${control('bad','剔除阈值',2,25,t.bad,'高出基线的丢包百分点','%')}
      ${control('min','最少工作信道',2,16,t.min||2,'默认由固件选择 8 / 4，手动可选 3–16',' 个')}
      ${control('cutoff','全频段丢包门槛',10,50,t.cutoff,'达到门槛时暂停剔除，避免将遮挡误判为干扰','%')}
      ${btn('reset-tune','恢复默认阈值',!supported)}</div></section>
      <section class="receiver">${title('接收器读回','模拟设备回执')}<div class="ch-readbacks">${devices.map(d=>`<div><div class="ch-tools">${deviceLabel(d)}<code>${fw(d)}</code><span>${M.canTune(d)?'已生效':'固件不支持'}</span></div>${M.canTune(d)?definition([['剔除阈值','+'+t.bad+'%'],['最少工作信道',t.min||'固件默认'],['全频段门槛',pct(t.cutoff)],['基线',t.quartile?'第 25 百分位':'中位数'],['自动剔除',t.lock?'已暂停':'启用']]):'<p class="ch-note">此固件使用固定参数。</p>'}</div>`).join('')}</div></section>`;
  }

  function operations(kind) {
    const scanning=kind==='scan';
    const ready=devices.filter(d=>!d.scanJob&&!d.session);
    const batch=(a,label,off)=>`<button type="button" class="ch-btn" data-batch="${a}" ${disabled(off)}>${label}</button>`;
    const actions=scanning?batch('scan','全部单轮扫描',!ready.length)+batch('deep','全部深度扫描',!ready.length)+btn('batch-clean','预览各机选频策略',!eligible.some(d=>d.scan&&!d.scanJob&&!d.session)):
      batch('start','全部开始诊断',!ready.length)+batch('stop','全部停止并汇总',!devices.some(d=>d.session))+btn('batch-recommend','预览各机建议',!eligible.some(d=>d.report));
    const stats=scanning?`${devices.filter(d=>d.scanJob).length} 只扫描中`:`${devices.filter(d=>d.session).length} 只诊断中`;
    return `<div class="ch-all-tools"><div><h2>${scanning?'射频扫描':'连续诊断'}</h2><small>${stats}</small></div><div class="ch-choice">${actions}</div></div>
      <div class="ch-device-panels">${devices.map(d=>`<div class="ch-device-panel" data-device="${d.serial}" style="--device:${deviceColor(d)}">${scanning?scan(d):debug(d)}</div>`).join('')}</div>
      ${scanning?'':devices.filter(d=>d.report).map(d=>`<div data-device="${d.serial}">${report(d)}</div>`).join('')}`;
  }
  const deepLink=new URLSearchParams(location.search).get('channel');
  if(Object.hasOwn(tabs,deepLink)) tab=deepLink;
  root.innerHTML=`<div class="ch-command"><div class="ch-sections" role="group" aria-label="信道工具">${Object.entries(tabs).map(([id,name])=>`<button type="button" data-tab="${id}">${name}</button>`).join('')}</div></div>
    <div class="ch-feedback" role="status" aria-live="polite"></div><div class="ch-content diagnostics"></div>`;
  const content=root.querySelector('.ch-content');
  const views={compare,policy,scan:()=>operations('scan'),debug:()=>operations('debug'),tune:tuning};
  const deviceFor=el=>devices.find(d=>d.serial===el.closest('[data-device]')?.dataset.device);
  const opened=new Set();
  function render() {
    const old=document.activeElement;
    const field=content.contains(old)?['data-action','data-batch','data-param','data-bin','data-step','data-pick','data-row-toggle','data-policy-cell','data-mode','data-check','data-adapt','data-details'].find(a=>old.closest('['+a+']')):null;
    const control=field?old.closest('['+field+']'):null;
    const matchingControl=control?'['+field+'="'+control.getAttribute(field)+'"]'+['value','k'].filter(k=>control.hasAttribute('data-'+k)).map(k=>'[data-'+k+'="'+control.dataset[k]+'"]').join(''):null;
    const controlIndex=control?[...content.querySelectorAll(matchingControl)].indexOf(control):-1;
    const scrollAreas='.ch-horizontal,.matrix-scroll,.sweep-scroll,.lane-graph,.hop-scroll,.dot-scroll';
    const scrolls=[...content.querySelectorAll(scrollAreas)].map(e=>e.scrollLeft);
    for(const detail of content.querySelectorAll('[data-details]')) {
      if(detail.open) opened.add(detail.dataset.details);else opened.delete(detail.dataset.details);
    }
    content.innerHTML=views[tab]();
    if(tab!=='policy'&&differences().dirty) content.insertAdjacentHTML('afterbegin',`<div class="ch-pending-shortcut"><span>信道策略有待应用的更改</span><button data-open-tool="policy">查看草稿 ›</button></div>`);
    for(const detail of content.querySelectorAll('[data-details]')) detail.open=opened.has(detail.dataset.details);
    const all=content.querySelector('[data-check="all"]');
    if(all) all.indeterminate=checked.size>0 && checked.size<eligible.length;
    for (const b of root.querySelectorAll('[data-tab]')) b.setAttribute('aria-pressed',String(b.dataset.tab===tab));
    if (!document.hidden && (devices.some(d=>d.adaptation)||(tab==='scan' && location.hash==='#channels'))) schedule();
    content.querySelectorAll(scrollAreas).forEach((e,i)=>e.scrollLeft=scrolls[i]||0);
    if (control) {
      const candidates=[...content.querySelectorAll(matchingControl)];
      let next=candidates[controlIndex]||candidates[0];
      if(field==='data-step' && next?.disabled) next=content.querySelector('[data-step]:enabled');
      (next?.matches('button,input,select')?next:next?.querySelector('summary,button,input,select'))?.focus({preventScroll:true});
    }
  }
  function selectBin(i,focusDevice) {
    bin=i;
    for (const el of content.querySelectorAll('[data-bin]')) {
      const on=Number(el.dataset.bin)===bin;
      el.tabIndex=on?0:-1;el.setAttribute('aria-pressed',String(on));
      if (on && focusDevice && deviceFor(el)===focusDevice) el.focus();
    }
    for(const info of content.querySelectorAll('[data-bin-info]')) info.textContent=binText(deviceFor(info),i);
  }
  async function copyReport(d) {
    const text=reportText(d);
    try {
      if (!navigator.clipboard?.writeText) throw new Error();
      await navigator.clipboard.writeText(text);
      announce(d.name+'诊断摘要已复制。');
    } catch {
      const area=document.createElement('textarea');
      area.className='ch-copy';area.readOnly=true;area.value=text;
      area.setAttribute('aria-label','可复制的诊断摘要');content.append(area);area.focus();area.select();
      let copied=false;
      try {copied=document.execCommand('copy');} catch {}
      if (copied) {area.remove();announce('诊断摘要已复制。');}
      else announce('已选中报告全文，可按 Ctrl+C 复制。');
    }
  }

  function schedule() {
    if (timer!==null) return;
    timer=setInterval(()=>{
      const now=Date.now(),visible=location.hash==='#channels'&&!document.hidden;
      let repaint=false;
      for (const d of devices) {
        const s=d.adaptation;
        if(s && !document.hidden && now>=s.next) {
          if(d.scanJob||d.session) {
            s.bad.fill(0);s.good.fill(0);
          } else {
            const samples=M.adaptiveSample(d,s);
            M.observeChannels(s,samples,s.base,s.floor,now,d.home);
            if(tab==='compare'||(tab==='policy'&&!editing)) repaint=true;
          }
          s.next=now+2000;
        }
        if (d.scanJob && now>=d.scanJob.next) {
          const job=d.scanJob;
          job.done++;job.next=now+300;
          d.scan=M.addSweep(d,job.done===1?null:d.scan);
          if (job.done===job.total) {d.scanJob=null;repaint=true;}
          if (tab==='compare'||tab==='scan'||tab==='policy') repaint=true;
        }
        if (d.session && now>=d.session.next) {
          const before=d.scan;
          M.collect(d,config.tuning);d.session.next=now+1000;
          if (before!==d.scan && ['compare','policy','scan'].includes(tab)) repaint=true;
        }
      }
      if (visible && repaint) render();
      if (visible) {
        for(const node of content.querySelectorAll('[data-scan-status],[data-diag-status]')) {
          const d=deviceFor(node);
          const next=node.hasAttribute('data-scan-status')?scanStatus(d):sessionStatus(d);
          if (node.textContent!==next) node.textContent=next;
        }
      }
      if (!devices.some(d=>d.scanJob||d.session||(d.adaptation&&!document.hidden)) && !(visible && tab==='scan')) {clearInterval(timer);timer=null;}
    },180);
  }
  function runJob(d,a) {
    if (a==='stop') {
      if(!d.session) return false;
      M.finishSession(d);return true;
    }
    if(d.scanJob||d.session) return false;
    if(a==='start') {M.startSession(d);d.session.next=Date.now()+350;}
    else d.scanJob={total:a==='scan'?1:12,done:0,next:Date.now()+300};
    schedule();return true;
  }
  function batchJob(a,list) {
    const ran=list.filter(d=>runJob(d,a)),skipped=list.filter(d=>!ran.includes(d));
    const result=ran.length?ran.map(d=>d.name).join('、')+' · '+({scan:'已开始单轮扫描',deep:'已开始 12 轮扫描',start:'已开始诊断',stop:'已停止诊断'}[a]):'没有可执行的接收器';
    const empty=a==='stop'?ran.filter(d=>!d.report):[];
    announce(result+(skipped.length?'。已跳过 '+skipped.map(d=>d.name).join('、'):'')+
      (empty.length?'。'+empty.map(d=>d.name).join('、')+' 尚无有效样本':''));
  }
  function stageSuggestion(d,next) {
    if(next===pendingMask(d)) {announce(d.name+' · 建议与当前策略一致。');return;}
    enterEditor();stageMask(d,next);tab='policy';
    announce(d.name+' · 请核对高亮的策略更改，再应用。');
  }
  function changeAction(a,v,d) {
    const selectedDevices=eligible.filter(r=>checked.has(r.serial));
    switch (a) {
      case 'edit':enterEditor();tab='policy';announce('');break;
      case 'batch-clean': case 'batch-recommend': case 'batch-high-loss': {
        enterEditor();
        const candidates=a==='batch-high-loss'?selectedDevices:eligible;
        const processed=[];
        for (const r of candidates) {
          let next;
          if (a==='batch-clean' && r.scan && !r.scanJob && !r.session) next=M.cleanest(r);
          if (a==='batch-recommend' && r.report) next=M.recommended(r,pendingMask(r));
          if (a==='batch-high-loss' && r.sampleWindow) next=M.highLoss(r,pendingMask(r),config.tuning.bad);
          if (next===undefined) continue;
          stageMask(r,next);processed.push(r.name);
        }
        tab='policy';announce('已按各机采样生成预览 · '+processed.join('、'));break;
      }
      case 'batch-allow': case 'batch-block':
        for(const r of selectedDevices) stageMask(r,a==='batch-allow'?pendingMask(r)|(1<<selected):pendingMask(r)&~(1<<selected));
        announce(M.mhz(selected)+' MHz · '+selectedDevices.map(r=>r.name).join('、')+' · '+(a==='batch-allow'?'允许':'屏蔽'));break;
      case 'allow-all':
        for(const r of selectedDevices) stageMask(r,65535);
        announce('已预览所选接收器允许全部频点的结果。');break;
      case 'reset-all':
        draft=M.fresh();automaticOverrides.clear();resetThresholds=true;
        announce('预览恢复默认值，包含已保存的单机规则、全局策略与跳频阈值。');break;
      case 'apply': {
        const diff=differences();
        if(!diff.dirty||diff.errors.length||M.count(draft.global)<5) return;
        config={global:draft.global,rules:structuredClone(draft.rules),tuning:resetThresholds?M.defaults():config.tuning,adaptive:{...draft.adaptive}};
        syncAdaptation();
        restoreDraft();editing=false;persist('已应用信道策略');break;
      }
      case 'discard':restoreDraft();editing=false;announce('已取消编辑。');break;
      case 'reset-stats':
        d.sampleWindow=0;
        for (const s of d.stats) Object.assign(s,{avg:0,peak:0,samples:0,drops:0,seconds:0});
        announce(d.name+' · 滚动丢包与自动暂停历史已清空。');break;
      case 'high-loss':stageSuggestion(d,M.highLoss(d,pendingMask(d),config.tuning.bad));break;
      case 'clean':stageSuggestion(d,M.cleanest(d));break;
      case 'scan': case 'deep': case 'start': case 'stop':batchJob(a,[d]);break;
      case 'diag-mode':d.mode=v;break;
      case 'recommend':stageSuggestion(d,M.recommended(d,pendingMask(d)));break;
      case 'clear':d.report=null;announce(d.name+' · 已清除报告。');break;
      case 'sort':d.sort=!d.sort;break;
      case 'copy':void copyReport(d);return;
      case 'reset-tune':config.tuning=M.defaults();syncAdaptation();persist('已恢复全局跳频阈值。');break;
      default:return;
    }
    render();
    if(a==='edit') content.querySelector('[data-mode]:checked:not(:disabled)')?.focus({preventScroll:true});
    if(a==='apply'||a==='discard') content.querySelector('[data-action="edit"]')?.focus({preventScroll:true});
  }
  root.addEventListener('click',e=>{
    const el=e.target.closest('button,[data-pick]');
    if (!el||el.disabled) return;
    const d=deviceFor(el);
    if (el.dataset.openTool||el.dataset.tab) {
      tab=el.dataset.openTool||el.dataset.tab;announce('');render();
      if (el.dataset.openTool) root.querySelector('[data-tab="'+tab+'"]').focus({preventScroll:true});
      return;
    }
    const pick=el.closest('[data-pick]');
    if (pick) {selected=Number(pick.dataset.pick);bin=4+5*selected;render();return;}
    if (el.hasAttribute('data-bin')) {selectBin(Number(el.dataset.bin));return;}
    if (el.dataset.policyCell||el.hasAttribute('data-row-toggle')) {
      if(el.hasAttribute('data-row-toggle')) enterEditor();
      if(!editing) return;
      selected=Number(el.dataset.k??el.dataset.rowToggle);bin=4+5*selected;
      if (el.dataset.policyCell==='global') draft.global^=1<<selected;
      else stageMask(d,pendingMask(d)^(1<<selected));
      tab='policy';announce('');render();return;
    }
    if (el.dataset.batch) {batchJob(el.dataset.batch,devices);render();return;}
    if (el.dataset.action) changeAction(el.dataset.action,el.dataset.value,d);
  });
  root.addEventListener('change',e=>{
    const el=e.target;
    if(editing && el.dataset.adapt) {
      if(el.checked) draft.adaptive[el.dataset.adapt]=true;else delete draft.adaptive[el.dataset.adapt];
      announce('');render();return;
    }
    if(editing && el.dataset.check) {
      const group=el.dataset.check==='all'?eligible:[deviceFor(el)];
      for (const d of group) {if(el.checked) checked.add(d.serial);else checked.delete(d.serial);}
      render();return;
    }
    if(editing && el.dataset.mode) {
      const d=deviceFor(el);
      automaticOverrides.delete(d.serial);
      M.setMode(draft,d,el.value);announce('');render();return;
    }
    if (!el.dataset.param) return;
    let v=el.type==='checkbox'?el.checked:Number(el.value);
    if (el.dataset.param==='min'&&v===2) v=0;
    config.tuning[el.dataset.param]=v;syncAdaptation();persist('已更新全局跳频阈值，逐机读回见下方。');render();
  });
  root.addEventListener('input',e=>{
    const el=e.target;
    if (el.type==='range') el.nextElementSibling.textContent=el.dataset.param==='min'?(el.value==='2'?'默认 8 / 4':el.value+' 个'):el.value+'%';
  });
  root.addEventListener('keydown',e=>{
    const el=e.target.closest('[data-bin]');if (!el) return;
    const next={ArrowLeft:Math.max(0,bin-1),ArrowRight:Math.min(80,bin+1),Home:0,End:80}[e.key];
    if (next!==undefined) {e.preventDefault();selectBin(next,deviceFor(el));}
  });
  function resumeScanClock() {
    if (!document.hidden) render();
  }
  window.addEventListener('hashchange',resumeScanClock);
  document.addEventListener('visibilitychange',()=>{
    if(document.hidden) {
      for(const d of devices) if(d.adaptation) {d.adaptation.bad.fill(0);d.adaptation.good.fill(0);}
    } else resumeScanClock();
  });
  document.addEventListener('study-variant',()=>{if (tab==='compare') render();});
  document.addEventListener('receiver-slots-changed',({detail})=>{
    const receiver=devices.find(d=>d.serial===detail.serial);
    if(receiver) receiver.online=detail.slots.filter(s=>s?.online).length;
  });
  syncAdaptation();render();
})();
