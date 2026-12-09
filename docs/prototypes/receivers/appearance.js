(() => {
  const themes = JSON.parse(document.getElementById('theme-catalog').textContent);
  const root = document.documentElement;
  const motion = window.WorkbenchMotion;
  const storageKey = 'porkbellyhouse.appearance.v1';
  const devices = document.querySelector('.night-devices');
  const trigger = document.createElement('button');
  trigger.className = 'appearance-trigger';
  trigger.type = 'button';
  trigger.dataset.size = 'compact';
  trigger.setAttribute('popovertarget','appearance-panel');
  trigger.setAttribute('aria-haspopup','dialog');
  trigger.innerHTML = '<i></i><span class="trigger-label">主题</span><span class="trigger-caret" aria-hidden="true">⌄</span>';
  devices.before(trigger);

  const panel = document.createElement('section');
  panel.id = 'appearance-panel';
  panel.setAttribute('popover','auto');
  panel.setAttribute('role','dialog');
  panel.setAttribute('aria-labelledby','appearance-heading');
  panel.innerHTML = `<header class="appearance-head"><div><i class="chip-mark" aria-hidden="true"></i><h2 id="appearance-heading">主题外观</h2></div>
    <button type="button" aria-label="关闭主题面板" class="dismiss-theme" data-size="icon" data-tone="text">×</button></header>
    <fieldset class="theme-grid"><legend>选择主题</legend></fieldset>
    <label class="motion-preference"><span>界面动效<small id="motion-hint"></small></span>
      <input type="checkbox" role="switch" aria-label="界面动效" aria-describedby="motion-hint"></label>`;
  document.body.append(panel);
  const grid = panel.querySelector('fieldset');
  const motionSwitch = panel.querySelector('[role=switch]');
  function syncMotion(){
    motionSwitch.checked = motion.enabled;
    panel.querySelector('#motion-hint').textContent = motion.mode === 'reduced' ? '已跟随系统减少动态效果' : '';
  }
  syncMotion();
  motionSwitch.addEventListener('change',()=>motion.setEnabled(motionSwitch.checked));
  document.addEventListener('workbench-motion-change',syncMotion);
  const tones = colors => [colors.bg,colors.accent,colors.one,colors.two];

  function assignColors(el, colors) {
    for (const [key,value] of Object.entries(colors)) el.style.setProperty('--skin-'+key,value);
  }
  function sceneArt(theme) {
    const dark = theme.scene === 'orbit';
    const title = dark ? '暗夜' : '日间';
    return `<div class="theme-art" aria-hidden="true"><canvas width="520" height="280"></canvas>
      <span class="art-mode"><span>${dark?'☾':'☼'}</span> ${title}</span>
      <div class="art-readout"><b>2444 <small>MHz</small></b><svg viewBox="0 0 52 16" fill="none" aria-hidden="true">
        <path d="M0 10h6V7h6v4h6V3h6v8h6V5h6v3h6v3h10" stroke="var(--skin-one)" stroke-width="1.6"/>
        <path d="M0 14h12v-2h6v2h12v-3h6v2h16" stroke="var(--skin-two)" stroke-width="1.2"/></svg></div></div>`;
  }
  themes.forEach((theme,i)=>{
    const featured=i<2;
    const row=document.createElement('label');
    row.className='theme-option '+(featured?'poster':'swatch-option');
    assignColors(row,theme.colors);
    row.innerHTML=`<input type="radio" name="appearance" value="${theme.id}" aria-label="${theme.name}">
      ${featured?sceneArt(theme):'<span class="color-stack" aria-hidden="true"><i></i><i></i><i></i></span>'}
      <span class="theme-name">${theme.name}</span>
      ${featured?`<span class="color-dots" aria-hidden="true">${tones(theme.colors).map(c=>'<i style="background:'+c+'"></i>').join('')}</span>`:''}
      <span class="theme-check" aria-hidden="true">✓</span>`;
    grid.append(row);
    if(featured) drawScene(row.querySelector('canvas'),theme);
  });

  function selectTheme(theme,save) {
    root.dataset.mode=theme.mode;
    root.dataset.surface=theme.surface || 'palette';
    root.dataset.appearance=theme.id;
    assignColors(root,theme.colors);
    grid.querySelector('input[value="'+theme.id+'"]').checked=true;
    trigger.setAttribute('aria-label','主题，当前为'+theme.name);
    if(save) {
      try {localStorage.setItem(storageKey,theme.id);} catch { /* Session-only in restricted browsers. */ }
    }
  }
  let saved;
  try {saved=localStorage.getItem(storageKey);} catch { /* Use the default on first open. */ }
  selectTheme(themes.find(t=>t.id===saved)||themes.find(t=>t.id==='voyager')||themes[0],false);
  grid.addEventListener('change',e=>{
    const theme=themes.find(t=>t.id===e.target.value);
    if(theme)motion.theme(theme.mode,()=>selectTheme(theme,true));
  });

  function positionPanel() {
    const header=trigger.closest('header');
    const bottom=header.getBoundingClientRect().bottom;
    panel.style.top=Math.max(8,bottom+9)+'px';
    panel.style.maxHeight=Math.max(100,innerHeight-Math.max(8,bottom+9)-12)+'px';
  }
  panel.addEventListener('beforetoggle',e=>{
    if(e.newState==='open') {devices.open=false;positionPanel();}
    else motion.finishTheme();
  });
  panel.addEventListener('toggle',()=>{
    const open=panel.matches(':popover-open');
    trigger.setAttribute('aria-expanded',String(open));
    if(open) grid.querySelector(':checked').focus({preventScroll:true});
  });
  panel.querySelector('.dismiss-theme').onclick=()=>{panel.hidePopover();trigger.focus();};
  for(const event of ['scroll','resize']) window.addEventListener(event,()=>{
    if(panel.matches(':popover-open')) positionPanel();
  },{passive:true});
  if(new URL(location.href).searchParams.get('appearance')==='open') panel.showPopover();

  // Both covers are drawn once. Canvas pixels and all controls stay local to the prototype.
  function drawScene(canvas,theme) {
    const ctx=canvas.getContext('2d');
    ctx.scale(2,2);
    const width=260,height=140,orbit=theme.scene==='orbit';
    const fill=ctx.createLinearGradient(0,0,width,height);
    const sky=orbit?['#101831','#293257','#715586']:['#eaf9ff','#c5e8ef','#72b3ca'];
    sky.forEach((c,i)=>fill.addColorStop(i/2,c));
    ctx.fillStyle=fill;ctx.fillRect(0,0,width,height);
    if(orbit) {
      let seed=9931;
      const random=()=>((seed=(seed*1664525+1013904223)>>>0)/4294967296);
      for(let i=0;i<98;i++){
        const x=random()*width,y=random()*height,r=.25+random()*.7;
        ctx.beginPath();ctx.arc(x,y,r,0,Math.PI*2);
        ctx.fillStyle='rgba(229,235,255,'+(.25+random()*.65)+')';ctx.fill();
      }
      ctx.save();ctx.translate(170,65);ctx.rotate(-.31);
      const halo=ctx.createRadialGradient(0,0,20,0,0,60);
      halo.addColorStop(0,'#bc96ef80');halo.addColorStop(1,'#aa90ff00');
      ctx.fillStyle=halo;ctx.fillRect(-61,-61,122,122);
      const planet=ctx.createLinearGradient(-26,-26,22,25);
      ['#fff0eb','#c4a7f3','#766aa9','#393959','#242d4d'].forEach((c,i)=>planet.addColorStop(i/4,c));
      ctx.beginPath();ctx.arc(0,0,30,0,Math.PI*2);ctx.fillStyle=planet;ctx.fill();
      for(const [radius,h] of [[48,9],[53,10.5],[73,19],[90,28]]){
        ctx.beginPath();ctx.ellipse(0,0,radius,h,0,-.43,Math.PI+0.24);
        ctx.strokeStyle=radius<55?'#ecd5ffaa':'#bdcfff50';ctx.lineWidth=radius<55?1.1:.65;ctx.stroke();
      }
      ctx.fillStyle='#ffcfaa';ctx.beginPath();ctx.arc(69,-9,2,0,Math.PI*2);ctx.fill();ctx.restore();
    } else {
      const sun=ctx.createRadialGradient(181,48,2,181,48,43);
      sun.addColorStop(0,'#fffef2');sun.addColorStop(.43,'#fffbee');sun.addColorStop(.46,'#fffae99a');sun.addColorStop(1,'#fffcea00');
      ctx.fillStyle=sun;ctx.fillRect(136,3,90,90);
      for(let j=0;j<19;j++) {
        const y=65+j*4.1;
        ctx.beginPath();ctx.moveTo(-4,height+3);
        for(let x=-4;x<=width+4;x+=2) {
          const swell=Math.sin(x*.020+j*.16)*9+Math.sin(x*.031-j*.12)*4+(x-138)*-.055;
          ctx.lineTo(x,y+swell);
        }
        ctx.lineTo(width+4,height+3);ctx.closePath();
        const ribbon=ctx.createLinearGradient(0,y-10,width,y+8);
        ribbon.addColorStop(0,`hsl(${191+j*.3} 46% ${87-j*2.3}%)`);
        ribbon.addColorStop(.55,`hsl(184 37% ${94-j*1.7}%)`);
        ribbon.addColorStop(1,`hsl(206 45% ${77-j*2}%)`);
        ctx.fillStyle=ribbon;ctx.fill();ctx.lineWidth=.68;ctx.strokeStyle='#ffffff8c';ctx.stroke();
      }
    }
  }
})();
