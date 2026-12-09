// Build one portable review file using the workbench palette, artwork and motion policy.
import { readFile, writeFile } from 'node:fs/promises';
const here = path => new URL(path, import.meta.url);
const read = path => readFile(here(path), 'utf8');
const [template, css, signalCss, signalJs, scenarios, runtime, motionCss, motionJs, palette, brand, driver] = await Promise.all([
  'layout.html', 'progress.css', '../../receivers/task-progress.css', '../../receivers/task-progress.js', 'scenarios.js', 'progress.js', '../../receivers/workbench-motion.css',
  '../../receivers/workbench-motion.js', '../../../../products/porkbellyhouse/ui/themes.json',
  '../../../../products/porkbellyhouse/ui/assets/brand.svg', '../icons/driver-c.svg'
].map(read));
const themes = JSON.parse(palette).filter(theme => ['sea-salt', 'voyager'].includes(theme.id));
const tokens = themes.map(theme => {
  const colors = Object.entries(theme.colors).map(([key, color]) => '--' + key + ':' + color).join(';');
  return 'html[data-mode="' + theme.mode + '"]{' + colors + ';color-scheme:' + theme.mode + '}';
}).join('\n');
const svgUrl = svg => 'data:image/svg+xml;base64,' + Buffer.from(svg).toString('base64');
const parts = { styles: [tokens,motionCss,signalCss,css].join('\n'), motion: motionJs, brand: svgUrl(brand),
  driver: svgUrl(driver), runtime: signalJs + '\n' + scenarios + '\n' + runtime };
await writeFile(here('index.html'), template.replace(/<!--@(\w+)-->/g, (_, key) => parts[key]));
