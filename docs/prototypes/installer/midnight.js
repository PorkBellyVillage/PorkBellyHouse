// Technical pictograms for the installer actions. All artwork uses the card's accent.
const drawings = {
  repair: `<path class="dim" d="m18 78 45 22 59-31-46-22z"/>
    <path class="solid" d="m24 65 43 22 49-26v-9L73 31 24 56z"/><path d="m24 56 43 22 49-26M67 78v9"/>
    <path class="solid" d="m24 47 43 22 49-26v-9L73 13 24 38z"/><path d="m24 38 43 22 49-26M67 60v9"/>
    <path d="m53 36 14 7 22-12m-8-1 8 1-2 5"/><path class="dim" d="m33 47 10 5m35 22 12-6"/> `,
  remove: `<path class="dim" stroke-dasharray="3 4" d="m21 72 46 23 52-28-45-22z"/>
    <path class="solid" d="m24 60 44 22 46-24V47L70 26 24 49z"/><path d="m24 49 44 22 46-24M68 71v11"/>
    <path d="M75 49V12m-9 9 9-9 9 9"/><path class="dim" d="m34 56 14 7m31 10 12-6"/> `,
  tools: `<path class="solid" d="M24 30h92v49H24z"/><path d="M24 40h92M32 35h2m5 0h2m5 0h2"/>
    <path d="M37 51h32m-32 14h32"/><rect class="solid" x="46" y="47" width="7" height="8" rx="2"/><rect class="solid" x="57" y="61" width="7" height="8" rx="2"/>
    <path d="m83 56 5-5 4 4-4 5 3 3 8-8a7 7 0 0 1-9 10l-7 7-4-4 7-7z"/><path class="dim" d="M36 85h69"/> `,
  chip: `<path class="dim" d="m19 74 49 24 59-31-48-24z"/><path class="solid" d="m22 57 46 23 52-27v-7L73 23 22 50z"/><path d="m22 50 46 23 52-27M68 73v7"/>
    <path class="solid" d="m45 47 24 12 27-14v-9L72 24 45 38z"/><path d="m45 38 24 12 27-14M69 50v9"/>
    <path d="m47 51-6 3m12 0-6 3m13 0-6 3m23-5 6 3m1-7 6 3m1-7 6 3m-23-14 7 3-8 4-7-3z"/>`,
  restore: `<path class="solid" d="m31 60 35 18 39-21V44L70 27 31 47z"/><path d="m31 47 35 18 39-21M66 65v13m-24-25 13 7"/>
    <path d="M25 40C33 21 54 14 72 16m-53 13 6 12 13-5M116 61c-7 19-29 30-49 27m37-22 13-7 5 14"/><path class="dim" d="m60 46 10 5 11-6"/> `,
  usb: `<path class="dim" d="m21 79 29 14 68-36-29-14z"/>
    <path class="solid" d="m26 68 25 13 45-24V42L72 30 26 55z"/><path d="m26 55 25 13 45-26M51 68v13"/>
    <path class="solid" d="m79 32 16 8 24-13v-9l-16-8-24 13z"/><path d="m79 23 16 8 24-13M95 31v9m2-18 4-2m3-2 4-2"/><path d="m41 56 9 4 16-9"/>`
};
function art(id) {
  return `<svg class="hardware" viewBox="0 0 140 104" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round">${drawings[id]}</svg>`;
}
// Reuse the original isometric silhouettes and add fine surface details at panel size.
const rackDetails = {
  repair: '<path d="m32 38 4 2m64-5 5 2m-74 22 10 5m47-16 11-6m-5 24 9-5"/>',
  chip: '<path d="m28 50 9 4 5-3m58-6 5 2 7-4M74 63l7-4 5 2 9-5m-40-17 3 1.5"/>',
  usb: '<path d="m35 55 4-2m15 4 13-7m-10 20 13-7m24-39 3 1.5 4-2-3-1.5zm8-4 3 1.5 4-2-3-1.5z"/>'
};
function rackEmblem(id) {
  if (selectedStudy === 'reference' || selectedStudy === 'picked') {
    const asset = { repair: 'driver', chip: 'firmware', usb: 'receiver' }[id];
    const variant = selectedStudy === 'picked' ? shapeCode[['repair','chip','usb'].indexOf(id)] : 'a';
    return `<img src="icons/${asset}${variant === 'a' ? '' : '-'+variant}.svg" width="124" height="96" alt="">`;
  }
  if (selectedStudy !== 'original') return studyGraphic(selectedStudy, id);
  return `<svg class="hardware" viewBox="12 6 120 96" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round">${drawings[id]}<g class="engraving">${rackDetails[id]}</g></svg>`;
}
function entry(index, mode = 'tile') {
  const [id, title, desc] = actions[index];
  const href = index === 0 ? links('repair') : id === 'tools' ? '../receivers/index.html#overview' : '';
  const tag = href ? 'a' : 'div';
  const graphic = mode === 'tile' || mode === 'lead' ? art(id) : icon(id, 20);
  return `<${tag} class="entry ${mode} action-${id}" ${href ? 'href="'+href+'"' : ''}>
    <span class="entry-art">${graphic}</span><span class="entry-copy"><strong>${title}</strong><span>${desc}</span></span><span class="entry-arrow">${icon('arrow',15)}</span></${tag}>`;
}
function midnightHome(layout) {
  if (layout === 'atlas') {
    return `<h1 class="screen-reader">安装器功能</h1><div class="atlas-grid">${[0,1,2,3,4,5].map(i=>entry(i)).join('')}</div>`;
  }
  if (layout === 'duo') {
    return `<h1 class="screen-reader">安装与维护</h1><div class="lead-grid">${entry(0,'lead')}${entry(3,'lead')}</div>
      <section class="other-actions"><h2>其他操作</h2><div class="compact-grid">${[1,4,5,2].map(i=>entry(i,'compact')).join('')}</div></section>`;
  }
  const groups = [
    ['驱动管理','repair',[0,1]],
    ['设备固件','chip',[3,4]],
    ['接收器与工具','usb',[5,2]]
  ];
  return `<h1 class="screen-reader">安装器功能分组</h1><div class="rack-groups">${groups.map(([title,id,items])=>`<section class="rack-panel">
    <div class="rack-title"><span class="rack-symbol">${rackEmblem(id)}</span><h2>${title}</h2></div>
    <div class="rack-entries">${items.map(i=>entry(i,'line')).join('')}</div></section>`).join('')}</div>`;
}
