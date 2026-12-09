(() => {
  const $ = selector => document.querySelector(selector);
  const {stages,cases} = window.RepairScenarios;
  const byId = new Map(cases.map(item => [item.id, item]));
  const paths = {
    sun:'M12 3v2m0 14v2M3 12h2m14 0h2M5.6 5.6 7 7m10 10 1.4 1.4m0-12.8L17 7M7 17l-1.4 1.4 M16 12a4 4 0 1 1-8 0 4 4 0 1 1 8 0',
    moon:'M20 14a8.5 8.5 0 0 1-10-11 9 9 0 1 0 10 11Z',
    play:'m7 4 12 8-12 8Z', pause:'M8 6v12m8-12v12', next:'m9 5 7 7-7 7',
    ok:'m4 12 5 5L20 6', ready:'M17 12a5 5 0 1 1-10 0 5 5 0 1 1 10 0',
    warn:'m12 3 9 16H3Zm0 6v4m0 3v.1', error:'M5 5 19 19M19 5 5 19', stop:'M6 6h12v12H6Z',
    package:'m3 7 9-4 9 4v10l-9 4-9-4Zm0 0 9 4 9-4m-9 4v10',
    apps:'M3 5h14v11H3Zm0 4h14m3 0v11H7', install:'M12 3v12m-5-5 5 5 5-5M4 16v4h16v-4',
    finish:'M20 12a8 8 0 1 1-4-7m-8 7 3 3 9-9'
  };
  function icon(key, cls='') {
    return '<svg class="icon '+cls+'" viewBox="0 0 24 24" aria-hidden="true"><path d="'+paths[key]+'"/></svg>';
  }
  document.querySelectorAll('[data-icon]').forEach(place => place.replaceWith(
    document.createRange().createContextualFragment(icon(place.dataset.icon))));

  const stageIcons = ['package','apps','install','finish'];
  const {signal} = TaskProgress;
  const reviewed = new URLSearchParams(location.search);
  const initial = byId.has(reviewed.get('state')) ? reviewed.get('state') : 'detect';
  const groups = $('#groups');
  const choices = new Map();
  const visibility = new IntersectionObserver(entries => {
    for (const {target,isIntersecting} of entries) target.classList.toggle('offscreen',!isIntersecting);
  });
  visibility.observe($('#indicator'));
  document.addEventListener('visibilitychange', () => document.documentElement.toggleAttribute('data-page-hidden',document.hidden));
  const motion = window.WorkbenchMotion;
  let selected, progress = 64, timer = null, paused = false, cancelStage = 2;
  let chosenTheme = reviewed.get('theme');
  if (!['light','dark'].includes(chosenTheme)) {
    try { chosenTheme = localStorage.getItem('pbh-install-preview-theme'); } catch {}
  }

  function setTheme(mode) {
    document.documentElement.dataset.mode = mode;
    document.querySelectorAll('[data-theme]').forEach(b => b.setAttribute('aria-pressed', b.dataset.theme === mode));
  }
  setTheme(chosenTheme === 'dark' ? 'dark' : 'light');
  document.querySelectorAll('[data-theme]').forEach(b => b.addEventListener('click', () => {
    motion.theme(b.dataset.theme, () => {
      setTheme(b.dataset.theme);
      try { localStorage.setItem('pbh-install-preview-theme', b.dataset.theme); } catch {}
    });
  }));
  const motionToggle = $('#motion');
  const syncMotion = () => { motionToggle.checked = motion.enabled; };
  syncMotion();
  motionToggle.addEventListener('change', () => motion.setEnabled(motionToggle.checked));
  document.addEventListener('workbench-motion-change',syncMotion);

  function groupButton(item) {
    const b = document.createElement('button');
    b.type = 'button'; b.className = 'case'; b.dataset.case = item.id;
    b.innerHTML = signal(item.kind,64)+'<span class="case-label">'+item.title+'</span>'+icon('next','arrow');
    b.setAttribute('aria-pressed','false'); b.setAttribute('aria-controls','preview');
    b.addEventListener('click', () => {
      stop(); cancelStage = 2; show(item.id);
      if ($('#preview').getBoundingClientRect().top < -16) {
        $('#preview').focus({preventScroll:true});
        $('#preview').scrollIntoView({block:'start',behavior:'instant'});
      }
    });
    choices.set(item.id,b);
    if (item.kind === 'busy') visibility.observe(b);
    return b;
  }
  stages.forEach((name, stage) => {
    const section = document.createElement('section');
    section.className = 'case-group';
    section.innerHTML = '<header class="stage-heading">'+icon(stageIcons[stage])+'<h3>'+name+'</h3></header><div class="case-list"></div>';
    section.querySelector('.case-list').append(...cases.filter(c => c.stage === stage).map(groupButton));
    groups.append(section);
  });
  $('#total').textContent = cases.length+' 种状态';

  function syncPlay() {
    const playing = timer !== null;
    $('#play').innerHTML = icon(playing ? 'pause' : 'play') + (playing ? '暂停演示' : paused ? '继续播放' : '播放完整流程');
    $('#play').setAttribute('aria-pressed', playing);
  }
  function stop(canResume=false) { clearInterval(timer); timer = null; paused=canResume; syncPlay(); }
  function showProgress(value) {
    progress = value;
    $('#amount').value = value;
    $('#meter-controls output').textContent = value+'%';
    TaskProgress.update($('#indicator'),selected.status,value);
  }
  $('#amount').addEventListener('input', e => { stop(); showProgress(Number(e.target.value)); });

  function show(id, fromPlay=false) {
    const item = byId.get(id);
    if (selected) choices.get(selected.id).setAttribute('aria-pressed','false');
    selected = item;
    choices.get(id).setAttribute('aria-pressed','true');
    const stage = item.kind === 'cancelled' ? cancelStage : item.stage;
    const terminal = item.kind === 'success' || item.kind === 'warning';
    $('.steps').innerHTML = stages.map((name,i) => {
      const done = i < stage || (i === stage && terminal);
      const mark = i === stage && item.kind === 'error' ? icon('error') : done ? icon('ok') : i+1;
      return '<li'+(done?' class="done"':'')+(i===stage?' aria-current="step" data-kind="'+item.kind+'"':'')+'><span class="step-number">'+mark+'</span>'+name+'</li>';
    }).join('');
    $('.identity').dataset.kind = item.kind;
    $('#task-title').textContent = item.title;
    $('#description').textContent = item.description;
    $('#evidence').innerHTML = '';
    for (let i=0; i<item.evidence.length; i+=2) {
      const row=document.createElement('div'), key=document.createElement('dt'), value=document.createElement('dd');
      key.textContent=item.evidence[i]; value.textContent=item.evidence[i+1];
      if (/\.dll|\.exe|^v\d/.test(value.textContent)) value.className='file';
      row.append(key,value); $('#evidence').append(row);
    }
    const indication = $('#indicator');
    TaskProgress.render(indication,item.kind,item.status,fromPlay ? 0 : 64);
    $('#meter-controls').hidden = item.kind !== 'progress';
    if (item.kind === 'progress') showProgress(fromPlay ? 0 : 64);
    const actions = $('#actions');
    const restoreFocus = actions.contains(document.activeElement);
    actions.replaceChildren();
    function addAction(transition,primary) {
      if (!transition) return;
      const [caption,to] = transition;
      const btn = document.createElement('button'); btn.type='button'; btn.className='action'+(primary?' primary':'');
      btn.textContent=caption;
      btn.addEventListener('click', () => {
        stop(); if (to === 'cancelled') cancelStage = stage;
        show(to);
      });
      actions.append(btn);
    }
    addAction(item.alternate,false); addAction(item.action,true);
    if (restoreFocus) actions.querySelector('.primary').focus({preventScroll:true});
    $('#announcement').textContent = stages[stage]+'。'+item.title;
  }

  // Timers advance mock data during playback only. Manual samples remain available for inspection.
  const route = ['detect','matched','scan','blocked','closing','closed','recheck','ready','confirm','backup','writing','verify','success'];
  let cursor=0, ticks=0;
  $('#play').addEventListener('click', () => {
    if (timer !== null) { stop(true); return; }
    if (!paused) { cursor=0; ticks=0; show(route[cursor],true); }
    paused=false;
    timer = setInterval(() => {
      if (document.hidden) return;
      if (selected.kind === 'progress' && progress < 100) {
        showProgress(Math.min(100,progress+8)); return;
      }
      if (++ticks < 8) return;
      ticks=0; show(route[++cursor],true);
      if (cursor === route.length-1) stop();
    },220);
    syncPlay();
  });
  show(initial); syncPlay();
})();
