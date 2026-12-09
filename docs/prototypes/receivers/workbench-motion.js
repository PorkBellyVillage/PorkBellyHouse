// Shared motion policy for the offline workbench. Resolve the preference before first paint.
(() => {
  const root = document.documentElement;
  const settingKey = 'porkbellyhouse.motion.enabled.v1';
  const reduced = matchMedia('(prefers-reduced-motion: reduce)');
  root.toggleAttribute('data-theme-fallback', !document.startViewTransition);
  let enabled = true, mode, stopRoute = null, skin = null;
  try { enabled = localStorage.getItem(settingKey) !== 'off'; } catch { /* Session only. */ }

  function settleSkin(commit) {
    const change = skin;
    if (!change) return;
    if (commit) change.apply();
    skin = null;
    change.transition?.skipTransition();
    delete root.dataset.themeEffect;
  }
  function resolve() {
    mode = !enabled ? 'off' : reduced.matches ? 'reduced' : 'full';
    root.dataset.motion = mode;
    stopRoute?.();
    settleSkin(true);
    document.dispatchEvent(new Event('workbench-motion-change'));
  }
  function setEnabled(value) {
    enabled = Boolean(value);
    try { localStorage.setItem(settingKey, enabled ? 'on' : 'off'); } catch { /* Session only. */ }
    resolve();
  }
  reduced.addEventListener('change', resolve);
  resolve();

  function theme(nextMode, apply) {
    settleSkin(false);
    if (mode === 'off' || !document.startViewTransition) { apply(); return; }
    root.dataset.themeEffect = mode === 'full' && nextMode !== root.dataset.mode ? 'reveal' : 'blend';
    let applied = false;
    const change = {apply() {
      if (!applied && skin === change) { applied = true; apply(); }
    }};
    skin = change;
    change.transition = document.startViewTransition(change.apply);
    // Skipping capture still commits the last requested palette.
    change.transition.ready.catch(() => {});
    change.transition.finished.finally(() => {
      if (skin === change) { change.apply(); skin = null; delete root.dataset.themeEffect; }
    });
  }

  const slotPages = new Set(['overview','slots']);
  function prepareRoute(from, to) {
    if (!from || from === to || mode === 'off' || !document.body.classList.contains('night-app')) { stopRoute?.(); return; }
    const forward = slotPages.has(from.dataset.page) && to.dataset.page === 'devices';
    const back = from.dataset.page === 'devices' && slotPages.has(to.dataset.page);
    const pose = el => {
      const style = getComputedStyle(el);
      return {opacity:style.opacity, transform:style.transform};
    };
    const start = pose(from), returning = to.hasAttribute('data-motion-leaving') ? pose(to) : null;
    stopRoute?.();
    // A drill-down keeps its source in view during the handoff. Sidebar destinations
    // enter on their own so tables from unrelated pages never overlap.
    const rect = (forward || back) ? from.getBoundingClientRect() : null;
    const styles = getComputedStyle(root);
    const token = name => styles.getPropertyValue('--motion-'+name).trim();
    const options = (duration, ease) => ({duration:parseFloat(token(duration)),easing:token(ease),fill:'both'});
    const offset = mode === 'full' ? (back ? -6 : 6) : 0;
    const translate = x => x ? (forward || back ? 'translateX(' : 'translateY(')+x+'px)' : 'none';
    return () => {
      const effects = [];
      if (rect) {
        from.inert = true;
        from.setAttribute('aria-hidden','true');
        from.dataset.motionLeaving = '';
        from.style.setProperty('--leave-top',rect.top+'px');
        from.style.setProperty('--leave-left',rect.left+'px');
        from.style.setProperty('--leave-width',rect.width+'px');
        effects.push(from.animate([start,{opacity:0,transform:translate(-offset)}],options('exit','ease-out')));
      }
      effects.push(to.animate([returning || {opacity:rect ? 0.15 : 0.55,transform:translate(offset)},{opacity:1,transform:'none'}],
        options(mode === 'full' ? 'enter' : 'exit','ease-in')));
      function clean() {
        if (stopRoute !== clean) return;
        stopRoute = null;
        if (rect) {
          delete from.dataset.motionLeaving;
          from.inert = false;
          from.removeAttribute('aria-hidden');
          for (const key of ['top','left','width']) from.style.removeProperty('--leave-'+key);
        }
        effects.forEach(effect=>effect.cancel());
      }
      stopRoute = clean;
      Promise.allSettled(effects.map(effect=>effect.finished)).then(clean);
    };
  }

  // Both receiver views share one reading deadline, including when the active view changes.
  function timedNotice(notes, dismiss) {
    const style = getComputedStyle(root);
    const duration = Number(style.getPropertyValue('--notice-read-ms').trim()) || 5000;
    const bars = notes.map(note => {
      const bar = document.createElement('span');
      bar.className = 'notice-progress';
      bar.setAttribute('aria-hidden','true');
      note.dataset.timed = '';
      note.append(bar);
      return bar;
    });
    let remaining = duration, started = performance.now(), paused = false, ended = false, leaving = false;
    let timer, effects = [];
    function clearEffects() { effects.forEach(animation => animation.cancel()); effects = []; }
    function cancel() {
      ended = true;
      clearTimeout(timer);
      clearEffects();
      document.removeEventListener('workbench-motion-change', sync);
      for (const note of notes) {
        delete note.dataset.timed;
        note.removeEventListener('focusin', focus);
        note.removeEventListener('focusout', focus);
      }
      bars.forEach(bar => bar.remove());
    }
    function finish() {
      if (ended) return;
      cancel();
      dismiss();
    }
    function expire() {
      leaving = true;
      if (mode === 'off') { finish(); return; }
      const ms = parseFloat(style.getPropertyValue('--motion-exit')) || 0;
      const exits = notes.filter(note => note.getClientRects().length).map(note =>
        note.animate([{opacity:1},{opacity:0}],{duration:ms,fill:'forwards'}));
      effects.push(...exits);
      Promise.allSettled(exits.map(a => a.finished)).then(finish);
    }
    function sync() {
      if (ended) return;
      if (leaving) { finish(); return; }
      clearEffects();
      if (mode !== 'full') return;
      effects = bars.map(bar => {
        const progress = bar.animate([{transform:'scaleX(0)'},{transform:'scaleX(1)'}],{duration,fill:'both'});
        progress.currentTime = duration - remaining + (paused ? 0 : performance.now() - started);
        if (paused) progress.pause();
        return progress;
      });
    }
    // Give a keyboard user time to follow the new device's detail link.
    function focus() {
      queueMicrotask(() => {
        if (ended || leaving) return;
        const hasFocus = notes.some(note => note.contains(document.activeElement));
        if (hasFocus === paused) return;
        paused = hasFocus;
        if (paused) {
          clearTimeout(timer);
          remaining = Math.max(0,remaining - (performance.now()-started));
        } else {
          started = performance.now();
          timer = setTimeout(expire, remaining);
        }
        sync();
      });
    }
    document.addEventListener('workbench-motion-change', sync);
    for (const note of notes) {
      note.addEventListener('focusin', focus);
      note.addEventListener('focusout', focus);
    }
    sync();
    timer = setTimeout(expire, duration);
    return cancel;
  }

  function modal(dialog) {
    let closing = null, trigger = null, accepted = null, route = null;
    dialog.dataset.motionLayer = 'modal';
    function finish(request) {
      if (!request || closing !== request) return;
      closing = null;
      const callback = request.onAccept || accepted;
      accepted = null;
      dialog.close(request.value);
      delete dialog.dataset.leaving;
      if (route !== null && route === location.hash) {
        if (trigger?.isConnected) trigger.focus({preventScroll:true});
        if (request.value === 'ok') callback?.();
      }
    }
    function close(value, onAccept) {
      if (!dialog.open || closing) return;
      const request = closing = {value, onAccept};
      dialog.dataset.leaving = '';
      const effects = dialog.getAnimations().filter(a => a.effect?.target === dialog);
      if (mode === 'off' || !effects.length) finish(request);
      else Promise.allSettled(effects.map(a => a.finished)).then(() => finish(request));
    }
    dialog.addEventListener('submit', e => {
      if (e.target.method !== 'dialog') return;
      e.preventDefault();
      close(e.submitter?.value || 'cancel');
    });
    dialog.addEventListener('cancel', e => { e.preventDefault(); close('cancel'); });
    window.addEventListener('hashchange', () => {
      if (dialog.open && location.hash !== route) {
        route = null;
        close('cancel');
      }
    });
    document.addEventListener('workbench-motion-change', () => finish(closing));
    return {
      open(onAccept, source = document.activeElement) {
        closing = null;
        delete dialog.dataset.leaving;
        accepted = onAccept;
        if (!dialog.open) { route = location.hash; trigger = source; dialog.returnValue = ''; dialog.showModal(); }
        const initial = dialog.querySelector('input:not([type="hidden"])') || dialog.querySelector('[data-dialog-result="cancel"]');
        initial?.focus({preventScroll:true});
      },
      close
    };
  }

  window.WorkbenchMotion = {get enabled(){return enabled;},get mode(){return mode;},setEnabled,theme,finishTheme:()=>settleSkin(true),prepareRoute,modal,timedNotice};
})();
