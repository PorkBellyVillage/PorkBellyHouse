// Run after build-preview.mjs with Playwright on Node's module path.
const assert = require('node:assert/strict');
const path = require('node:path');
const {pathToFileURL} = require('node:url');
const {chromium} = require('playwright');

async function check(browser) {
  const page = await browser.newPage();
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  await page.goto(pathToFileURL(path.join(__dirname, 'night.html')).href);
  await page.evaluate(() => document.fonts.ready);
  const routes = await page.locator('main > section').evaluateAll(nodes => nodes.map(n => n.dataset.page));
  async function go(route) {
    await page.evaluate(r => { location.hash = r; }, route);
    await page.waitForFunction(r => document.body.dataset.workPage === r &&
      !document.querySelector('[data-motion-leaving]') && !document.querySelector('main > :not([hidden])').getAnimations().length, route);
    return page.locator(`[data-page="${route}"]`);
  }

  // Measure the live router. Include the child pages and both sides of responsive breakpoints.
  await page.evaluate(() => WorkbenchMotion.setEnabled(false));
  for (const width of [1440,1024,851,850,760,521,520,390,320]) {
    await page.setViewportSize({width,height:900});
    let baseline;
    for (const route of routes) {
      const section = await go(route);
      const geometry = await section.evaluate(async s => {
        window.scrollTo(0,0);
        await new Promise(requestAnimationFrame);
        const head = s.firstElementChild;
        const title = head.querySelector('h1');
        const content = [...s.children].find(n => n !== head && n.getBoundingClientRect().height);
        const h = head.getBoundingClientRect(), t = title.getBoundingClientRect(), c = content.getBoundingClientRect();
        return [h.x,h.y,t.x,t.bottom,c.x,c.y].map(Math.round);
      });
      baseline ??= geometry;
      assert(geometry.every((value,i) => Math.abs(value-baseline[i]) <= 1), `${width} / ${route}: ${geometry} vs ${baseline}`);
      if (width > 850) assert.equal(geometry[5],142,route);
    }
  }
  console.log(`${routes.length} routes aligned at 9 viewport widths.`);
  await page.evaluate(() => WorkbenchMotion.setEnabled(true));

  await go('timing');
  const tools = page.locator('[popovertarget="page-tools-timing"]');
  await tools.click();
  const timingScene = page.locator('#page-tools-timing select');
  await timingScene.click();
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('Escape');
  assert.equal(await timingScene.evaluate(s => s.selectedIndex),0);
  assert(await page.locator('#page-tools-timing').evaluate(n => n.matches(':popover-open')));
  await timingScene.click();
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('Enter');
  await page.keyboard.press('Escape');
  assert(await tools.evaluate(b => b === document.activeElement));
  await page.setViewportSize({width:1440,height:900});
  assert(await page.locator('#page-tools-timing select').isVisible());
  assert.equal(await page.locator('#page-tools-timing select').evaluate(s => s.selectedIndex),1);

  const overviewStart = await go('overview');
  assert.equal(await overviewStart.locator('.toggle[aria-expanded=true]').count(),0);
  const slots = await go('slots');
  assert.equal(await slots.locator('.toggle[aria-expanded=true]').count(),0);
  await slots.locator('.toggle').first().click();
  await slots.locator('[data-device-from]:visible').first().click();
  const back = page.locator('.page-actions [data-work=to-slot]');
  await back.click();
  await slots.waitFor();
  const more = slots.locator('[data-slot-action=more]').first();
  await more.click();
  const dialog = page.locator('dialog[open]');
  await dialog.locator('input').fill('Workbench alias');
  await dialog.locator('input').press('Enter');
  await page.waitForFunction(() => !document.querySelector('dialog[open]'));
  assert((await slots.textContent()).includes('Workbench alias'));
  await slots.locator('[data-slot-action=forget-all]').first().click();
  await page.keyboard.press('Escape');
  await dialog.waitFor({state:'detached'});
  assert((await slots.textContent()).includes('Workbench alias'));

  const firmware = await go('firmware');
  const enter = await firmware.locator('[data-fw=restart]').first().evaluate(button => {
    button.click();
    const modal = document.querySelector('dialog[open]');
    const animation = modal.getAnimations().find(a => a.transitionProperty === 'opacity');
    return animation?.effect.getKeyframes().map(frame => Number(frame.opacity));
  });
  assert.deepEqual(enter,[0,1],'Receiver restart dialog must fade in.');
  assert.equal(await dialog.locator(':focus').getAttribute('data-dialog-result'),'cancel');
  await dialog.locator('[data-dialog-result=cancel]').click();
  await dialog.waitFor({state:'detached'});
  assert.equal(await firmware.locator(':focus').getAttribute('data-fw'),'restart');

  const rp = await go('repeater');
  await rp.locator('[data-rp=allow]:visible').first().click();
  await dialog.locator('[data-dialog-result=cancel]').click();
  await dialog.waitFor({state:'detached'});
  const scene = rp.locator('.rp-demo select');
  await scene.click();
  await scene.locator('option[value=independent]').click();
  await rp.locator('[data-rp=link]:visible').first().click();
  await dialog.locator('[data-dialog-result=ok]').click();
  await dialog.waitFor({state:'detached'});
  assert((await rp.locator('.rp-notice').innerText()).includes('已关联'));

  const repair = await go('repair');
  const step = repair.locator('[data-work=repair-next]');
  const track = repair.locator('.desk-steps ol');
  const active = track.locator('[aria-current="step"] .step-node > span');
  assert.deepEqual(await track.locator('.step-node > span').allTextContents(),
    ['核对驱动版本','关闭占用程序','安装驱动','安装完成']);
  const signal = repair.locator('.task-indicator');
  const until = label => page.waitForFunction(text => document.querySelector('#desk-repair .caption')?.textContent===text,label);
  await until('等待操作');
  assert.equal(await active.innerText(),'关闭占用程序');
  await step.click();
  await until('等待复查');
  assert.equal(await active.innerText(),'关闭占用程序');
  await step.click();
  await until('准备就绪');
  assert.equal(await active.innerText(),'安装驱动');
  await step.click();
  assert.equal(await signal.innerText(),'等待确认');
  await page.keyboard.press('Escape');
  await dialog.waitFor({state:'detached'});
  assert.equal(await step.textContent(),'开始安装');
  await step.click();
  await dialog.locator('button[value=ok]').click();
  await dialog.waitFor({state:'detached'});
  await repair.locator('.task-indicator .signal[data-kind=progress]').waitFor();
  assert.match(await signal.innerText(),/正在写入 · \d+%/);
  await until('正在校验');
  await until('安装完成');
  assert.equal(await repair.locator('.desk-steps .current a[href="#install"]').count(),1);
  assert.equal(await active.innerText(),'安装完成');
  assert.equal(await track.locator('li.done').count(),4);

  // Feed different counts through the same ResizeObserver as the live repair flow.
  const measurements = await track.evaluate(async list => {
    const original = [...list.children], results = [];
    const settle = () => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
    for (const [count, width] of [[1,700],[2,703],[3,706],[4,709],[5,712],[5,370]]) {
      list.replaceChildren(...Array.from({length: count}, (_, i) => original[i % original.length].cloneNode(true)));
      list.style.width = width + 'px';
      await settle();
      const bounds = list.getBoundingClientRect(), style = getComputedStyle(list);
      const left = bounds.left + parseFloat(style.paddingLeft), right = bounds.right - parseFloat(style.paddingRight);
      const rows = new Map();
      for (const item of list.children) {
        const row = item.getBoundingClientRect().top, box = item.firstElementChild.getBoundingClientRect();
        if (!rows.has(row)) rows.set(row, []);
        rows.get(row).push(box);
      }
      results.push([...rows.values()].map(boxes => ({
        count: boxes.length, left: boxes[0].left-left, right: right-boxes.at(-1).right,
        overlap: boxes.some((box,i) => i && box.left < boxes[i-1].right-1)
      })));
    }
    list.replaceChildren(...original);
    list.style.removeProperty('width');
    await settle();
    return results;
  });
  assert.deepEqual(measurements.map(rows => rows.map(row => row.count)),[[1],[2],[3],[4],[5],[2,3]]);
  for (const rows of measurements) for (const row of rows) {
    assert(!row.overlap);
    assert(Math.abs(row.left-row.right) < 1, 'center the entire row');
    if (row.count > 1) assert(Math.abs(row.left) < 1, 'spread nodes over the full inner width');
  }

  await page.locator('.appearance-trigger').click();
  const picker = page.locator('#appearance-panel');
  await picker.getByRole('switch').uncheck();
  await picker.locator('.dismiss-theme').click();
  await go('repeater');
  const palettes = picker.locator('.theme-option');
  for (const tile of await palettes.all()) {
    await page.locator('.appearance-trigger').click();
    const id = await tile.locator('input').getAttribute('value');
    await tile.click();
    assert.equal(await page.locator('html').getAttribute('data-appearance'),id);
    assert.equal(await page.locator('html').getAttribute('data-motion'),'off');
    await picker.locator('.dismiss-theme').click();
    await scene.click();
    const colors = await scene.evaluate(s => {
      const panel = getComputedStyle(s,'::picker(select)');
      const chosen = getComputedStyle(s.selectedOptions[0]);
      const swatch = name => getComputedStyle(document.documentElement).getPropertyValue('--skin-'+name).trim();
      return {open:s.matches(':open'), appearance:panel.appearance, panel:panel.backgroundColor,
        selection:chosen.backgroundColor, ink:chosen.color, expected:[swatch('panel'),swatch('selected'),swatch('accent')]};
    });
    const rgb = hex => 'rgb('+hex.slice(1).match(/../g).map(x => parseInt(x,16)).join(', ')+')';
    assert(colors.open && colors.appearance === 'base-select',id);
    assert.deepEqual([colors.panel,colors.selection,colors.ink],colors.expected.map(rgb),id);
    await page.keyboard.press('Escape');
  }
  await scene.click();
  await scene.locator('option[value=failure]').click();
  assert.equal(await scene.inputValue(),'failure');
  await page.locator('.appearance-trigger').click();
  await picker.getByRole('switch').check();
  await page.emulateMedia({reducedMotion:'reduce'});
  await page.waitForFunction(() => document.documentElement.dataset.motion === 'reduced');
  await picker.locator('.dismiss-theme').click();
  const queue = await go('queue');
  async function checkSize(locator, height) {
    const geometry = await locator.evaluate(n => [n.getBoundingClientRect().height,getComputedStyle(n).borderRadius]);
    assert.deepEqual(geometry,[height,'8px']);
  }
  await checkSize(queue.locator('#desk-queue-filter'),36);
  await checkSize(queue.locator('[data-work=update-ready]'),36);
  await queue.locator('#desk-queue-filter').click();
  assert(await queue.locator('select').evaluate(s=>{
    const menu=getComputedStyle(s,'::picker(select)');
    const used=s.options[0].getBoundingClientRect().width+parseFloat(menu.paddingLeft)+parseFloat(menu.paddingRight)
      +parseFloat(menu.borderLeftWidth)+parseFloat(menu.borderRightWidth);
    return menu.scrollbarGutter==='auto' && Math.abs(parseFloat(menu.width)-used)<1;
  }),'Short menus must use the full inner width.');
  await page.keyboard.press('Escape');
  await go('settings');
  assert(await page.evaluate(() => document.documentElement.scrollHeight === innerHeight &&
    document.documentElement.getBoundingClientRect().width === innerWidth),'Short pages use the entire viewport.');
  await page.emulateMedia({reducedMotion:'no-preference'});
  await checkNavigationAndNotices(page,go);
  const overview = await go('overview');
  await checkSize(overview.locator('.pair').first(),28);
  await page.locator('.night-devices summary').click();
  await page.locator('.desk-scenario').click();
  for (const route of ['overview','slots','channels','firmware']) {
    const section = await go(route);
    assert.equal((await section.locator('.desk-empty').boundingBox()).y,142);
  }
  assert.deepEqual(errors,[]);
  console.log('Toolbar, slot navigation, four dialog families, and theme/motion controls passed.');
}

