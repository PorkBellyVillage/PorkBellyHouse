// Local simulation. Both pages address the same receiver and physical slot.
(() => {
  const {esc,pad,receiverModel,slotList,slotMap,lossChart}=window.SlotViews;
  const devices=JSON.parse(document.getElementById('slot-samples').textContent).map(receiverModel);
  const namesKey='porkbellyhouse.mock-slot-names.v1';
  let known={};
  try {known=JSON.parse(localStorage.getItem(namesKey))||{};} catch { /* Session-only. */ }
  let nextDevice=1, timer;
  const results=new Map();
  const surface=WorkbenchUI.createDialog('slot-dialog-title','slot-dialog');
  const dialog=surface.element;
  let editing=null;

  function group(d,page) {
    return document.querySelector('[data-page="'+page+'"] [data-list-receiver="'+d.serial+'"]').closest('article');
  }
  function aggregates(d) {
    const paired=d.slots.filter(Boolean),live=paired.filter(s=>s.online);
    const measured=live.map(s=>parseFloat(s.loss)).filter(Number.isFinite);
    return {paired:paired.length,online:live.length,rate:live.reduce((sum,s)=>sum+(parseFloat(s.rate)||0),0),
      loss:measured.length?measured.reduce((a,b)=>a+b,0)/measured.length:null};
  }
  function render(d,changed=false) {
    const previous=results.get(d);
    if(previous && previous.message!==d.notice) {
      previous.cancel();
      results.delete(d);
    }
    const stats=aggregates(d);
    if(changed) {
      if(d.history.length) d.history[d.history.length-1]=stats.loss;
      else if(stats.loss!==null) d.history=[...Array(10).fill(null),stats.loss];
    }
    for(const page of ['overview','slots']) {
      const article=group(d,page),list=article.querySelector('.slot-list');
      const open=new Set([...list.querySelectorAll('.toggle[aria-expanded=true]')].map(b=>Number(b.dataset.index)));
      const free=list.dataset.showFree==='true';
      const x=list.scrollLeft;
      list.outerHTML=slotList(d,page,open,free);
      article.querySelector('.slot-list').scrollLeft=x;
      const pair=article.querySelector('.pair');
      pair.disabled=!d.pairing && stats.paired===d.capacity;
      pair.textContent=d.pairing?'停止配对':pair.disabled?'槽位已配满':'配对设备';
      pair.setAttribute('aria-label',d.name+' · '+pair.textContent);
      pair.setAttribute('aria-pressed',String(!!d.pairing));
      article.querySelector('.slot-map').outerHTML=slotMap(d);
      const note=article.querySelector('.pair-notice');
      note.hidden=!d.pairing && !d.notice;
      const target=d.pairing?.target;
      if(!results.has(d)) note.innerHTML=d.pairing?`<span>等待设备配对 · ${target==null?'首个空槽':'槽位 '+pad(target)} <b data-countdown></b></span><button data-slot-action="respond">模拟设备响应</button>`:esc(d.notice);
      if(page==='slots') {
        const all=article.querySelector('[data-slot-action="forget-all"]');
        all.hidden=!!d.pairing;
        all.disabled=!stats.paired;
        article.querySelector('.slot-count').textContent=stats.paired+' / '+d.capacity+' 已配对';
      } else {
        const metric=article.querySelectorAll('.metrics dd');
        metric[0].innerHTML=stats.online+' <small>/ '+d.capacity+'</small>';
        metric[1].textContent=stats.paired;
        metric[2].innerHTML=stats.rate.toFixed(1)+' <small>kB/s</small>';
        metric[2].classList.toggle('on',stats.online>0);
        metric[3].innerHTML=stats.loss===null?'—':stats.loss.toFixed(1)+' <small>%</small>';
        article.querySelector('.night-online').textContent=stats.online+' 台在线';
        article.querySelector('.trend').outerHTML=lossChart(d.history,d.name);
      }
    }
    const total=devices.map(aggregates);
    const counts=document.querySelectorAll('[data-page=overview] .page-head b');
    counts[1].textContent=total.reduce((a,s)=>a+s.paired,0);
    counts[2].textContent=total.reduce((a,s)=>a+s.online,0);
    if(d.pairing) showTime(d);
    document.dispatchEvent(new CustomEvent('receiver-slots-changed',{detail:{serial:d.serial,slots:d.slots}}));
  }
  function showTime(d) {
    const left=Math.max(0,Math.ceil((d.pairing.until-Date.now())/1000));
    for(const page of ['overview','slots']) group(d,page).querySelector('[data-countdown]').textContent=left+' 秒';
  }
  function finish(d,message,{changed=false,autoDismiss=false}={}) {
    d.pairing=null;d.notice=message;render(d,changed);
    if(!devices.some(r=>r.pairing)) {clearInterval(timer);timer=null;}
    if(autoDismiss) {
      const notes=['overview','slots'].map(page=>group(d,page).querySelector('.pair-notice'));
      const cancel=WorkbenchMotion.timedNotice(notes,()=>{
        results.delete(d);
        d.notice='';
        for(const note of notes) {note.hidden=true;note.replaceChildren();}
      });
      results.set(d,{message,cancel});
    }
  }
  function tick() {
    for(const d of devices) if(d.pairing) {
      if(Date.now()>=d.pairing.until) finish(d,'配对超时，未收到新设备。');
      else showTime(d);
    }
  }
  function start(d,target) {
    if(d.pairing) return;
    if(Number(d.fw)<4) target=null;
    if(target==null && !d.slots.includes(null)) return;
    d.pairing={target,until:Date.now()+60000};d.notice='';
    render(d);
    timer ||= setInterval(tick,500);
  }
  function respond(d) {
    tick();
    if(!d.pairing) return;
    const i=d.pairing.target ?? d.slots.indexOf(null);
    if(i<0) return finish(d,'配对未完成，当前没有空槽。');
    const suffix=(nextDevice++).toString(16).toUpperCase().padStart(4,'0');
    d.slots[i]={model:'VIVE Tracker 3.0',nickname:'',pairId:'F10000000000'+suffix,'device-id':'LHR-F001'+suffix,
      source:'来自固件',online:true,signal:'−58',deviceRssi:'−61',response:'5 ms',loss:'0.0',rate:'10.5','imu-hz':200,'light-hz':90};
    finish(d,'配对完成 · 槽位 '+pad(i)+' · '+d.slots[i]['device-id'],{changed:true,autoDismiss:true});
    document.dispatchEvent(new CustomEvent('receiver-paired',{detail:{serial:d.serial,index:i}}));
  }
  function editDialog(d,i,type) {
    const s=d.slots[i];
    const titles={more:'设备操作',replace:'替换配对设备',forget:'解除设备配对','forget-all':'解除全部配对'};
    const location=[d.name,d.serial];
    if(i!=null) location.push('槽位 '+pad(i));
    const device=s?esc(s.nickname||s.model||s.pairId):'';
    const message={replace:'新设备配对成功后，将替换此槽中的 '+device+'。',
      forget:'解除 '+device+' 后，需要重新配对才能再次连接。',
      'forget-all':'此接收器中的 '+d.slots.filter(Boolean).length+' 台设备都需要重新配对。'};
    const more=type==='more';
    editing={d,i,type,id:s?.pairId};
    dialog.innerHTML=`<form><p class="slot-location">${location.map(esc).join('　/　')}</p><h2 id="slot-dialog-title">${titles[type]}</h2>
      ${more?`<p>${esc(s.model)} · <code>${esc(s['device-id']||s.pairId)}</code></p>
        <label class="nickname-label">设备别名<input name="nickname" value="${esc(s.nickname)}" autocomplete="off" placeholder="${esc(s.model)}"></label>
        <small>${Number(d.fw)>=37?'别名写入接收器（模拟），按 Enter 保存。':'此固件使用本机别名，按 Enter 保存。'}</small>
        <div class="extra-actions"><button type="button" data-device-task="identify" ${s.online?'':'disabled'}>识别设备（读取名称）</button>
        <button type="button" data-device-task="off" ${s.online?'':'disabled'}>关闭设备电源</button></div>
        ${s.online?'':'<small>设备上线后可识别和关机。</small>'}`:`<p>${message[type]}</p>`}
      ${WorkbenchUI.dialogActions(more?'保存别名':type==='replace'?'开始替换':type==='forget'?'解除配对':'解除全部配对',{submit:true,danger:type.startsWith('forget')})}</form>`;
    surface.open();
  }
  function closeThen(callback) {
    const {d,i,type}=editing;
    surface.close(callback?'ok':'cancel',()=>{
      callback();
      const article=group(d,'slots');
      const selector='[data-slot-action="'+type+'"]'+(i!=null?'[data-index="'+i+'"]':'');
      const btn=article.querySelector(selector);
      (btn&&!btn.disabled&&!btn.hidden?btn:article.querySelector('.pair:not(:disabled),.toggle'))?.focus({preventScroll:true});
    });
  }
  dialog.addEventListener('close',()=>{if(!dialog.open) editing=null;});
  dialog.addEventListener('click',e=>{
    const task=e.target.closest('[data-device-task]')?.dataset.deviceTask;
    if(!task||!editing) return;
    const {d,i,id}=editing,s=d.slots[i];
    if(!s?.online||s.pairId!==id) return closeThen();
    closeThen(()=>{
      if(task==='off') {s.online=false;d.notice='槽位 '+pad(i)+' · '+s.model+' 已关机，保留配对。';}
      else {s.source='来自配置';d.notice='已识别槽位 '+pad(i)+' · '+s.model+' · '+s['device-id'];}
      render(d,task==='off');
    });
  });
  dialog.addEventListener('submit',e=>{
    e.preventDefault();
    const {d,i,type,id}=editing,s=d.slots[i];
    if(i!=null&&(!s||s.pairId!==id)) return closeThen();
    if(type==='more') {
      const input=dialog.querySelector('input'),name=input.value.trim();
      if(new TextEncoder().encode(name).length>(Number(d.fw)>=37?59:63)) {
        input.setCustomValidity('别名过长，请缩短后再保存。');input.reportValidity();return;
      }
      closeThen(()=>{s.nickname=name;known[s.pairId]=name;
        try{localStorage.setItem(namesKey,JSON.stringify(known));}catch{/* Session-only. */}
        d.notice='槽位 '+pad(i)+(name?' · 已保存别名 '+name:' · 已恢复设备名称');render(d);});
    } else if(type==='replace') closeThen(()=>start(d,i));
    else closeThen(()=>{
      if(type==='forget-all') {if(d.pairing) return;d.slots.fill(null);d.notice='已解除本接收器全部配对。';}
      else {d.slots[i]=null;d.notice='槽位 '+pad(i)+' 已解除配对。';}
      render(d,true);
    });
  });
  dialog.addEventListener('input',e=>e.target.setCustomValidity(''));
  document.addEventListener('click',e=>{
    const btn=e.target.closest('button[data-slot-action],button.pair');
    if(!btn||btn.disabled) return;
    const article=btn.closest('article'),serial=article?.querySelector('.slot-list')?.dataset.listReceiver;
    const d=devices.find(d=>d.serial===serial);
    if(!d) return;
    const action=btn.dataset.slotAction,i=btn.hasAttribute('data-index')?Number(btn.dataset.index):null;
    if(action==='respond') return respond(d);
    if(btn.matches('.pair')) return d.pairing?finish(d,'配对已停止。',{autoDismiss:true}):start(d,null);
    if(action==='pair-slot') return start(d,i);
    editDialog(d,i,action);
  });
  for(const d of devices) {
    for(const s of d.slots) if(s) s.nickname=typeof known[s.pairId]==='string'?known[s.pairId]:'';
    for(const page of ['overview','slots']) {
      const article=group(d,page),head=article.querySelector('.receiver-head');
      head.insertAdjacentHTML('afterend','<div class="pair-notice" role="status" hidden></div>');
      if(page==='slots') {
        head.querySelector('.actions').insertAdjacentHTML('afterbegin','<span class="slot-count"></span>');
        head.querySelector('.actions').insertAdjacentHTML('beforeend','<button class="bulk-forget" data-tone="text" data-size="compact" data-slot-action="forget-all">解除全部配对</button>');
      }
    }
  }
  devices.forEach(d=>render(d));
})();
