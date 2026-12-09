// The study shares the full workbench and its mock data. Only the shell and comparison view vary.
const studyBody = document.body;
const studyVariants = ['A','B','C'];
const initialUrl = new URL(location.href);
if (!initialUrl.hash) history.replaceState(null, '', studyBody.classList.contains('night-app') ? '#overview' : '#channels');

const brand = document.querySelector('.brand');
const aside = document.querySelector('.workspace > aside');
const mobileBrand = brand.cloneNode(true);
mobileBrand.classList.add('mobile-brand');
document.querySelector('.app-head').prepend(mobileBrand);
aside.prepend(brand);
const crumb = document.querySelector('.app-name');
function updateStudyCrumb() {
  const link = [...document.querySelectorAll('.nav-item')].find(el => el.hash === location.hash);
  crumb.innerHTML = '<span>设备工作台</span><i>/</i><b>' + (link?.textContent || '信道') + '</b>';
}
updateStudyCrumb();
window.addEventListener('hashchange', updateStudyCrumb);

const connected = JSON.parse(document.getElementById('channel-samples').textContent);
const deviceList = document.createElement('section');
deviceList.className = 'attached';
deviceList.setAttribute('aria-label','已连接接收器');
deviceList.innerHTML = '<p>USB 已连接</p>' + connected.map((d,i)=>`<div><i class="device-dot d${i}"></i><span>${d.name}</span><code>${d.serial}</code></div>`).join('');
aside.append(deviceList);

// The device menu is also a direct path back to either expanded receiver.
const deviceMenu = document.createElement('details');
deviceMenu.className = 'night-devices';
deviceMenu.innerHTML = '<summary data-ui="button" data-size="compact"><i></i>已连接接收器 <b>'+connected.length+'</b></summary><div>'+connected.map((d,i)=>
  `<button data-ui="surface" type="button" data-jump="${d.serial}"><i class="device-dot d${i}"></i><span>${d.name}<small>${d.model}</small></span><code>${d.serial}</code></button>`).join('')+'</div>';
document.querySelector('.app-head').append(deviceMenu);
deviceMenu.addEventListener('click',event=>{
  const button=event.target.closest('[data-jump]');
  if(!button) return;
  deviceMenu.open=false;
  const focusReceiver=()=>{
    const heading=document.getElementById('receiver-'+button.dataset.jump);
    heading.tabIndex=-1;
    heading.focus({preventScroll:true});
    heading.closest('article').scrollIntoView({block:'nearest'});
  };
  if(location.hash==='#overview') focusReceiver();
  else {
    window.addEventListener('hashchange',focusReceiver,{once:true});
    location.hash='overview';
  }
});
document.addEventListener('click',event=>{if(!deviceMenu.contains(event.target)) deviceMenu.open=false;});
deviceMenu.addEventListener('keydown',event=>{
  if(event.key==='Escape') {deviceMenu.open=false;deviceMenu.querySelector('summary').focus();}
});

function applyStudyVariant(id,writeUrl) {
  const value=studyVariants.includes(id)?id:'A';
  studyBody.dataset.variant=value;
  document.documentElement.dataset.variant=value;
  document.querySelectorAll('.night-online').forEach(tag=>{tag.hidden=value!=='B';});
  document.querySelectorAll('button[data-variant]').forEach(el=>el.setAttribute('aria-pressed',String(el.dataset.variant===value)));
  if (writeUrl) {
    const url=new URL(location.href);url.searchParams.set('variant',value);
    try { history.replaceState(null,'',url); } catch { /* Local-file browsers can restrict query-string history writes. */ }
  }
  document.dispatchEvent(new Event('study-variant'));
}
document.querySelector('.study-switch')?.addEventListener('click',e=>{
  const button=e.target.closest('button[data-variant]');
  if (button) applyStudyVariant(button.dataset.variant,true);
});
applyStudyVariant(studyBody.classList.contains('night-app')?'B':initialUrl.searchParams.get('variant'),false);