async function checkNavigationAndNotices(page,go) {
  await go('overview');
  const group = page.locator('.desk-section[aria-controls=sub-receivers]');
  const fold = page.locator('#sub-receivers');
  const folding = await group.evaluate(button => {
    button.click();
    return document.getElementById(button.getAttribute('aria-controls')).getAnimations().map(a=>a.transitionProperty);
  });
  assert(folding.includes('grid-template-rows'));
  assert(await fold.evaluate(el=>el.inert));
  await group.click();
  assert(!(await fold.evaluate(el=>el.inert)));
  const change = await page.evaluate(() => new Promise(resolve => {
    window.addEventListener('hashchange',() => {
      const page = document.querySelector('[data-page=slots]');
      resolve([page.getAnimations().length,document.querySelector('[data-page=overview]').hidden]);
    },{once:true});
    document.querySelector('#desk-nav [href="#slots"]').click();
  }));
  assert(change[0]>0 && change[1]);
  for(const route of ['firmware','room','slots','overview']) {
    await page.evaluate(r=>location.hash=r,route);
    await page.waitForFunction(r=>document.body.dataset.workPage===r,route);
  }
  await go('overview');
  assert.equal(await page.locator('main > [data-page]:not([hidden]):not([inert])').count(),1);

  const cards = page.locator('[data-page=overview] .receiver');
  const a = cards.nth(0), b = cards.nth(1);
  await page.evaluate(()=>document.documentElement.style.setProperty('--notice-read-ms','950'));
  await a.locator('.pair').click();
  await a.locator('.pair').click();
  const line = a.locator('.notice-progress');
  await page.waitForFunction(()=> {
    const bar=document.querySelector('[data-page=overview] .notice-progress');
    const transform=bar && getComputedStyle(bar).transform;
    return transform && transform!=='none' && new DOMMatrix(transform).a>0 && new DOMMatrix(transform).a<1;
  });
  await line.waitFor({state:'detached'});
  assert(await a.locator('.pair-notice').isHidden());

  await a.locator('.pair').click();
  await a.locator('[data-slot-action=respond]').click();
  const detail = a.locator('.pair-notice a');
  await detail.focus();
  await page.waitForTimeout(1050);
  assert(await detail.isVisible(),'A focused detail link must remain available.');
  await b.locator('.pair').click();
  await b.locator('.pair').click();
  await b.locator('.pair').click();
  await go('slots');
  await page.locator('[data-page=slots] .receiver').first().locator('.pair-notice').waitFor({state:'hidden'});
  assert(await page.locator('[data-page=slots] [data-countdown]').isVisible(),'An old expiry must not clear a new pairing.');
  await page.evaluate(()=>WorkbenchMotion.setEnabled(false));
  await page.locator('[data-page=slots] .pair').nth(1).click();
  const note=page.locator('[data-page=slots] .receiver').nth(1).locator('.pair-notice');
  assert.equal(await note.locator('.notice-progress').evaluate(bar=>bar.getAnimations().length),0);
  await note.waitFor({state:'hidden'});
  await page.evaluate(()=>{document.documentElement.style.removeProperty('--notice-read-ms');WorkbenchMotion.setEnabled(true);});
}

(async () => {
  const browser = await chromium.launch({executablePath:process.env.CHROMIUM_EXECUTABLE_PATH});
  try { await check(browser); } finally { await browser.close(); }
})().catch(error => { console.error(error); process.exitCode = 1; });
