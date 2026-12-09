(() => {
  const {receivers,button,facts,go}=window.DesktopDemo;
  const {esc,pad}=window.SlotViews;
  const $=q=>document.querySelector(q), all=q=>[...document.querySelectorAll(q)];
  const connected=()=>window.DesktopDemo.connected;
  const link=(key,text,attrs='')=>`<a data-ui="button" class="desk-btn" href="#${key}" ${attrs}>${text}</a>`;
  const panel=(title,inside)=>`<article class="desk-panel"><h2>${title}</h2>${inside}</article>`;
  const selector=(list,value)=>list.map(([v,t])=>`<option value="${esc(v)}" ${v===value?'selected':''}>${esc(t)}</option>`).join('');

  const repairCases = new Map(RepairScenarios.cases.map(item => [item.id,item]));
  let repair='idle', percent=-1, repairTimer, installed=true, steamPath=$('[data-steam-path]').textContent;
  function fitTrack(list) {
    const items = [...list.children];
    const style = getComputedStyle(list);
    const width = list.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight);
    if (width <= 0 || !items.length) return;
    const rows = Math.ceil(items.length / Math.max(1, Math.floor(width / 105)));
    for (let r = 0; r < rows; r++) {
      const first = Math.floor(r * items.length / rows);
      const count = Math.floor((r + 1) * items.length / rows) - first;
      for (let col = 0; col < count; col++) {
        const item = items[first + col];
        item.style.flexBasis = (100 / count) + '%';
        item.style.setProperty('--position', count === 1 ? 0.5 : col / (count - 1));
        item.classList.toggle('row-start', col === 0);
        item.classList.toggle('row-end', col === count - 1);
      }
    }
  }
  const trackResize = new ResizeObserver(entries => entries.forEach(({target}) => fitTrack(target)));
  function drawRepair(){
    const item = repairCases.get(repair);
    const host = $('#desk-repair');
    const identity = host.querySelector('.task-identity');
    const restoreFocus = host === document.activeElement || host.contains(document.activeElement);
    const track = RepairScenarios.stages.map((name,i) => {
      const done = i < item.stage || repair === 'success';
      return `<li class="${done?'done':''}" ${i===item.stage?'aria-current="step"':''}><span class="step-node"><i aria-hidden="true">${done?'✓':i+1}</i><span>${name}</span></span></li>`;
    }).join('');
    const title = repair === 'ready' ? '安装驱动' : item.title;
    const detail = repair === 'success' ? '已读回 PorkBellyHouse v1.0.5。' : item.description;
    const checks = item.stage === 1 ? '<ul class="desk-process">'+['steam.exe','steamwebhelper.exe'].map(name =>
      `<li><span aria-hidden="true">${['closed','recheck'].includes(repair)?'✓':'▤'}</span><code>${name}</code></li>`).join('')+'</ul>' :
      '<p class="desk-verified">'+esc(item.evidence[0])+'　'+esc(item.evidence[1])+'</p>';
    const commands = {blocked:'关闭占用程序',closed:'重新检查',ready:'开始安装',mismatch:'重新检查'};
    const action = repair === 'success' ? link('install','返回维护首页') :
      button('repair-next',commands[repair] || item.status,'data-tone="primary"'+(commands[repair]?'':' disabled'));
    trackResize.disconnect();
    $('#desk-repair').innerHTML = `<article class="desk-steps"><ol>${track}</ol><div class="desk-install-body">
      <div class="desk-install-identity task-identity" data-kind="${item.kind}"><div class="task-art"><img src="../installer/icons/driver-c.svg" alt=""></div><div><strong>PorkBellyHouse</strong><small>目标版本 v1.0.5</small></div><div class="task-indicator"></div></div>
      <div class="current desk-install-task"><h2>${title}</h2><p>${detail}</p>${checks}<div class="desk-step-action">${action}</div></div></div></article>`;
    if(identity) host.querySelector('.task-identity').replaceWith(identity);
    renderRepairSignal(item);
    if(restoreFocus && location.hash==='#repair') {
      host.tabIndex=-1;
      (host.querySelector('.desk-step-action :is(button:enabled,a)') || host).focus({preventScroll:true});
    }
    const list = $('#desk-repair ol');
    fitTrack(list);
    trackResize.observe(list);
  }
  function syncInstall(){
    for(const el of all('[data-install-status]'))el.textContent=installed?'PorkBellyHouse 驱动 v1.0.5 已安装':'已恢复原厂 Lighthouse 驱动';
    const title=$('[href="#repair"] strong');if(title)title.textContent=installed?'重新安装驱动':'安装驱动';
    const h=$('[data-page="repair"] h1');h.textContent=installed?'重新安装驱动':'安装驱动';
    for(const el of all('[data-steam-path]'))el.textContent=steamPath;
  }
  let filter='',activeTask=null,waiting=[];
  const downstream=new Map();
  const currentFW=d=>JSON.parse($(`.fw-unit[data-unit="${d.serial}"]`).dataset.firmwareState);
  function jobRows(d){
    const list=d.slots.flatMap((s,i)=>s?[{key:'radio-'+s.pairId,title:s.nickname||s.model,kind:'槽位 '+pad(i)+' · 无线电',ready:s.online}]:[]);
    if(currentFW(d).route==='index')list.unshift({key:'index-'+d.serial,title:'Valve Index 内置无线电',kind:'头显无线电',ready:true});
    if(d===receivers[1])list.push({key:'relay-'+receivers[0].serial,title:'中继 R1 · 接收器 A',kind:'中继器固件',ready:true});
    return list;
  }
  function drawQueue(){
    const visible=receivers.filter(d=>!filter||d.serial===filter);
    const done=visible.flatMap(jobRows).filter(j=>downstream.get(j.key)==='已完成').length;
    const rows=visible.map(d=>{
      const fw=currentFW(d);
      return `<article class="desk-panel desk-queue-group"><header><img src="${d.art}" alt=""><div><h2>${d.name}</h2><code>${d.serial}</code></div></header><div class="desk-qrow"><div><b>${esc(fw.board||d.model)}</b><small>接收器本体 · USB</small></div><span>${!connected()?'未连接':esc(fw.job||fw.notice||('固件 '+(fw.version??'待回读')))}</span>${connected()?link('firmware','管理本体',`data-host="${d.serial}"`):''}</div>
      ${jobRows(d).map(j=>{const state=downstream.get(j.key),ready=connected()&&j.ready;
        return `<div class="desk-qrow"><div><b>${esc(j.title)}</b><small>${j.kind}</small></div><span class="${state==='已完成'?'desk-status':''}">${esc(state||(!connected()?'未连接':j.ready?'可更新':'等待设备开机'))}</span>${ready&&state!=='已完成'?button('update-child',activeTask===j.key?'更新中':'更新',`data-child="${j.key}" ${activeTask?'disabled':''}`):'<span></span>'}</div>`;}).join('')}</article>`;}).join('');
    const available=availableJobs();
    $('#desk-queue').innerHTML=`<div class="desk-toolbar"><label>接收器 <select id="desk-queue-filter">${selector([['','全部接收器'],...receivers.map(d=>[d.serial,d.name])],filter)}</select></label><div class="desk-toolbar-actions"><span>已完成 ${done} 项</span>${button('update-ready',activeTask?'队列运行中':`更新可用设备（${available.length}）`,activeTask||!available.length?'disabled':'')}</div></div><div class="desk-queue-list">${rows}</div>`;
  }
  function availableJobs(){
    return connected()?receivers.filter(d=>!filter||d.serial===filter).flatMap(jobRows).filter(j=>j.ready&&downstream.get(j.key)!=='已完成'):[];
  }
  function syncOverviewTasks(){
    for(const d of receivers){
      const card=$('#receiver-'+d.serial).closest('.receiver'), host=currentFW(d);
      const job=jobRows(d).find(j=>downstream.has(j.key)&&downstream.get(j.key)!=='已完成');
      const finished=jobRows(d).filter(j=>downstream.get(j.key)==='已完成').length;
      let a=card.querySelector('.desk-task-state');
      if(!job&&!finished&&!host.job&&!host.notice){a?.remove();continue;}
      if(!a){a=document.createElement('a');a.href='#queue';a.className='desk-task-state';a.dataset.queueTarget=d.serial;card.append(a);}
      a.textContent='固件维护 · '+(host.job|| (job?`${job.title} · ${downstream.get(job.key)}`:host.notice||`已完成 ${finished} 项`))+'　›';
    }
  }
  function updateChild(key){
    if(activeTask||!connected())return;
    const valid=receivers.some(d=>jobRows(d).some(j=>j.key===key&&j.ready));
    if(!valid){if(waiting.length)updateChild(waiting.shift());return;}
    activeTask=key;const phases=['正在发送','正在校验','已完成'];
    function step(i){
      const ready=connected()&&receivers.some(d=>jobRows(d).some(j=>j.key===key&&j.ready));
      downstream.set(key,ready?phases[i]:'已中断 · 可重试');
      if(!ready||i===2)activeTask=null;
      drawQueue();syncOverviewTasks();
      if(activeTask)setTimeout(()=>step(i+1),900);
      else {
        if(ready&&key.startsWith('index-'))document.dispatchEvent(new CustomEvent('desktop-index-updated',{detail:{serial:key.slice(6)}}));
        if(!connected())waiting=[];
        if(waiting.length)updateChild(waiting.shift());
      }
    }
    step(0);
  }
  for(const event of ['desktop-firmware-state','receiver-slots-changed','desktop-connection']){
    document.addEventListener(event,()=>{drawQueue();syncOverviewTasks();});
  }
  $('#desk-queue').addEventListener('change',e=>{if(e.target.id==='desk-queue-filter'){filter=e.target.value;drawQueue();$('#desk-queue-filter').focus();}});

  const bases=[{name:'基站 A',id:'LHB-38D142A8',channel:3,on:true},{name:'基站 B',id:'LHB-24E09BC1',channel:8,on:true}];
  function drawBases(){
    $('#desk-bases').innerHTML=`<div class="desk-base-list">${bases.map((b,i)=>`<article class="desk-panel"><header><span class="desk-device-id"><i class="desk-light ${b.on?'live':''}"></i>${b.on?'运行中':'待机'}</span><h2>${b.name}</h2><code>${b.id}</code></header>${facts([['类型','Lighthouse 2.0'],['信道',b.channel],['故障','无记录']])}<div class="desk-actions">${button('base-power',b.on?'进入待机':'唤醒基站',`data-base="${i}"`)}<a href="#room" class="desk-text">在地图中查看 ›</a></div></article>`).join('')}</div>`;
  }
  let calibrated=false;
  function drawRoom(){
    const active=bases.filter(b=>b.on).length,points=connected()?receivers.flatMap(d=>d.slots.filter(s=>s?.online)):[];
    const dots=points.map((s,i)=>{const x=168+i%3*70,y=132+Math.floor(i/3)*38;return `<circle cx="${x}" cy="${y}" r="5" fill="var(--two)"/><text x="${x+9}" y="${y+3}">${esc(s['short-name']||s.model)}</text>`;}).join('');
    $('#desk-room').innerHTML=`<div class="desk-map-layout"><figure class="desk-map"><svg viewBox="0 0 420 255" role="img" aria-label="房间平面示意图，${active} 个基站运行中"><defs><pattern id="roomGrid" width="24" height="24" patternUnits="userSpaceOnUse"><path d="M24 0H0V24" fill="none" stroke="var(--line)" stroke-width="1"/></pattern></defs><rect width="420" height="255" fill="url(#roomGrid)"/><path d="M66 44h281v163H66z" fill="var(--selected)" fill-opacity=".45" stroke="var(--blue)" stroke-dasharray="5 4"/>${bases.map((b,i)=>`<g transform="translate(${i?342:71},${i?202:49})"><rect x="-5" y="-5" width="10" height="10" rx="2" fill="${b.on?'var(--one)':'var(--soft)'}"/><text x="${i?-44:10}" y="4">${b.name}</text></g>`).join('')}${dots}</svg><figcaption><span>俯视图</span><span>活动范围　3.5 × 2.0 m</span></figcaption></figure>${panel('空间状态',facts([['运行基站',active+' / 2'],['在线设备',points.length],['地板高度',calibrated?'已重新校准':'0.00 m']])+button('calibrate','校准地板高度'))}</div>`;
  }
  let recording=false,markCount=0,clip='',captureMode='会话录制',playing=false;
  function drawCapture(){
    $('#desk-capture').innerHTML=panel('采集',`<div class="desk-toolbar"><label>来源 <select id="capture-mode" ${recording?'disabled':''}>${selector([['会话录制','驱动会话'],['原始 USB','原始 USB 数据']],captureMode)}</select></label><span>${recording?'录制中 · '+markCount+' 个标记':'就绪'}</span></div><div class="desk-actions">${button('record',recording?'结束并保存录制':'开始录制')}${recording?button('mark','添加时间标记'):''}</div>`)+panel('回放',`<div class="desk-toolbar"><span>${clip?esc(clip):'示例会话 · 双接收器'}</span>${button('play',playing?'结束回放':'回放记录')}</div>${playing?'<div class="desk-play"><span>00:00</span><input type="range" min="0" max="60" value="0" aria-label="回放时间"><output>0 秒</output></div>':''}`);
  }
  let tool='session';const toolState={session:false,analysis:false,visual:false};
  const toolList={session:['无头会话','lhsession','独立运行驱动，供其他客户端读取设备与房间状态。'],analysis:['录制分析','lhtool','读取录制的设备统计、事件和帧信息。'],visual:['三维回放','lhviz','使用录制文件打开独立的追踪可视化。']};
  function drawAdvanced(){
    const [name,exe,desc]=toolList[tool];
    $('#desk-advanced').innerHTML=`<div class="desk-split">${panel('工具',Object.entries(toolList).map(([k,[title,file]])=>`<button data-ui="surface" class="desk-choice" data-tool="${k}" aria-pressed="${tool===k}">${title}<code>${file}</code></button>`).join(''))}${panel(name,`<code>${exe}</code><p>${desc}</p>${button('run-tool',toolState[tool]?'结束任务':'启动任务')}<p role="status">${toolState[tool]?'模拟任务运行中':'尚未启动'}</p>`)}</div>`;
  }
  document.addEventListener('desktop-connection',drawRoom);
  document.addEventListener('receiver-slots-changed',drawRoom);
  const report=$('#desk-report');
  report.elements.source.innerHTML=selector([['','全部接收器'],...receivers.map(d=>[d.serial,d.name])],'');
  report.onsubmit=e=>{
    e.preventDefault();const source=report.elements.source.value;
    const events=all('[data-log-source]').filter(r=>!source||r.dataset.logSource===source).map(r=>[...r.cells].map(c=>c.textContent).join(' | '));
    const blob=new Blob(['PorkBellyHouse · 模拟诊断报告\n'+report.elements.period.value+'\n'+receivers.filter(d=>!source||d.serial===source).map(d=>d.name+' · '+d.serial+' · '+(connected()?'USB 已连接':'未连接')).join('\n')+'\n'+events.join('\n')],{type:'text/plain;charset=utf-8'});
    const url=URL.createObjectURL(blob),a=document.createElement('a');a.href=url;a.download='PorkBellyHouse-report.txt';a.click();setTimeout(()=>URL.revokeObjectURL(url),1000);
    report.querySelector('output').textContent='已导出报告 · '+events.length+' 条事件';
  };
  const confirmation=WorkbenchUI.createDialog('desk-prompt-title','desk-dialog');
  const prompt=confirmation.element;
  function ask(title,text,accept,fn,field=''){
    prompt.innerHTML=`<form method="dialog" class="desk-form"><h2 id="desk-prompt-title">${esc(title)}</h2><p>${esc(text)}</p>${field}${WorkbenchUI.dialogActions(accept,{submit:true})}</form>`;
    confirmation.open(()=>fn(prompt.querySelector('input')?.value));
  }
  function renderRepairSignal(item) {
    $('#desk-repair .task-identity').dataset.kind = item.kind;
    TaskProgress.render($('#desk-repair .task-indicator'),item.kind,item.status,percent);
  }
  function setRepair(id) {
    clearTimeout(repairTimer);
    repair=id;
    drawRepair();
  }
  function simulateCheck(check, result, delay=900) {
    setRepair(check);
    repairTimer=setTimeout(()=>setRepair(result),delay);
  }
  function installRepair() {
    if (repair !== 'ready') return;
    setRepair('backup');
    const record = 'PorkBellyHouse v1.0.5';
    let written = '';
    function writeChunk() {
      written += record.slice(written.length,written.length+Math.ceil(record.length/10));
      percent = Math.round(100*written.length/record.length);
      TaskProgress.update($('#desk-repair .task-indicator'),repairCases.get('writing').status,percent);
      repairTimer=setTimeout(()=>{
        if(written.length < record.length) {writeChunk();return;}
        setRepair('verify');
        repairTimer=setTimeout(()=>{
          if(written === record) {installed=true;syncInstall();setRepair('success');}
          else setRepair('mismatch');
        },900);
      },210);
    }
    repairTimer=setTimeout(()=>{percent=0;setRepair('writing');writeChunk();},750);
  }
  prompt.addEventListener('close',()=>{if(repair==='ready')renderRepairSignal(repairCases.get('ready'));});
  document.addEventListener('submit',e=>{
    const f=e.target.closest('[data-operation]');if(!f)return;e.preventDefault();
    const t=f.querySelector('button').textContent, target=f.elements.target?.value||'SteamVR';
    ask(t,target+' · '+([...f.querySelectorAll('select:not([name="target"])')].map(sel=>sel.value).join(' · ')||steamPath),'确认',()=>{
      if(f.dataset.operation==='uninstall'){installed=false;setRepair('idle');syncInstall();}
      f.querySelector('output').textContent='已完成 · '+target;
    });
  });
  document.addEventListener('change',e=>{
    if(e.target.id==='capture-mode')captureMode=e.target.value;
    const f=e.target.closest('[data-operation="flash"]');if(f){const file=f.querySelector('input[type="file"]');const local=f.querySelector('select:not([name])').selectedIndex===1;file.closest('label').hidden=!local;file.required=local;}
  });
  document.addEventListener('input',e=>{if(e.target.closest('.desk-play'))e.target.nextElementSibling.textContent=e.target.value+' 秒';});
  document.addEventListener('click',e=>{
    const a=e.target.closest('[data-queue-target],#desk-queue [data-host],[data-tool],[data-work]');
    if(!a)return;
    if(a.hasAttribute('data-queue-target')){filter=a.dataset.queueTarget;drawQueue();return;}
    if(a.dataset.host){e.preventDefault();go('firmware',()=>$(`.fw-unit[data-unit="${a.dataset.host}"]`));return;}
    if(a.dataset.tool){tool=a.dataset.tool;drawAdvanced();return;}
    switch(a.dataset.work){
      case 'repair-next':
        if(repair==='ready'){
          renderRepairSignal(repairCases.get('confirm'));
          const action=installed?'重新安装':'安装';
          ask('确认'+action+'驱动？','将在 '+steamPath+' 中部署 PorkBellyHouse 驱动 v1.0.5。','确认'+action,installRepair);
        }else if(repair==='blocked') simulateCheck('closing','closed');
        else if(repair==='closed') simulateCheck('recheck','ready');
        else if(repair==='mismatch') simulateCheck('detect','blocked');
        break;
      case 'path': ask('SteamVR 目录','输入本次预览使用的目录。','保存',v=>{if(v?.trim()){steamPath=v.trim();syncInstall();}},`<label>文件夹路径<input required value="${esc(steamPath)}"></label>`);break;
      case 'update-child': updateChild(a.dataset.child);break;
      case 'update-ready': if(!activeTask){waiting=availableJobs().map(j=>j.key);if(waiting.length)updateChild(waiting.shift());}break;
      case 'base-power': {const b=bases[Number(a.dataset.base)];b.on=!b.on;drawBases();drawRoom();break;}
      case 'calibrate':ask('校准地板高度','将追踪设备放在地面，确认后记录参考高度。','完成校准',()=>{calibrated=true;drawRoom();});break;
      case 'record':recording=!recording;if(recording)markCount=0;else clip=captureMode+' · '+markCount+' 个标记';drawCapture();break;
      case 'mark':markCount++;drawCapture();break;
      case 'play':playing=!playing;drawCapture();break;
      case 'run-tool':toolState[tool]=!toolState[tool];drawAdvanced();break;
    }
  });
  let repairVisible = false;
  function syncRepairRoute() {
    const visible = location.hash === '#repair';
    if (visible && !repairVisible && repair === 'idle') simulateCheck('detect','blocked');
    if (!visible && repairVisible && repair === 'success') setRepair('idle');
    repairVisible=visible;
  }
  window.addEventListener('hashchange',syncRepairRoute);

  for(const a of all('.desk-rack a[href="#queue"]'))a.addEventListener('click',()=>{filter='';drawQueue();});
  syncInstall();drawRepair();syncRepairRoute();drawQueue();syncOverviewTasks();drawBases();drawRoom();drawCapture();drawAdvanced();
})();
