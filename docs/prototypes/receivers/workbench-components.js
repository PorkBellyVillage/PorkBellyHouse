// Native dialogs retain keyboard modality. The motion controller owns every open and close.
(() => {
  function createDialog(labelledBy, className, mount = document.body) {
    const element = document.createElement('dialog');
    element.className = 'ui-dialog ' + className;
    element.setAttribute('aria-labelledby', labelledBy);
    mount.append(element);
    const controller = WorkbenchMotion.modal(element);
    element.addEventListener('click', event => {
      const action = event.target.closest('[data-dialog-result]');
      if (action && !action.disabled) controller.close(action.dataset.dialogResult);
    });
    return {element, ...controller};
  }

  // Leave form validation and the actual operation to the caller.
  function dialogActions(label, {danger = false, submit = false, disabled = false} = {}) {
    const text = String(label).replaceAll('&', '&amp;').replaceAll('<', '&lt;');
    const accept = submit ? 'type="submit" value="ok"' : 'type="button" data-dialog-result="ok"';
    return `<div class="ui-dialog-actions"><button type="button" data-dialog-result="cancel">取消</button>
      <button ${accept} data-tone="${danger ? 'danger' : 'primary'}" ${disabled ? 'disabled' : ''}>${text}</button></div>`;
  }

  // Keep the same live controls when a narrow window folds its toolbar into a popover.
  function headerTools(page, toolbar) {
    const host = page.querySelector('.page-actions');
    const menu = document.createElement('div');
    menu.id = 'page-tools-' + page.dataset.page;
    menu.className = 'ui-toolbar-menu';
    menu.setAttribute('role','group');
    menu.setAttribute('aria-label',page.querySelector('h1').textContent + '页面操作');
    const trigger = document.createElement('button');
    trigger.type = 'button';
    trigger.dataset.size = 'compact';
    trigger.textContent = '页面操作';
    trigger.setAttribute('popovertarget', menu.id);
    const compact = matchMedia('(max-width: 520px)');
    menu.append(toolbar);
    host.append(trigger, menu);
    function layout() {
      if (menu.matches(':popover-open')) menu.hidePopover();
      menu.toggleAttribute('popover', compact.matches);
      trigger.hidden = !compact.matches;
    }
    function position() {
      const rect = trigger.getBoundingClientRect();
      menu.style.setProperty('--toolbar-top', rect.bottom + 6 + 'px');
      menu.style.setProperty('--toolbar-end', rect.right + 'px');
    }
    menu.addEventListener('beforetoggle', e => { if (e.newState === 'open') position(); });
    menu.addEventListener('toggle', () => {
      for (const event of ['scroll','resize']) {
        if (menu.matches(':popover-open')) window.addEventListener(event, position, {passive:true});
        else window.removeEventListener(event, position);
      }
    });
    window.addEventListener('hashchange', () => { if (menu.matches(':popover-open')) menu.hidePopover(); });
    compact.addEventListener('change', layout);
    layout();
  }

  window.WorkbenchUI = {createDialog, dialogActions, headerTools};
})();
