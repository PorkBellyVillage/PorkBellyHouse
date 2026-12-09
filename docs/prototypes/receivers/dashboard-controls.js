// Prototype controls operate only on this document's fixed sample.
const pages = Array.from(document.querySelectorAll('main > [data-page]'));
function showPage(focus = false) {
  const active = pages.find(page => page.dataset.page === location.hash.slice(1)) || pages[0];
  const animate = focus && window.WorkbenchMotion?.prepareRoute(pages.find(page => !page.hidden), active);
  for (const page of pages) page.hidden = page !== active;
  for (const anchor of document.querySelectorAll('.nav-item')) {
    if (anchor.hash === '#' + active.dataset.page) anchor.setAttribute('aria-current', 'page');
    else anchor.removeAttribute('aria-current');
  }
  const title = active.querySelector('h1');
  document.title = 'PorkBellyHouse · ' + title.textContent;
  if (focus) {
    title.focus({ preventScroll: true });
    window.scrollTo(0, 0);
    if (animate) animate();
  }
}
window.addEventListener('hashchange', () => showPage(true));
showPage();

function expand(button, opened) {
  button.setAttribute('aria-expanded', String(opened));
  document.getElementById(button.getAttribute('aria-controls')).hidden = !opened;
  if (button.matches('.toggle')) button.closest('tr').classList.toggle('is-open', opened);
  else {
    const page=button.closest('[data-page]');
    button.closest('.slot-list').dataset.showFree=String(opened);
    button.firstChild.textContent = (opened ? '收起 ' : '显示 ') + button.dataset.count + ' 个空槽 ';
    const lists=[...page.querySelectorAll('.slot-list')];
    const preference=document.getElementById(page.dataset.page==='slots'?'free-slots':'overview-free-slots');
    const expanded=lists.filter(list=>list.dataset.showFree==='true').length;
    preference.indeterminate=expanded>0 && expanded<lists.length;
    preference.checked=expanded===lists.length;
  }
}
document.addEventListener('click', event => {
  const target = event.target;
  if (target.closest('[data-slot-action]')) return;
  const row = target.closest('[data-slot]');
  const toggle = row?.querySelector('.toggle') || target.closest('.empty-toggle');
  if (toggle) {
    expand(toggle, toggle.getAttribute('aria-expanded') !== 'true');
    return;
  }

});

document.addEventListener('change', ({target}) => {
  if (target.id === 'log-source') {
    for (const row of document.querySelectorAll('[data-log-source]')) {
      row.hidden = Boolean(target.value) && target.value !== row.dataset.logSource;
    }
  }
  if (target.id === 'first-slot') {
    for (const list of document.querySelectorAll('.slot-list')) {
      const first = list.querySelector('.toggle');
      if (first) expand(first, target.checked);
    }
  }
  if (target.id === 'free-slots' || target.id === 'overview-free-slots') {
    const page=target.id==='free-slots'?'slots':'overview';
    const open=target.checked;
    for(const list of document.querySelectorAll('[data-page="'+page+'"] .slot-list')) {
      list.dataset.showFree=String(open);
      const button=list.querySelector('.empty-toggle');
      if(button) expand(button,open);
    }
    target.indeterminate=false;target.checked=open;
  }
});
