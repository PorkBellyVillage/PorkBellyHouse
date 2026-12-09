(() => {
  const $ = sel => document.querySelector(sel);
  const all = sel => [...document.querySelectorAll(sel)];
  const {esc, pad, receiverModel} = window.SlotViews;
  const receivers = JSON.parse($('#slot-samples').textContent).map(receiverModel);
  const activePage = () => $('main > [data-page]:not([hidden])');
  const groupButtons = all('.desk-section');
  const narrowNav = matchMedia('(max-width:760px)');
  const memory = new Map(), scroll = new Map();
  let previous = '', selectedId = '', origin = null, focusAfter = null, connected = true;
  const keyOf = s => s['device-id'] || s.pairId;
  const button = (name,title,attrs='')=>`<button type="button" class="desk-btn" data-work="${name}" ${attrs}>${title}</button>`;
  const facts = pairs=>`<dl class="desk-facts">${pairs.map(([k,v])=>`<div><dt>${k}</dt><dd>${esc(v)}</dd></div>`).join('')}</dl>`;
  const devices = () => connected ? receivers.flatMap(d=>d.slots.flatMap((s,i)=>s?[{s,d,i}]:[])):[];

  function setGroups(id) {
    for(const b of groupButtons){
      const open=b.closest('[data-group]').dataset.group===id;
      b.setAttribute('aria-expanded',open);
      const fold=document.getElementById(b.getAttribute('aria-controls'));
      if(!open && fold.contains(document.activeElement)) b.focus({preventScroll:true});
      fold.inert=!open;
    }
  }
  function mobileNav(open) {
    const toggle=$('.desk-mobile'), nav=$('#desk-nav');
    toggle.setAttribute('aria-expanded',String(open));
    nav.classList.toggle('desk-nav-open',open);
    if(narrowNav.matches && !open && nav.contains(document.activeElement)) toggle.focus({preventScroll:true});
    nav.inert=narrowNav.matches&&!open;
  }
  function syncRoute(){
    const section=activePage(), page=section.dataset.page, parent=section.dataset.parentPage||page;
    const navLink=$(`#desk-nav .nav-item[href="#${parent}"]`);
    const group=navLink?.closest('[data-group]')?.dataset.group;
    setGroups(group);
    if(navLink)navLink.setAttribute('aria-current','page');
    if(group)memory.set(group,page);
    document.body.dataset.workPage=page;
    $('.desk-mobile').textContent='☰　'+(navLink?.textContent||'工作区');
    mobileNav(false);
    if(previous && page!==previous)window.scrollTo(0,scroll.get(page)||0);
    if(!focusAfter && previous==='devices' && page===origin?.area)focusAfter=()=>slotControl(origin);
    previous=page;
    if(focusAfter){
      const el=focusAfter();focusAfter=null;
      if(el){el.focus({preventScroll:true});el.scrollIntoView({block:'nearest'});}
    }
  }
  function go(key,focus){
    if(previous)scroll.set(previous,window.scrollY);
    focusAfter=focus||null;
    if(location.hash==='#'+key)syncRoute();
    else location.hash=key;
  }
  window.addEventListener('scroll',()=>{if(previous && location.hash==='#'+previous)scroll.set(previous,window.scrollY);},{passive:true});
  window.addEventListener('hashchange',syncRoute);
  narrowNav.addEventListener('change',()=>mobileNav(false));
  $('.desk-mobile').onclick=()=>mobileNav(!$('#desk-nav').classList.contains('desk-nav-open'));
  $('#desk-nav').addEventListener('click',e=>{
    const b=e.target.closest('.desk-section');
    if(!b){if(e.target.closest('a'))mobileNav(false);return;}
    const parent=b.closest('[data-group]'),id=parent.dataset.group;
    if(b.getAttribute('aria-expanded')==='true'){setGroups(null);return;}
    if(narrowNav.matches){setGroups(id);return;}
    const route=memory.get(id)||parent.querySelector('a').hash.slice(1);
    go(route);
  });
  document.addEventListener('keydown',e=>{if(e.key==='Escape' && $('#desk-nav').classList.contains('desk-nav-open')){mobileNav(false);$('.desk-mobile').focus();}});
  for(const page of all('main > [data-parent-page="install"]:not([data-page="install"])')){
    const back=document.createElement('a');back.href='#install';back.className='desk-back';back.dataset.ui='button';back.dataset.tone='text';back.setAttribute('aria-label','返回维护首页');back.innerHTML='‹ 返回<span class="full-return">维护首页</span>';page.querySelector('.page-actions').append(back);
  }

  function slotLinks(d){
    for(const area of ['overview','slots']){
      const list=$(`[data-page="${area}"] [data-list-receiver="${d.serial}"]`);
      for(const toggler of list.querySelectorAll('.toggle')){
        const i=Number(toggler.dataset.index),s=d.slots[i];
        const details=document.getElementById(toggler.getAttribute('aria-controls')).querySelector('td>div');
        if(!s||details.querySelector('[data-device-from]'))continue;
        const a=document.createElement('a');a.href='#devices';a.className='desk-detail-link';
        a.dataset.deviceFrom=area;a.dataset.serial=d.serial;a.dataset.slot=i;a.textContent='追踪设备详情 ›';
        details.append(a);
      }
    }
  }
  function drawDevices(){
    const list=devices(), item=list.find(x=>keyOf(x.s)===selectedId)||list.find(x=>x.s.online)||list[0];
    const actions=$('[data-page=devices] .page-actions');
    if(!item){actions.replaceChildren();$('#desk-devices').innerHTML='<div class="desk-empty"><h2>尚无追踪设备</h2><p>连接接收器并配对后，设备会显示在这里。</p><a data-ui="button" class="desk-btn" href="#overview">查看接收器总览</a></div>';return;}
    selectedId=keyOf(item.s);const {s,d,i}=item;
    const groupRows=receivers.map(r=>{
      const matches=list.filter(x=>x.d===r);
      return `<h3>${r.name} <small>${matches.length}</small></h3>${matches.map(x=>`<button type="button" data-ui="surface" data-device-id="${esc(keyOf(x.s))}" aria-pressed="${keyOf(x.s)===selectedId}"><span>${esc(x.s.nickname||x.s.model)}<small>${esc(keyOf(x.s))}</small></span><i class="desk-light ${x.s.online?'live':''}" aria-label="${x.s.online?'在线':'离线'}"></i></button>`).join('')}`;
    }).join('');
    const back=origin?button('to-slot',`‹ 返回<span class="full-return">${origin.name} · 槽位 ${pad(origin.i)}</span>`,`aria-label="返回${origin.name}槽位 ${pad(origin.i)}"`):'';
    actions.innerHTML=back;
    $('#desk-devices').innerHTML=`<div class="desk-split"><article class="desk-panel desk-directory"><h2>已配对设备</h2>${groupRows}</article><article class="desk-panel desk-device-read"><div class="desk-device-id"><i class="desk-light ${s.online?'live':''}"></i>${s.online?'在线':'离线'}</div><h2>${esc(s.nickname||s.model)}</h2><code>${esc(selectedId)}</code>${facts([['所属接收器',d.name+' · '+d.serial],['配对槽位',pad(i)],['接收信号',s.online?s.signal+' dBm':'—'],['设备端信号',s.online?s.deviceRssi+' dBm':'—'],['数据速率',s.online?s.rate+' kB/s':'—'],['最近响应',s.online?s.response:'—']])}<div class="desk-actions">${button('device-log','查看接收器日志')}${button('locate','定位到槽位')}</div></article></div>`;
  }
  function slotControl(target){
    const {area,serial,i}=target;
    const t=$(`[data-page="${area}"] [data-list-receiver="${serial}"] .toggle[data-index="${i}"]`);
    if(t && t.getAttribute('aria-expanded')==='false')t.click();
    return t;
  }
  function toSlot(target){
    if(target)go(target.area,()=>slotControl(target));
  }
  document.addEventListener('click',e=>{
    const a=e.target.closest('[data-device-from]'), row=e.target.closest('[data-device-id]');
    if(a){
      e.preventDefault();const d=receivers.find(x=>x.serial===a.dataset.serial),i=Number(a.dataset.slot);
      if(!d.slots[i])return;
      selectedId=keyOf(d.slots[i]);origin={area:a.dataset.deviceFrom,serial:d.serial,name:d.name,i};
      drawDevices();go('devices');return;
    }
    if(row){selectedId=row.dataset.deviceId;drawDevices();$('#desk-devices button[aria-pressed="true"]')?.focus({preventScroll:true});return;}
    const action=e.target.closest('[data-work]')?.dataset.work;
    if(action==='to-slot'){toSlot(origin);return;}
    const item=devices().find(x=>keyOf(x.s)===selectedId);
    if(action==='locate'&&item)toSlot({area:'overview',serial:item.d.serial,i:item.i});
    if(action==='device-log'&&item){const f=$('#log-source');f.value=item.d.serial;f.dispatchEvent(new Event('change',{bubbles:true}));go('log');}
  });
  document.addEventListener('receiver-slots-changed',e=>{
    const d=receivers.find(x=>x.serial===e.detail.serial);d.slots=e.detail.slots;slotLinks(d);drawDevices();
  });
  document.addEventListener('receiver-paired',({detail:{serial,index}})=>{
    for(const area of ['overview','slots']){
      const list=$(`[data-page="${area}"] [data-list-receiver="${serial}"]`);
      const row=list.querySelector(`.toggle[data-index="${index}"]`);
      if(row?.getAttribute('aria-expanded')==='false')row.click();
      const link=list.querySelector(`[data-device-from][data-slot="${index}"]`)?.cloneNode(true);
      if(link){link.textContent='查看新配对设备 ›';list.closest('article').querySelector('.pair-notice').append('　',link);}
    }
  });

  const menu=$('.night-devices'), scenario=document.createElement('button');
  scenario.className='desk-scenario';scenario.dataset.ui='surface';scenario.type='button';menu.querySelector('div').append(scenario);
  const offline=document.createElement('div');offline.className='desk-empty';offline.hidden=true;
  offline.innerHTML=`<h2>尚未连接接收器</h2><p>插入 USB 接收器后可查看设备和槽位。驱动可以提前安装。</p><div class="desk-actions"><a data-ui="button" class="desk-btn primary" data-tone="primary" href="#install">打开安装与维护</a>${button('reconnect','连接模拟接收器')}</div>`;
  function showConnection(){
    document.body.classList.toggle('desk-disconnected',!connected);
    menu.querySelector('summary b').textContent=connected?receivers.length:0;
    scenario.textContent=connected?'模拟断开全部接收器':'连接两只模拟接收器';
    for(const b of menu.querySelectorAll('[data-jump]'))b.hidden=!connected;
    const area=activePage(),isReceiver=$('#sub-receivers a[href="#'+area.dataset.page+'"]')!==null;
    offline.hidden=connected||!isReceiver;if(!offline.hidden)area.append(offline);
  }
  function changeConnection(){
    connected=!connected;menu.open=false;showConnection();drawDevices();
    document.dispatchEvent(new CustomEvent('desktop-connection',{detail:connected}));
  }
  scenario.onclick=changeConnection;offline.querySelector('button').onclick=changeConnection;
  window.addEventListener('hashchange',showConnection);
  receivers.forEach(slotLinks);drawDevices();syncRoute();showConnection();
  window.DesktopDemo={receivers,button,facts,go,get connected(){return connected;}};
})();
