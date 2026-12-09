(() => {
  const root=document.getElementById('radio-workbench');
  const {receiverModel,esc,pad}=window.SlotViews;
  const devices=JSON.parse(document.getElementById('slot-samples').textContent).map(receiverModel);
  const history=JSON.parse(document.getElementById('rf-history').textContent);
  const metrics={
    loss:{label:'丢包率',unit:'%',rule:'在线槽位有效读数的均值'},
    signal:{label:'接收端信号',unit:'dBm',rule:'各槽位中最弱的有效信号'},
    rate:{label:'数据速率',unit:'kB/s',rule:'各槽位有效速率之和'},
  };
  const totalSeconds=120, step=6, lastIndex=totalSeconds/step;
  let receiver=devices.find(d=>d.slots.some(s=>s?.online)) || devices[0];
  let picked=receiver.slots.findIndex(s=>s?.online);
  if(picked<0) picked=0;
  let slotOnly=false,view='overlay',metric='loss',range=120,unit='s',style='line';
  const number=v=>{
    if(v==null || v==='') return null;
    const n=Number(String(v).replace('−','-'));
    return Number.isFinite(n)?n:null;
  };
  const name=s=>s?.nickname||s?.model||(s?'未知设备':'空槽');
  const option=(value,label)=>`<option value="${value}">${esc(label)}</option>`;
  const sections={single:'单接收器',separate:'分开展示',overlay:'同图对比'};
  root.innerHTML=`<section class="receiver rf-list"><header class="panel-toolbar"><h2>无线链路</h2>
    <label><input type="checkbox" id="rf-online">仅在线 <span class="rf-count"></span></label></header>
    <div class="rf-table-scroll"><table class="rf-table"><thead><tr>
    ${[['设备',''],['接收器 / 槽位',''],['状态',''],['轮询','次/s'],['丢包','%'],['重发','次/s'],['数据帧','帧/s'],['数据','kB/s'],['空中速率','kB/s'],['接收端 / 设备端','dBm']].map(([a,b])=>`<th>${a} <small>${b}</small></th>`).join('')}
    </tr></thead><tbody></tbody></table></div></section>
    <section class="receiver rf-chart-panel"><header class="rf-chart-head"><h2>链路趋势</h2><div class="rf-segments" role="group" aria-label="图表布局">
    ${Object.entries(sections).map(([key,title])=>`<button type="button" data-rf-view="${key}">${title}</button>`).join('')}</div></header>
    <div class="rf-controls"><div class="rf-metrics" role="group" aria-label="指标">
    ${Object.entries(metrics).map(([key,m])=>`<button type="button" data-rf-metric="${key}">${m.label}</button>`).join('')}</div>
    <div class="rf-selects"><label>图形 <select id="rf-style">${option('line','折线')+option('area','面积')+option('bar','柱状')}</select></label><label>范围 <select id="rf-range">${[30,60,120].map(n=>option(n,'最近 '+n+' 秒')).join('')}</select></label>
    <label>横轴 <select id="rf-unit">${option('s','秒')+option('min','分钟')}</select></label></div></div>
    <div class="rf-single-controls" hidden><label>接收器 <select id="rf-receiver">${devices.map(d=>option(d.serial,d.name+' · '+d.serial)).join('')}</select></label>
      <label>链路 <select id="rf-slot"></select></label></div><div class="rf-plots"></div></section>
    <section class="receiver rf-inspect" aria-label="选中槽位的读数"></section>`;
  const get=s=>root.querySelector(s);
  get('#rf-range').value=String(range);
  function links() {
    return devices.flatMap(d=>d.slots.map((s,i)=>({d,s,i})))
      .sort((a,b)=>(b.s?.online?2:b.s?1:0)-(a.s?.online?2:a.s?1:0));
  }
  function drawTable() {
    const all=links(),online=all.filter(l=>l.s?.online);
    const visible=get('#rf-online').checked?online:all;
    get('.rf-count').textContent=online.length+' / '+all.length;
    get('tbody').innerHTML=visible.map(({d,s,i})=>{
      const selected=d===receiver && i===picked,h=history[s?.['device-id']];
      const cells=s?.online?[h?.polls,s.loss,h?.retries,h?.frames,s.rate,h?.air>0?h.air:null,
        (s.signal??'—')+' / '+(s.deviceRssi??'—')]:Array(7).fill(null);
      return `<tr data-rf-device="${d.serial}" data-rf-index="${i}" class="${selected?'selected':''} ${!s?'rf-empty':''}">
        <td><button type="button" data-ui="surface" aria-pressed="${selected}" aria-label="查看${d.name} 槽位 ${pad(i)} ${esc(name(s))}">${esc(name(s))}</button></td>
        <td><i class="rf-key ${d===devices[0]?'a':'b'}"></i>${d.name} <code>/ ${pad(i)}</code></td>
        <td><span class="state ${s?.online?'on':''}">${!s?'空槽':s.online?'在线':'离线'}</span></td>
        ${cells.map(v=>`<td><code>${esc(v??'—')}</code></td>`).join('')}</tr>`;
    }).join('') || '<tr><td colspan="10" class="rf-none">当前没有在线槽位</td></tr>';
  }
  function sample(s,k) {
    if(!s) return null;
    if(k===lastIndex) return s.online?number(s[metric]):null;
    return number(history[s['device-id']]?.[metric]?.[k]);
  }
  function series(d) {
    const scoped=view==='single' && slotOnly;
    const slots=scoped?[d.slots[picked]]:d.slots;
    const values=[];
    for(let k=lastIndex-range/step;k<=lastIndex;k++) {
      const vs=slots.map(s=>sample(s,k)).filter(Number.isFinite);
      let value=null;
      if(vs.length) {
        const sum=vs.reduce((a,b)=>a+b,0);
        value=metric==='signal'?Math.min(...vs):metric==='rate'?sum:sum/vs.length;
      }
      values.push(value);
    }
    return {d,values,label:d.name+(scoped?' · 槽位 '+pad(picked):'')};
  }
  function plot(lines,low,high,title) {
    const m=metrics[metric],w=800,h=108;
    const fmt=v=>v===null?'暂无当前采样':Number(v.toFixed(2))+' '+m.unit;
    const traces=lines.map(({d,values},lineIndex)=>{
      const stride=w/(values.length-1);
      const points=values.map((v,k)=>v==null?null:[Number((k*stride).toFixed(2)),Number(((high-v)*h/(high-low)).toFixed(2))]);
      const segments=[];
      points.forEach((p,k)=>{if(p){if(!points[k-1]) segments.push([]);segments.at(-1).push(p);}});
      const pathOf=segment=>'M'+segment.map(p=>p.join(',')).join(' L');
      const path=segments.map(pathOf).join(' ');
      const fill=style==='area'?segments.map(seg=>pathOf(seg)+'V'+h+'H'+seg[0][0]+'Z').join(' '):'';
      // Mark each segment end, including a lone sample and the last value before disconnection.
      const ends=points.filter((p,k)=>p&&!points[k+1]);
      const bars=style==='bar'?points.map(p=>{
        if(!p) return '';
        const width=stride*.62/lines.length;
        const groupLeft=Math.max(0,Math.min(w-width*lines.length,p[0]-width*lines.length/2));
        const height=Math.max(1,h-p[1]);
        return `<rect x="${groupLeft+lineIndex*width}" y="${h-height}" width="${width*.9}" height="${height}"/>`;
      }).join(''):'';
      return `<g class="rf-ink-${devices.indexOf(d)}">${style==='bar'?bars:`
        ${fill?`<path class="rf-area" d="${fill}"/>`:''}${path?`<path d="${path}"/>`:''}${ends.map(([x,y])=>`<circle cx="${x}" cy="${y}" r="2.5"/>`).join('')}`}</g>`;
    }).join('');
    const hasData=lines.some(l=>l.values.some(Number.isFinite));
    const ticks=[0,.25,.5,.75,1].map(pos=>{
      if(pos===1) return '现在';
      return '−'+Number(((1-pos)*range/(unit==='s'?1:60)).toFixed(3))+(unit==='s'?' s':' min');
    });
    return `<figure class="rf-figure"><figcaption><b>${title}</b><span class="rf-legend">${lines.map(l=>`<span><i class="rf-stroke ${l.d===devices[0]?'a':'b'}"></i>${l.label} <code>${fmt(l.values.at(-1))}</code></span>`).join('')}</span></figcaption>
      <div class="rf-chart-body"><div class="rf-y"><span>${high}</span><span>${(high+low)/2}</span><span>${low}</span></div><div class="rf-grid">
      <svg viewBox="0 0 ${w} ${h}" preserveAspectRatio="none" role="img" aria-label="${esc(title)} · 最近 ${range} 秒 · ${lines.map(l=>l.label+' '+fmt(l.values.at(-1))).join('，')}">${traces}</svg>
      ${hasData?'':'<span class="rf-no-history">所选时段没有采样</span>'}</div></div>
      <div class="rf-x">${ticks.map(t=>'<span>'+t+'</span>').join('')}</div></figure>`;
  }
  function drawCharts() {
    for(const b of root.querySelectorAll('[data-rf-view]')) b.setAttribute('aria-pressed',String(b.dataset.rfView===view));
    for(const b of root.querySelectorAll('[data-rf-metric]')) b.setAttribute('aria-pressed',String(b.dataset.rfMetric===metric));
    get('.rf-single-controls').hidden=view!=='single';
    get('#rf-receiver').value=receiver.serial;
    get('#rf-slot').innerHTML=option('all','全部槽位汇总')+receiver.slots.map((s,i)=>option(i,pad(i)+' · '+name(s))).join('');
    get('#rf-slot').value=slotOnly?String(picked):'all';
    const lines=(view==='single'?[receiver]:devices).map(series);
    const peak=Math.max(0,...lines.flatMap(l=>l.values.filter(Number.isFinite)));
    const low=metric==='signal'?Math.min(-95,...lines.flatMap(l=>l.values.filter(Number.isFinite))):0;
    const high=metric==='signal'?Math.max(-35,...lines.flatMap(l=>l.values.filter(Number.isFinite))):
      metric==='rate'?Math.max(5,Math.ceil(peak/5)*5):Math.max(1,Math.ceil(peak));
    const title=metrics[metric].label+' / '+metrics[metric].unit;
    get('.rf-plots').innerHTML=(view==='separate'?lines.map(l=>plot([l],low,high,title)).join(''):plot(lines,low,high,title))+
      `<p class="rf-rule">${view==='single'&&slotOnly?'按物理槽位显示':metrics[metric].rule} · 缺少采样的时段留空</p>`;
  }
  function drawDetail() {
    const s=receiver.slots[picked],h=history[s?.['device-id']]||{};
    const title=`<header><h2>槽位读数</h2><span>${receiver.name} · ${pad(picked)} · ${esc(name(s))}</span><code>${esc(s?.['device-id']||'')}</code></header>`;
    if(!s?.online) {
      get('.rf-inspect').innerHTML=title+`<p class="rf-none">${s?'设备离线，暂无当前读数。':'空槽，尚未配对设备。'}</p>`;return;
    }
    const show=(n,units)=>n==null?'—':n+' '+units;
    const values=[['设备端信号',show(s.deviceRssi==='—'?null:s.deviceRssi,'dBm')],['最近响应',s.response],
      ['IMU',show(s['imu-hz'],'Hz')],['光学帧',show(s['light-hz'],'帧/s')],['应答损坏',show(h.crc,'次/s')],
      ['无应答',show(h.timeout,'次/s')],['设备漏收轮询',show(h.missed,'次')],['设备端损坏轮询',show(h.badPolls,'次')],
      ['接收器端丢弃',show(h.drops,'次/s')],['信号范围',h.signal?Math.min(...h.signal)+' 至 '+Math.max(...h.signal)+' dBm':'—'],
      ['饱和度',show(h.saturation,'%')],['设备端丢弃',show(h.deviceDrops,'次/s')],['应答丢弃',show(h.replyDrops,'次/s')],
      ['压缩节省',h.air>0 && number(s.rate)>0?Math.round(100*(1-h.air/number(s.rate)))+'%':'—'],['累计帧数',show(h.total,'帧')]];
    get('.rf-inspect').innerHTML=title+'<dl>'+values.map(([k,v])=>`<div><dt>${k}</dt><dd>${esc(v)}</dd></div>`).join('')+'</dl>';
  }
  function draw() {drawTable();drawCharts();drawDetail();}
  root.addEventListener('click',e=>{
    const row=e.target.closest('[data-rf-device]');
    if(row) {
      receiver=devices.find(d=>d.serial===row.dataset.rfDevice);picked=Number(row.dataset.rfIndex);
      slotOnly=true;view='single';draw();
      get('tr.selected button')?.focus({preventScroll:true});return;
    }
    const b=e.target.closest('button');
    if(b?.dataset.rfView && b.dataset.rfView!==view) {view=b.dataset.rfView;slotOnly=false;drawCharts();}
    if(b?.dataset.rfMetric) {metric=b.dataset.rfMetric;drawCharts();}
  });
  root.addEventListener('change',({target})=>{
    switch(target.id) {
      case 'rf-range': range=Number(target.value);break;
      case 'rf-unit': unit=target.value;break;
      case 'rf-style': style=target.value;break;
      case 'rf-receiver': receiver=devices.find(d=>d.serial===target.value);picked=Math.max(0,receiver.slots.findIndex(s=>s?.online));slotOnly=false;break;
      case 'rf-slot': slotOnly=target.value!=='all';if(slotOnly) picked=Number(target.value);break;
      case 'rf-online': {
        const first=links().find(l=>l.s?.online);
        if(target.checked && !receiver.slots[picked]?.online && first) {receiver=first.d;picked=first.i;}
        break;
      }
      default:return;
    }
    draw();
  });
  document.addEventListener('receiver-slots-changed',({detail})=>{
    const d=devices.find(d=>d.serial===detail.serial);
    if(d) {d.slots=detail.slots;draw();}
  });
  draw();
})();
