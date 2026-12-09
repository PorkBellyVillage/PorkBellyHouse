(function(){
  const root=document.getElementById('firmware-workbench');
  const catalog=JSON.parse(document.getElementById('firmware-catalog').textContent);
  const sources=JSON.parse(document.getElementById('slot-samples').textContent);
  const {esc}=window.SlotViews;
  const scenes={
    normal:'双分区接收器', legacy:'旧设备 · HEX 与 UF2', sd:'SoftDevice 变体', index:'Valve Index 内置无线电',
    identify:'等待读取板型', missing:'缺包与未知变体', unknown:'未收录的板型', image:'镜像读取或校验失败',
    boot:'引导端口或磁盘超时', transfer:'固件传输失败', noanswer:'维护指令无应答'
  };
  const titles={bank:'USB 双分区更新',hex:'Nordic DFU 更新',uf2:'UF2 磁盘更新',index:'通过安装器更新',wait:'等待读取设备'};
  const pkgVersion=catalog.version;
  const storageKey='pbh-prototype/firmware/v1';
  const online=new Map(sources.map(d=>[d.serial,d.online]));
  const commands=new Map();
  const taskFor=d=>job?.serial===d.serial?job:commands.get(d.serial);
  let scene='normal',devices=[],job=null,intent=null,returnFocus=null,interrupted=null;
  const boardMatch=d=>catalog.boards.find(b=>b.id===d.id&&b.softdevice===d.sd);
  const family=d=>boardMatch(d)||catalog.boards.find(b=>b.id===d.id);
  const boardName=d=>family(d)?.display||(d.id<0?'板型待读取':`未知板型 #${d.id}`);
  const route=d=>d.id<0||d.waitReport?'wait':family(d)?.indexRadio?'index':d.bank?'bank':family(d)?.bootloader==='nordic_dfu'?'hex':'uf2';
  const bankName=bank=>bank===1?'A':'B';
  const code=n=>'0x'+Number(n).toString(16).toUpperCase();
  const exactZip=d=>boardMatch(d)?.name+'.zip';
  const targetBank=d=>bankName(3-d.bank);
  const entry=d=>route(d)==='bank'?'bank-'+targetBank(d).toLowerCase()+'.bin':'install.'+route(d);
  const record=(text,tone='')=>({text,tone});
  function fixture(which) {
    return sources.map((s,i)=>{
      const [,hours,minutes]=s.diagnostics.uptime.match(/(\d+) h (\d+) min/);
      const d={serial:s.serial,name:s.name,art:s.art,id:i===0?1:0,sd:false,fw:Number(s.fw),bank:i===0?1:2,
        bootTime:Date.now()-(Number(hours)*60+Number(minutes))*60000,reason:i===0?0:2,watchdog:true,joins:i===0?7:28,
        crashes:i===0?0:1,type:3,pc:0x18ac4,packageFound:true,fault:'',chosen:null,fileToken:0,filePending:false,notice:null};
      if(['legacy','boot','transfer'].includes(which)){d.bank=0;d.fw=32;d.sd=i===1;}
      if(which==='legacy'&&i===1)d.reason=0x10000;
      if(which==='sd'&&i===1)d.sd=true;
      if(which==='index'&&i===1){d.id=4;d.sd=true;d.bank=0;}
      if(which==='identify'){if(i===0)d.id=-1;else d.reason=1;}
      if(which==='unknown'){d.id=90+i;if(i===1)d.bank=0;}
      if(which==='missing'){if(i===0)d.packageFound=false;else{d.id=1;d.sd=true;}}
      if(which==='image')d.fault=i===0?'read':'verify';
      if(which==='boot')d.fault='timeout';
      if(which==='transfer')d.fault='transfer';
      if(which==='noanswer')d.fault='noanswer';
      return d;
    });
  }
  function save() {
    const snapshots=devices.map(({chosen,filePending,fileToken,...d})=>d);
    try{sessionStorage.setItem(storageKey,JSON.stringify({scene,devices:snapshots,interrupted:[...commands.keys(),...(job?[job.serial]:[])]}));}catch{}
  }
  function restore() {
    try {
      const saved=JSON.parse(sessionStorage.getItem(storageKey));
      if(saved&&(Object.hasOwn(scenes,saved.scene)||saved.scene==='external')&&saved.devices?.length===sources.length){
        scene=saved.scene;devices=fixture(scene).map((d,i)=>saved.devices[i]?.serial===d.serial?{...d,...saved.devices[i],chosen:null,filePending:false,fileToken:0}:d);
        interrupted=saved.interrupted;
        return;
      }
    }catch{}
    devices=fixture(scene);
  }
  restore();
  if(interrupted?.length){
    for(const d of devices.filter(x=>interrupted.includes(x.serial))){
      d.notice=record('预览已重新载入，上次操作未收到完成回执。请重新核对设备。','error');
    }
    save();
  }

  const page=root.closest('[data-page]');
  const toolbar=document.createElement('label');toolbar.className='fw-demo';
  toolbar.innerHTML=`模拟场景 <select aria-label="固件模拟场景">${Object.entries(scenes).map(([k,v])=>`<option value="${k}">${v}</option>`).join('')}<option value="external" hidden>来自旧固件入口</option></select>`;
  WorkbenchUI.headerTools(page, toolbar);
  const picker=toolbar.querySelector('select');
  root.innerHTML=`<section class="fw-inspect"><header><h2>运行诊断</h2><small>USB 设备回读</small></header><div class="fw-table"></div></section>
    <section class="fw-maintain"><h2>固件维护</h2><div class="fw-grid">${devices.map((d,i)=>`<article class="fw-unit fw-color-${i}" tabindex="-1" aria-labelledby="firmware-${d.serial}" data-unit="${d.serial}"></article>`).join('')}</div></section>`;
  const table=root.querySelector('.fw-table');
  const surface=WorkbenchUI.createDialog('fw-dialog-title','fw-dialog',root),dialog=surface.element;
  const bySerial=sn=>devices.find(d=>d.serial===sn);
  const article=d=>root.querySelector(`[data-unit="${d.serial}"]`);
  function btn(d,op,text,attrs=''){
    return `<button type="button" class="fw-button" data-fw="${op}" data-sn="${d.serial}" ${attrs}>${text}</button>`;
  }
  function reason(mask){
    if(mask===0)return '上电启动';
    if(mask&1)return '复位引脚';
    if(mask&4)return '软件复位';
    if(mask&2)return '看门狗';
    return code(mask);
  }
  function uptime(d){
    const s=Math.max(0,Math.floor((Date.now()-d.bootTime)/1000));
    return s>=3600?Math.floor(s/3600)+' 小时 '+Math.floor(s/60)%60+' 分':Math.floor(s/60)+' 分 '+s%60+' 秒';
  }
  function drawTable() {
    const rows=devices.map((d,i)=>{
      const reporting=d.id>=0&&!d.waitReport;
      const active=taskFor(d);
      return `<tr class="fw-color-${i}"><th scope="row"><div class="fw-identity"><img src="${esc(d.art)}" alt=""><div><b>${esc(d.name)}</b><code>${d.serial}</code></div></div></th>
        <td><b>${esc(boardName(d))}</b><small>${d.fw!=null&&reporting?'固件 '+d.fw:'版本待读取'}${reporting&&d.bank?' · 分区 '+bankName(d.bank):''}${reporting&&d.sd?' · SoftDevice':''}</small></td>
        <td><b ${reporting?`data-fw-uptime="${d.serial}"`:''}>${reporting?uptime(d):'—'}</b><small>${reporting?'看门狗'+(d.watchdog?'已启用':'未启用'):'等待诊断读数'}</small></td>
        <td><b>${reporting?reason(d.reason):'—'}</b><small>${reporting?'复位码 '+code(d.reason):''}</small></td>
        <td class="fw-joins">${reporting?d.joins:'—'}</td>
        <td>${!reporting?'—':d.crashes?`<b class="fw-abnormal">${d.crashes} 次</b><small>类型 ${d.type} · <code>0x${d.pc.toString(16).toUpperCase().padStart(8,'0')}</code></small>`:'无记录'}</td>
        <td><div class="fw-row-actions">${btn(d,'restart',active?.op==='restart'?'重启中…':'重启',active?'disabled':'')}${d.crashes&&reporting?btn(d,'clear',active?.op==='clear'?'清除中…':'清除记录',active?'disabled':''):''}</div></td></tr>
        ${d.notice?.diagnostic&&!active?`<tr class="fw-diag-result"><td colspan="7" role="status">${d.name} · ${esc(d.notice.text)}</td></tr>`:''}`;
    }).join('');
    table.innerHTML=`<table><thead><tr>${['接收器','板型 / 固件','运行时间','上次复位','收到入网请求','崩溃记录','维护操作'].map(s=>`<th scope="col">${s}</th>`).join('')}</tr></thead><tbody>${rows}</tbody></table>`;
  }
  function bankMap(d) {
    return `<div class="fw-banks" aria-label="运行分区 ${bankName(d.bank)}，目标分区 ${targetBank(d)}">${[1,2].map(n=>`<div class="${n===d.bank?'fw-running':'fw-target'}"><code>${bankName(n)}</code><div><strong>${n===d.bank?'运行中':'写入目标'}</strong><small>${n===d.bank?'当前分区':'备用分区'}</small></div></div>`).join('')}</div>`;
  }
  const fp=(label,value)=>`<div><dt>${label}</dt><dd>${value}</dd></div>`;
  function packageHint(d) {
    if(!boardMatch(d))return `未找到板型 #${d.id}${d.sd?'（SoftDevice）':''} 的匹配包。`;
    if(!d.packageFound)return `发行包的 firmwares/dongle/ 中缺少 ${exactZip(d)}。`;
    return '';
  }
  function allowed(d) {
    if(job||commands.has(d.serial)||d.filePending)return false;
    switch(route(d)){
      case 'bank':return !packageHint(d);
      case 'hex':case 'uf2':return !!d.chosen;
      default:return false;
    }
  }
  function flashBody(d,r) {
    if(r==='wait')return `<p class="fw-state">${d.waitReport?'文件传输已完成，等待设备报告新版本和分区。':'正在等待接收器报告板型与分区。'}</p>${btn(d,'read','模拟读取设备信息',taskFor(d)?'disabled':'')}`;
    if(r==='index'){
      if(document.getElementById('desk-queue'))return `<p class="fw-state">Valve Index 内置无线电由更新队列维护。</p>`;
      return `<p class="fw-state">Valve Index 的内置无线电由安装器维护。请在「接收器与工具」中选择「更新接收器」。</p><a class="fw-link" data-ui="button" href="../installer/index.html#rack/home/update-dongles">在安装器中定位「更新接收器」 ↗</a>`;
    }
    if(r==='bank'){
      const hint=packageHint(d);
      return bankMap(d)+`<dl class="fw-source">${fp('板型包',boardMatch(d)?`<code>${exactZip(d)}</code>`:'—')}${fp('下次写入镜像',`<code>${entry(d)}</code>`)}</dl>${hint?`<p class="fw-warning">${esc(hint)}</p>`:''}${!d.packageFound&&boardMatch(d)?btn(d,'restore-package','模拟补齐板型包',taskFor(d)?'disabled':''):''}`;
    }
    const accept='.'+r,source=boardMatch(d)?`从 <code>${exactZip(d)}</code> 选择 <code>${entry(d)}</code>`:`请选择为该板型构建的 ${accept} 文件`;
    return `<div class="fw-legacy"><p>${source}。</p>
      <div class="fw-file"><label class="fw-file-button" data-ui="button">选择文件<input type="file" data-fw-file="${d.serial}" aria-label="${d.name} 选择 ${accept} 固件文件" accept="${accept}" ${taskFor(d)?'disabled':''}></label><span>${d.filePending?'正在检查文件…':d.chosen?esc(d.chosen.name):'尚未选择文件'}</span></div>
      ${boardMatch(d)?btn(d,'sample','使用示例文件',taskFor(d)?'disabled':''):''}</div>`;
  }
  function status(d){
    const task=taskFor(d);
    if(task){
      const meter=task.percent==null?'':`<progress value="${task.percent}" max="100" aria-label="固件传输进度"></progress>`;
      return `<div class="fw-feedback fw-working" role="status"><span>${esc(task.message)}</span>${meter}</div>`;
    }
    if(!d.notice||d.notice.diagnostic)return '';
    return `<p class="fw-feedback ${d.notice.tone==='error'?'fw-warning':'fw-ok'}" role="status">${esc(d.notice.text)}</p>`;
  }
  function panel(d){
    const r=route(d),write=['bank','hex','uf2'].includes(r);
    const current=taskFor(d);
    const action=r==='bank'?(d.fw===pkgVersion?'重写至 ':'写入 ')+targetBank(d)+' 分区':'更新固件';
    return `<header class="fw-device"><div><b class="fw-dot"></b><h3 id="firmware-${d.serial}">${esc(d.name)}</h3><code>${d.serial}</code></div><small>${r==='bank'?'双分区':r==='hex'||r==='uf2'?'引导更新':r==='index'?'内置无线电':'待读取'}</small></header>
      <div class="fw-content"><h4>${titles[r]}</h4>${flashBody(d,r)}</div>
      ${status(d)}
      ${write?`<div class="fw-write"><span>${current?'等待设备回执':job?'等待 '+bySerial(job.serial).name+' 完成':r==='bank'&&!packageHint(d)?`包内固件 <b>${pkgVersion}</b>${d.fw===pkgVersion?' · 与当前同版':''}`:r!=='bank'&&d.chosen?d.chosen.sample?'示例文件已选择':'本地文件已选择':r==='bank'?'缺少可用固件包':'等待固件文件'}</span>
      ${btn(d,'update',current?'操作中…':action,`${allowed(d)?'':'disabled'} data-tone="primary" data-primary`)}</div>`:''}`;
  }
  function syncToolbar(){picker.value=scene;picker.disabled=!!job||commands.size>0||dialog.open;}
  function render(focus) {
    const active=document.activeElement;
    const previous=active?.dataset.fw&&active.dataset.sn?`[data-fw="${active.dataset.fw}"][data-sn="${active.dataset.sn}"]`:null;
    drawTable();for(const d of devices)repaint(d);
    syncToolbar();
    if(!dialog.open&&(focus||previous))root.querySelector(focus||previous)?.focus({preventScroll:true});
  }
  function repaint(d){
    article(d).innerHTML=panel(d);
    if(document.getElementById('desk-queue')){
      const state={serial:d.serial,version:d.fw,board:boardName(d),route:route(d),job:taskFor(d)?.message,notice:d.notice?.text};
      article(d).dataset.firmwareState=JSON.stringify(state);
      document.dispatchEvent(new CustomEvent('desktop-firmware-state',{detail:state}));
      article(d).insertAdjacentHTML('beforeend','<a class="desk-fw-link" href="#queue" data-queue-target="'+d.serial+'">查看这只接收器的更新队列 →</a>');
    }
  }
  function ask(d,op){
    if(taskFor(d)||(op==='update'&&!allowed(d)))return;
    const update=op==='update',r=route(d),clear=op==='clear';
    const targetVersion=r==='bank'||d.chosen?.sample?pkgVersion:null;
    const sameVersion=update&&targetVersion!=null&&d.fw===targetVersion;
    const name=update?(sameVersion?'重新写入同版固件':'更新固件'):clear?'清除崩溃记录':'重启接收器';
    returnFocus=`[data-fw="${op}"][data-sn="${d.serial}"]`;
    intent={op,d,r,bank:d.bank,file:d.chosen};
    const chosen=update?(r==='bank'?`${exactZip(d)} / ${entry(d)}`:d.chosen.name):null;
    const note=clear?`将清除 ${d.crashes} 条崩溃记录，包括最后一次的类型和地址。`:
      `这只接收器上的设备会短暂掉线${update?(r==='bank'?'，通常持续几秒':'，约 10 秒'):''}。当前有 ${online.get(d.serial)??0} 台在线。`;
    dialog.innerHTML=`<h2 id="fw-dialog-title">${name}</h2><p class="fw-confirm-target">${d.name} · ${esc(boardName(d))}<code>${d.serial}</code></p>
      ${update?`<dl class="fw-source">${fp('固件版本',d.fw+' → '+(targetVersion??'文件版本未知')+(sameVersion?'（同版）':''))}${fp('更新方式',titles[r])}${fp('写入文件',`<code>${esc(chosen)}</code>`)}${r==='bank'?fp('目标分区',targetBank(d)):''}</dl>`:''}
      <p>${note}</p>${WorkbenchUI.dialogActions(sameVersion?'重新写入固件 '+pkgVersion:'确认'+(update?'更新':clear?'清除':'重启'),{danger:clear})}`;
    surface.open(confirm);syncToolbar();
  }
  function finish(d,text,error=false){
    const op=taskFor(d)?.op;
    const diagnostic=commands.has(d.serial);
    if(job?.serial===d.serial)job=null;
    commands.delete(d.serial);d.notice={...record(text,error?'error':'ok'),diagnostic};save();
    const next=op==='clear'&&!d.crashes?'restart':op==='update'&&route(d)==='wait'?'read':op;
    const focus=location.hash==='#firmware'&&document.activeElement===document.body?`[data-fw="${next}"][data-sn="${d.serial}"]`:null;
    render(focus);
  }
  function rebootRead(d){
    d.bootTime=Date.now();d.reason=4;d.joins=0;
  }
  function reportUpdate(d){
    if(d.origin){
      document.dispatchEvent(new CustomEvent('firmware-update-readback',{detail:{source:d.origin,serial:d.serial,version:d.fw}}));
      delete d.origin;
    }
  }
  function startUpdate(d,r){
    const phases=r==='bank'?[
      ['读取板型包',null,'read'],['写入备用分区 · 25%',25,'begin'],['写入备用分区 · 70%',70,'transfer'],['校验备用分区',100,'verify'],['等待设备重启并回读',null,'reconnect']
    ]:[
      ['进入引导模式',null,'begin'],[r==='hex'?'等待新的 DFU 串口':'等待 UF2 更新磁盘',null,'timeout'],
      [r==='hex'?'发送固件 · 35%':'复制文件到 UF2 磁盘',r==='hex'?35:null,'transfer'],
      [r==='hex'?'发送固件 · 100%':'文件已复制，更新磁盘正在退出',r==='hex'?100:null,'sent'],['等待设备重启并回读',null,'reconnect']
    ];
    const errors={read:`无法从 ${exactZip(d)} 读取 ${entry(d)}，请检查包内镜像。`,begin:'接收器未开始更新，可重试。',
      transfer:r==='uf2'?'复制失败，更新磁盘仍已挂载。请检查文件后重试。':'固件传输失败，请检查 USB 连接后重试。',
      verify:'新镜像校验失败，运行分区未切换。',timeout:r==='hex'?'未发现新的 DFU 串口。可按接收器 RESET 键后重试。':'未发现更新磁盘。若磁盘已出现但未挂载，可挂载后手动复制 UF2 文件。'};
    let step=0;
    function advance(){
      if(step===phases.length){
        const known=r==='bank'||d.chosen?.sample;
        rebootRead(d);
        if(known){d.fw=pkgVersion;d.bank=r==='bank'?3-d.bank:1;reportUpdate(d);}
        else {d.fw=null;d.bank=0;d.waitReport=true;}
        d.chosen=null;
        finish(d,known?`已重连并读回固件 ${d.fw}，运行分区 ${bankName(d.bank)}。`:'已完成模拟传输。所选文件的版本需由设备回报。');
        return;
      }
      const [message,percent,at]=phases[step++];
      Object.assign(job,{message,percent});repaint(d);
      setTimeout(()=>{
        if(d.fault===at||d.fault==='noanswer'&&at==='begin'){
          d.fault='';finish(d,errors[at]||'接收器无应答，请重试。',true);return;
        }
        advance();
      },500);
    }
    job={serial:d.serial,op:'update',message:'准备更新',percent:null};d.notice=null;save();render();advance();
  }
  function confirm(){
    const current=intent;if(!current)return;
    intent=null;const {d,op,r,bank,file}=current;
    if(!devices.includes(d))return;
    if(op==='update'){
      if(!allowed(d)||route(d)!==r||d.bank!==bank||d.chosen!==file){d.notice=record('目标或固件文件已变化，请重新核对。','error');render();return;}
      startUpdate(d,r);return;
    }
    if(taskFor(d)||op==='clear'&&!d.crashes)return;
    commands.set(d.serial,{op,percent:null,message:op==='clear'?'正在清除崩溃记录':'正在重启，等待 USB 重连'});save();render();
    setTimeout(()=>{
      if(d.fault==='noanswer'){d.fault='';finish(d,'接收器未应答，操作未确认。可重试。',true);return;}
      if(op==='clear'){d.crashes=0;d.type=0;d.pc=0;finish(d,'已读回，崩溃记录为空。');}
      else{rebootRead(d);finish(d,'已重新连接，上次复位为软件复位。');}
    },700);
  }
  function hexError(text){
    let upper=0,lo=Infinity,hi=0;
    for(const [i,input] of text.split(/\r?\n/).entries()){
      const line=input.trim();if(!line)continue;
      const invalid='HEX 第 '+(i+1)+' 行格式或校验和有误。';
      if(!/^:(?:[0-9a-f]{2}){5,260}$/i.test(line))return invalid;
      const bytes=line.slice(1).match(/../g).map(v=>parseInt(v,16));
      const [length,high,low,type]=bytes;
      if(bytes.length!==length+5||bytes.reduce((sum,b)=>sum+b,0)%256)return invalid;
      if(type===1)break;
      if(type===2||type===4){
        if(length!==2)return invalid;
        upper=(bytes[4]*256+bytes[5])*(type===2?16:65536);
      }
      if(type===0&&length){
        const address=upper+high*256+low;
        lo=Math.min(lo,address);hi=Math.max(hi,address+length);
      }
    }
    if(lo!==0x1000||hi>0xDA000)return 'HEX 地址范围与该接收器不符，请重新选择 install.hex。';
    return '';
  }
  async function chooseFile(d,file){
    if(!file||taskFor(d))return;
    const r=route(d),token=++d.fileToken;
    d.chosen=null;d.notice=null;d.filePending=true;repaint(d);
    let problem='';
    try{
      if(!file.name.toLowerCase().endsWith('.'+r)||file.size===0)problem='请选择可读取的非空 .'+r+' 文件。';
      else if(r==='hex')problem=hexError(await file.text());
      else await file.slice(0,1).arrayBuffer();
    }catch{problem='无法读取所选文件，请重新选择。';}
    if(!devices.includes(d)||d.fileToken!==token)return;
    d.filePending=false;
    if(problem)d.notice=record(problem,'error');else d.chosen={name:file.name,sample:false};
    repaint(d);article(d).querySelector('[data-fw-file]')?.focus({preventScroll:true});
  }
  root.addEventListener('change',e=>{
    if(e.target.matches('[data-fw-file]'))chooseFile(bySerial(e.target.dataset.fwFile),e.target.files[0]);
  });
  root.addEventListener('click',e=>{
    const b=e.target.closest('button[data-fw]');if(!b||b.disabled)return;
    const d=bySerial(b.dataset.sn);
    if(b.dataset.fw==='restore-package'&&!taskFor(d)){
      d.packageFound=true;d.notice=record('已检测到匹配的板型包。','ok');save();render();return;
    }
    if(b.dataset.fw==='sample'&&!taskFor(d)){
      d.fileToken++;d.filePending=false;d.chosen={name:entry(d),sample:true};d.notice=null;render();return;
    }
    if(b.dataset.fw==='read'&&!taskFor(d)){
      const base=fixture('normal').find(x=>x.serial===d.serial);
      if(d.id<0)d.id=base.id;
      d.waitReport=false;d.fw=pkgVersion;if(!d.bank)d.bank=1;reportUpdate(d);
      d.notice=record('已读取模拟板型、固件版本与当前分区。','ok');save();render();return;
    }
    if(['update','restart','clear'].includes(b.dataset.fw)&&!taskFor(d))ask(d,b.dataset.fw);
  });
  dialog.addEventListener('close',()=>{
    if(dialog.open)return;
    intent=null;syncToolbar();if(!page.hidden&&returnFocus&&!job)root.querySelector(returnFocus)?.focus({preventScroll:true});
  });
  toolbar.addEventListener('change',()=>{
    if(job||commands.size||dialog.open||!Object.hasOwn(scenes,picker.value))return;
    scene=picker.value;devices=fixture(scene);save();render();
  });
  document.addEventListener('receiver-slots-changed',({detail})=>online.set(detail.serial,detail.slots.filter(s=>s?.online).length));
  document.addEventListener('desktop-index-updated',({detail})=>{
    const d=bySerial(detail.serial);
    if(d&&route(d)==='index'){d.fw=pkgVersion;d.notice=record('内置无线电已重连并回读固件 '+pkgVersion,'ok');save();render();}
  });
  document.addEventListener('firmware-legacy-target',({detail})=>{
    const i=devices.findIndex(d=>d.serial===detail.serial);
    if(i<0||job||commands.size||dialog.open)return;
    scene='external';devices[i]=fixture('legacy')[i];devices[i].origin=detail.source;save();render();
  });
  let uptimeTimer;
  function watchUptime(){
    clearInterval(uptimeTimer);
    if(document.hidden||location.hash!=='#firmware')return;
    const tick=()=>table.querySelectorAll('[data-fw-uptime]').forEach(el=>{
      const value=uptime(bySerial(el.dataset.fwUptime));
      if(el.textContent!==value)el.textContent=value;
    });
    tick();uptimeTimer=setInterval(tick,1000);
  }
  window.addEventListener('hashchange',watchUptime);
  document.addEventListener('visibilitychange',watchUptime);
  render();
  watchUptime();
})();
