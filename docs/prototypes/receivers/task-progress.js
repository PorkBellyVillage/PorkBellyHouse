// Both the workbench and the comparison sheet render this indicator from job data.
window.TaskProgress = (() => {
  const paths = {
    ready:'M17 12a5 5 0 1 1-10 0 5 5 0 1 1 10 0', wait:'M8 6v12m8-12v12',
    attention:'m12 3 9 16H3Zm0 6v4m0 3v.1', success:'m4 12 5 5L20 6',
    error:'M5 5 19 19M19 5 5 19', cancelled:'M6 6h12v12H6Z'
  };
  function signal(kind, value) {
    if (kind === 'progress' && (!Number.isFinite(value) || value < 0)) kind = 'busy';
    const measured = kind === 'progress';
    const pct = measured ? Math.min(100,value) / 100 : 0;
    const inside = kind === 'busy' || measured ? '<span class="line-bed"><span class="line-fill"></span></span>'
      : '<span class="signal-symbol"><svg class="icon" viewBox="0 0 24 24" aria-hidden="true"><path d="'+
        paths[kind === 'warning' ? 'attention' : kind]+'"/></svg></span>';
    return '<span class="signal" data-kind="'+kind+'" style="--value:'+pct+'" aria-hidden="true">'+inside+'</span>';
  }
  function render(target,kind,label,percent) {
    target.classList.add('task-indicator');
    target.dataset.kind = kind;
    target.innerHTML = signal(kind,percent)+'<span class="caption"></span>';
    update(target,label,percent);
  }
  function update(target,label,percent) {
    const rail = target.querySelector('.signal');
    if (rail.dataset.kind === 'progress') {
      const value = Math.round(Math.min(100,Math.max(0,percent)));
      rail.style.setProperty('--value',value / 100);
      label += ' · '+value+'%';
    }
    target.querySelector('.caption').textContent = label;
  }
  return {signal,render,update};
})();