function renderChannelStudy({devices,selected,keys,mhz,reading,textState,modeName,policyState}) {
  const val=(d,k)=>reading(d,k)===null?'—':reading(d,k)+'%';
  const num=k=>String(k).padStart(2,'0');
  const max=Math.max(60,Math.ceil(Math.max(...devices.flatMap(d=>keys.map(k=>reading(d,k)??0)))/20)*20);
  const pos=(d,k)=>(reading(d,k)??0)/max*100;
  const label=(k)=>mhz(k)+' MHz，'+devices.map(d=>d.name+' '+val(d,k)).join('，');
  const pick=(k,description=label(k))=>`data-ui="surface" type="button" data-pick="${k}" aria-pressed="${selected===k}" aria-label="${description}" title="${description}"`;
  const sectionHead=(name,info='')=>`<header class="study-heading"><h2>${name}</h2>${info?`<span>${info}</span>`:''}</header>`;
  const legend=()=>`<div class="plot-legend">${devices.map((d,i)=>`<span><i class="device-dot d${i}"></i>${d.name}</span>`).join('')}</div>`;
  function hopMatrix() {
    const symbols={'当前频点':'◆','参与跳频':'━','自适应暂停':'Ⅱ','分配区外':'·'};
    return `<section class="study-matrix">${sectionHead('跳频分布','◆ 当前　━ 工作　Ⅱ 暂停　· 区外')}
      <div class="hop-scroll"><div class="hop-grid"><span class="axis-unit">MHz</span>${keys.map(k=>`<button ${pick(k)}>${mhz(k)}</button>`).join('')}
      ${devices.map((d,i)=>`<span class="hop-name"><img width="38" height="31" src="../installer/icons/${i?'firmware-d':'receiver-b'}.svg" alt=""><span><b>${d.name}</b><small>${d.model}</small></span></span>${keys.map(k=>{
        const state=textState(d,k);
        return `<span class="hop-cell ${state==='当前频点'?'at':''} ${k===selected?'marked':''}" title="${d.name} · ${mhz(k)} MHz · ${state}" aria-label="${state}">${symbols[state]}</span>`;
      }).join('')}`).join('')}</div></div></section>`;
  }
  function reader() {
    const ruler=keys.map(k=>`<b style="--tick:${k}" class="${k===selected?'here':''}"></b>`).join('');
    const polar=(angle,r)=>[54+r*Math.cos(angle),47+r*Math.sin(angle)];
    const angle=k=>Math.PI*(1.13+1.74*k/15);
    const dialTicks=keys.map(k=>{
      const [x,y]=polar(angle(k),32), [x2,y2]=polar(angle(k),k%5===0?23:28);
      return `<line x1="${x}" y1="${y}" x2="${x2}" y2="${y2}"/>`;
    }).join('');
    const [nx,ny]=polar(angle(selected),24);
    const dial=`<svg class="readout-dial" viewBox="0 0 108 90" aria-hidden="true"><circle cx="54" cy="47" r="38" fill="none" stroke="currentColor" opacity=".28"/><g stroke="currentColor" stroke-width="1.5">${dialTicks}</g><path d="M54 47L${nx} ${ny}" stroke="currentColor" stroke-width="2.3"/><circle cx="54" cy="47" r="3" fill="currentColor"/></svg>`;
    return `<section class="study-reader"><div class="reader-top"><div class="reader-label"><h2>频点读数</h2><code>${num(selected+1)} / 16</code></div>
      <p class="big-freq">${mhz(selected)}<small> MHz</small></p>${dial}<div class="ruler" aria-hidden="true">${ruler}</div></div>
      <div class="reader-rows">${devices.map((d,i)=>`<div class="reader-device"><div><h3><i class="device-dot d${i}"></i>${d.name}</h3><code>${d.serial}</code></div><strong>${val(d,selected)}</strong>
        <small>${textState(d,selected)} · ${modeName(d)} · ${policyState(d,selected)}</small>
        </div>`).join('')}</div><div class="device-tools ch-reader-tools"><button type="button" data-action="edit">编辑 ${mhz(selected)} MHz 策略 ›</button><button type="button" data-open-tool="scan">射频扫描 ›</button></div></section>`;
  }
  function dots() {
    const ticks=[max,max*2/3,max/3,0].map(v=>'<span>'+Math.round(v)+'%</span>').join('');
    return `<section class="study-plot"><div class="plot-title">${sectionHead('频段占用率')}${legend()}</div>
      <div class="dot-layout"><div class="plot-ticks">${ticks}</div><div class="dot-scroll"><div class="dot-bars">${keys.map(k=>{
        const [a,b]=devices.map(d=>pos(d,k));
        return `<button ${pick(k)}><span class="dot-line" style="bottom:${Math.min(a,b)}%;height:${Math.abs(a-b)}%"></span>
          <i class="plot-dot d0" style="bottom:${a}%"></i><i class="plot-dot d1" style="bottom:${b}%"></i><em>${mhz(k)}</em></button>`;
      }).join('')}</div></div></div><p class="axis-caption">频率 / MHz</p></section>`;
  }
  function lanes() {
    function trace(d,i) {
      // Each short plateau represents one discrete channel. Missing samples leave a gap.
      const samples=keys.filter(k=>reading(d,k)!==null);
      const strokes=samples.map(k=>{
        const x=k*10, y=100-pos(d,k);
        const join=k>0 && reading(d,k-1)!==null ? 'M'+x+' '+(100-pos(d,k-1))+'V'+y : 'M'+x+' '+y;
        return join+'h10';
      }).join(' ');
      const areas=samples.map(k=>`M${k*10} 100v${-pos(d,k)}h10V100Z`).join(' ');
      return `<svg class="night-trace" viewBox="0 0 160 100" preserveAspectRatio="none" aria-hidden="true">
        <defs><linearGradient id="wave-${i}" x2="0" y2="1" gradientUnits="objectBoundingBox"><stop stop-color="currentColor" stop-opacity=".64"/><stop offset="1" stop-color="currentColor" stop-opacity=".10"/></linearGradient></defs>
        <path d="${areas}" fill="url(#wave-${i})"/><path d="${strokes}" fill="none" stroke="currentColor" stroke-width="2.2" vector-effect="non-scaling-stroke"/></svg>`;
    }
    return `<section class="lane-panel"><header class="night-panel-head"><div><span class="wave-glyph" aria-hidden="true">∿</span><h2>频谱对照</h2></div><span>信道占用率 · %</span></header>
      <div class="lane-graph"><div class="lane-inner">${devices.map((d,i)=>`<div class="scope-row scope-${i}"><div class="scope-id"><img alt="" src="../installer/icons/${i?'firmware-d':'receiver-b'}.svg"><div><h3><i class="device-dot d${i}"></i>${d.name}</h3><small>${d.model}</small></div></div>
        <div class="scope-scale"><span>${max}</span><span>${max/2}</span><span>0</span></div><div class="scope-plot">${trace(d,i)}${keys.map(k=>`<button ${pick(k)} data-scope="${i}">${k===selected?`<b>${val(d,k)}</b>`:''}</button>`).join('')}</div></div>`).join('')}
        <div class="scope-axis"><span>频率 / MHz</span><div>${keys.map(k=>`<span class="${k===selected?'picked':''}">${mhz(k)}</span>`).join('')}</div></div>
        <div class="scope-map"><header><h3>跳频分布</h3><span>◆ 当前　━ 工作　Ⅱ 暂停　· 区外</span></header>
        ${devices.map((d,i)=>`<div class="map-row"><strong><i class="device-dot d${i}"></i>${d.name}</strong><div>${keys.map(k=>{
          const state=textState(d,k);
          const symbol={'当前频点':'◆','参与跳频':'━','自适应暂停':'Ⅱ','分配区外':'·'}[state];
          return `<button ${pick(k,d.name+' · '+mhz(k)+' MHz · '+state)}><span class="map-symbol" data-state="${state}" aria-hidden="true">${symbol}</span></button>`;
        }).join('')}</div></div>`).join('')}</div></div></div></section>`;
  }
  function ledger() {
    const column=list=>`<div class="ledger-column"><div class="ledger-labels"><span>频率 / MHz</span><span>A</span><span>B</span></div>${list.map(k=>`<button ${pick(k)}><span class="ledger-freq">${mhz(k)}</span>
      <span class="ledger-bars">${devices.map((d,i)=>`<i class="d${i}" style="width:${(reading(d,k)??0)}%"></i>`).join('')}</span>
      <code>${val(devices[0],k)}</code><code>${val(devices[1],k)}</code></button>`).join('')}</div>`;
    return `<section class="ledger"><div class="plot-title">${sectionHead('频点占用率索引')}${legend()}</div><div class="ledger-spread">${column(keys.slice(0,8))}${column(keys.slice(8))}</div></section>`;
  }
  if (studyBody.dataset.variant==='B') {
    const step=(dir,k,symbol)=>`<button data-size="icon" type="button" data-step="${dir}" ${k<0 || k>=keys.length?'disabled':'data-pick="'+k+'"'} aria-label="${dir==='prev'?'上一个频点':'下一个频点'}">${symbol}</button>`;
    const steps='<div class="freq-step">'+step('prev',selected-1,'‹')+step('next',selected+1,'›')+'</div>';
    const inspector=reader().replace('<div class="ruler"',steps+'<div class="ruler"');
    return `<div class="night-study"><div class="night-instrument">${lanes()}${inspector}</div></div>`;
  }
  if (studyBody.dataset.variant==='C') return `<div class="paper-study"><div class="paper-spread">${reader()}${ledger()}</div>${hopMatrix()}</div>`;
  return `<div class="celadon-study"><div class="celadon-spread">${dots()}${reader()}</div>${hopMatrix()}</div>`;
}
