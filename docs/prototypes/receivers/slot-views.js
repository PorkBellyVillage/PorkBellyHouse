// Shared by the offline page builder and the browser's simulated receiver session.
(() => {
  const pad = n => String(n).padStart(2,'0');
  const esc = value => String(value ?? '').replace(/[&<>"']/g, c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
  function receiverModel(d) {
    const slots = Array.from({length:d.capacity},(_,i)=>{
      const s=d.slots[i];
      return s ? {...s,pairId:d['pair-ids'][i],deviceRssi:d['device-rssi'][i],response:d['last-response'][i],
        source:s.source || (s.online?'来自驱动':'已记忆'), nickname:''} : null;
    });
    return {...d,slots,history:[...d.diagnostics['loss-history']],pairing:null,notice:''};
  }
  function slotMap(d) {
    const cells=d.slots.map((s,i)=>`<i class="${!s?'':s.online?'live':'paired'}" title="${pad(i)} · ${!s?'空槽':s.online?'在线':'已配对，离线'}"></i>`).join('');
    return `<span class="slot-map" role="img" aria-label="${d.capacity} 个槽位，已配对 ${d.slots.filter(Boolean).length}，在线 ${d.slots.filter(s=>s?.online).length}"><span>槽位</span>${cells}</span>`;
  }
  function signalLevel(s) {
    const r=Number(String(s.signal).replace('−','-'));
    return !s.online||!r?0:r>-55?4:r>-65?3:r>-78?2:1;
  }
  function slotList(d,scope,opened=new Set(),showFree=scope==='slots') {
    const manage=scope==='slots',cols=manage?8:7,uid=scope+'-'+d.serial;
    const action=(type,label,i,disabled=false)=>`<button type="button" data-tone="text" data-size="compact" data-slot-action="${type}" data-index="${i}" ${disabled?'disabled':''} aria-label="${d.name} 槽位 ${pad(i)} ${label}">${label}</button>`;
    const rows=[],empty=[];
    d.slots.forEach((s,i)=>{
      if(!s) {
        empty.push(`<tr><td>${pad(i)}</td><td colspan="${cols-(manage?2:1)}">空槽 · 未配对</td>${manage?`<td class="slot-tools">${action('pair-slot','配对到此槽',i,!!d.pairing)}</td>`:''}</tr>`);
        return;
      }
      const key='detail-'+uid+'-'+i,open=opened.has(i),level=signalLevel(s);
      const details=[['配对 ID',s.pairId],['设备端信号',s.online&&s.deviceRssi!=='—'?s.deviceRssi+' dBm':'—'],['最近响应',s.online?s.response:'—']];
      if(manage) {
        if(s.nickname) details.push(['型号',s.model]);
        details.push(['身份来源',s.source]);
        if(s.online) details.push(['接收信号',['未采样','弱','一般','良好','优'][level]],['IMU',s['imu-hz']!=null?s['imu-hz']+' Hz':'—'],['光学事件',s['light-hz']!=null?s['light-hz']+' 次/s':'—']);
        else details.push(['设备状态','已关机或超出范围']);
      }
      const bars=level?`<span class="signal-bars" aria-hidden="true">${[1,2,3,4].map(n=>`<i class="${n<=level?'lit':''}"></i>`).join('')}</span>`:'';
      const label=s.nickname||s.model||'未知设备';
      rows.push(`<tr class="slot ${open?'is-open':''}" data-slot>
        <td><button type="button" class="toggle" data-tone="text" data-size="compact" data-index="${i}" aria-controls="${key}" aria-expanded="${open}" aria-label="${d.name} 槽位 ${pad(i)} 详情">${pad(i)}<i></i></button></td>
        <th scope="row">${esc(label)}</th><td class="serial">${esc(s['device-id']||s.pairId)}</td>
        <td><span class="state ${s.online?'on':''}">${s.online?'在线':'离线'}</span></td><td class="reading">${bars}${esc(s.online?s.signal:'—')}</td>
        <td class="reading">${esc(s.online?s.loss:'—')}</td><td class="reading">${esc(s.online?s.rate:'—')}</td>
        ${manage?`<td class="slot-tools">${action('replace','替换',i,!!d.pairing)}${action('forget','解除',i)}${action('more','更多',i)}</td>`:''}</tr>
        <tr class="detail" id="${key}" ${open?'':'hidden'}><td colspan="${cols}"><div>${details.map(([k,v])=>`<span>${k} <b>${esc(v)}</b></span>`).join('')}</div></td></tr>`);
    });
    return `<div class="slot-list" data-list-receiver="${d.serial}" data-show-free="${showFree}"><table aria-label="${d.name}的槽位">
      <colgroup><col class="c-slot"><col><col class="c-id"><col class="c-status"><col class="c-signal"><col class="c-loss"><col class="c-rate">${manage?'<col class="c-tools">':''}</colgroup>
      <thead><tr><th>槽位</th><th>设备</th><th>设备序列号</th><th>状态</th><th>信号 <small>dBm</small></th><th>丢包 <small>%</small></th><th>数据 <small>kB/s</small></th>${manage?'<th>操作</th>':''}</tr></thead>
      <tbody>${rows.join('')||`<tr><td colspan="${cols}" class="no-paired">当前没有已配对设备</td></tr>`}</tbody>
      <tbody class="empty" id="empty-${uid}" ${showFree?'':'hidden'}>${empty.join('')}</tbody></table>
      ${empty.length?`<button type="button" class="empty-toggle" data-tone="text" data-size="compact" aria-expanded="${showFree}" aria-controls="empty-${uid}" data-count="${empty.length}">${showFree?'收起':'显示'} ${empty.length} 个空槽 <i></i></button>`:''}</div>`;
  }
  function lossChart(samples,name) {
    const valid=samples.filter(Number.isFinite), max=Math.max(1,Math.ceil(Math.max(0,...valid)));
    const points=samples.map((v,i)=>Number.isFinite(v)?[4+232*i/Math.max(1,samples.length-1),44-40*v/max]:null);
    const path=points.map((p,i)=>p?(points[i-1]?'L':'M')+p.map(v=>v.toFixed(2)).join(','):'').join(' ');
    const end=points.at(-1),current=samples.at(-1);
    return `<figure class="trend ${valid.length?'live':'idle'}" aria-label="${name}最近 60 秒射频丢包率，${end?'当前 '+current.toFixed(1)+'%':'当前无采样'}">
      <figcaption><span>射频丢包率 · 60 秒</span><span class="scale">0–${max}%</span></figcaption>
      ${valid.length?`<svg viewBox="0 0 240 48" preserveAspectRatio="none" aria-hidden="true"><path class="grid" d="M4 4H236 M4 24H236 M4 44H236"/><path class="trace" d="${path}"/>${end?`<circle cx="${end[0]}" cy="${end[1]}" r="2.4"/>`:''}</svg>`:'<div class="trend-empty">暂无丢包率采样</div>'}
      <div class="times"><span>−60 s</span><span>现在</span></div></figure>`;
  }
  const api={esc,pad,receiverModel,slotMap,slotList,lossChart};
  if(typeof module==='object'&&module.exports) module.exports=api;
  else window.SlotViews=api;
})();
