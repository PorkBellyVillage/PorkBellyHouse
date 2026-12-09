// Each study uses the same optical box, three surface tones, and two line weights.
// The skewed faces carry their own details so engraving follows the object's plane.
const iconStudies = {
  objects: {
    repair: `<path class="side" d="m44 61 11-5 17 5v5l-10 6-19-6z"/><path class="face" d="m50 53 9 3v8l-5 3-6-3z"/>
      <path class="side" d="m20 19 8-5 57 17v36l-8 5-57-17z"/>
      <g transform="matrix(1 .30 0 1 20 19)"><rect class="face" width="57" height="36" rx="2"/>
      <rect class="well" x="4" y="4" width="49" height="24" rx="1.3"/><path class="fine" d="M7 31h9m30 0h4"/>
      <g transform="translate(21 8)"><path d="M2 4h10v6a5 5 0 0 1-10 0zm2-4v4m6-4v4m-3 11v3h8"/></g></g>`,
    chip: `<g transform="matrix(.96 .46 -.85 .50 51 13)">
      <g class="pin"><path d="M9 3v-7m8 7v-7m8 7v-7m8 7v-7M3 9h-7m7 8h-7m7 8h-7m7 8h-7"/></g></g>
      <path class="side" d="m17 33 34 17 36-21v10L51 60 17 44z"/><path d="M51 50v10"/>
      <g transform="matrix(.96 .46 -.85 .50 51 13)"><rect class="face" width="38" height="40" rx="3"/>
      <rect class="well" x="8" y="8" width="22" height="23" rx="2"/><circle cx="5" cy="5" r="1" fill="currentColor"/>
      <path class="fine" d="M12 14h14m-14 5h9m-9 5h6"/></g>
      <g class="pin"><path d="m22 46 0 5-6 3m13-5v5l-6 3m13-5v5l-6 3m13-5v5l-6 3m19-6v6l6 3m1-13v6l6 3m1-13v6l6 3m1-13v6l6 3"/></g>`,
    usb: `<g transform="rotate(-28 54 42)"><path class="side" d="m57 30 6-5h27v19l-6 5H57z"/>
      <path class="metal" d="M57 30h27v19H57z"/><path class="fine" d="m84 30 6-5"/>
      <path class="well" d="M67 34h5v4h-5zm9 0h5v4h-5z"/>
      <path class="side" d="m18 30 6-5h33q5 0 6 5v19l-7 6H20z"/>
      <rect class="face" x="16" y="29" width="42" height="26" rx="5"/>
      <path class="fine" d="M22 48h26m4-14v14"/><rect x="22" y="35" width="7" height="2" rx="1" fill="currentColor" stroke="none"/></g>`
  },
  actions: {
    repair: `<path class="side" d="m15 48 41-18 35 14v12L50 75 15 61z"/>
      <path class="face" d="m15 48 40-18 36 14-41 19z"/><path d="M50 63v12"/>
      <path class="well" d="m28 48 13-6 11 4 11-5-10-4 4-2 22 9-29 13z"/>
      <path class="face" d="m44 13 7-3 9 4v18l7-3v5L54 48 39 40v-5l7 3V15z"/>
      <path class="fine" d="m46 15 7 3 7-4m-7 4v20m-32 18 11 5"/> `,
    chip: `<path class="side" d="m18 51 35-18 35 15v7L53 74 18 59z"/>
      <path class="face" d="m18 51 35-18 35 15-35 19z"/><path d="M53 67v7"/>
      <path class="well" d="m32 51 21-11 21 9-21 12z"/><path class="fine" d="m40 58-5 3m12-1-5 3m19-3 5 2m0-6 6 2"/>
      <path class="side" d="m32 30 23-12 22 9v6L54 46l-22-9z"/>
      <path class="face" d="m32 30 23-12 22 9-23 13z"/><path d="M54 40v6"/>
      <path class="fine" d="m37 40-3 2m10 1-3 2m20-1 3 2m3-6 4 2"/>
      <path class="guide" d="M33 44v5m43-12v9"/><path d="M55 7v19m-5-5 5 5 5-5"/> `,
    usb: `<path class="side" d="m23 53 6-16 17-8 23 10 9 14v8L53 72 23 61z"/>
      <path class="face" d="m23 53 25-12 30 12-25 12z"/><path d="M53 65v7"/>
      <path class="metal" d="m33 47 6-13 10-5 14 6 5 10-16 8z"/><path d="m39 34 13 6 11-5m-11 5v13"/>
      <path class="fine" d="m30 58 9 4m20 1 7-3"/>
      <path d="M53 24q8-2 13 4m-15-11q13-4 22 8m-25-15q20-7 32 12"/> `
  },
  symbols: {
    repair: `<path class="side" d="m28 18 15-7 36 13v40l-15 8-36-13z"/>
      <path class="face" d="m28 18 36 13v41L28 59z"/><path d="m64 31 15-7"/>
      <g transform="matrix(1 .36 0 1 28 18)"><path class="well" d="M8 15h6c-2-6 7-6 6 0h6v6c6-2 6 7 0 6v5H8v-5c5 1 5-6 0-5z"/>
      <path class="fine" d="M7 6h19m-19 30h12"/></g><path class="fine" d="m70 35 4-2m-4 5 4-2"/> `,
    chip: `<path class="side" d="m29 10 6-3 25 8 15 17v38l-6 4-40-13z"/>
      <g transform="matrix(1 .33 0 1 29 10)"><path class="face" d="M0 0h25l15 13v38H0z"/>
      <path class="side" d="M25 0v13h15z"/><rect class="well" x="11" y="22" width="17" height="15" rx="2"/>
      <path d="M15 18v4m5-4v4m5-4v4m-10 15v4m5-4v4m5-4v4M7 25h4m-4 5h4m-4 5h4m17-10h4m-4 5h4m-4 5h4"/>
      <path class="fine" d="M5 6h11m-11 4h7m4 20h7"/></g>`,
    usb: `<g transform="rotate(-30 51 38)"><path class="side" d="m19 27 6-5h30v3h23v15l-5 5H50v5H19z"/>
      <path class="metal" d="M51 29h22v16H51z"/><path class="well" d="M58 32h4v3h-4zm8 0h4v3h-4z"/>
      <rect class="face" x="17" y="27" width="34" height="23" rx="4"/><path class="fine" d="M22 44h17m5-12v12"/></g>
      <path class="face" d="M78 44a10 10 0 0 0-13 10L49 65a3.5 3.5 0 0 0 4 6l17-13a10 10 0 0 0 13-12l-7 6-5-4z"/>
      <circle cx="52" cy="68" r="1" fill="currentColor" stroke="none"/> `
  }
};
const requestedShapes = new URLSearchParams(location.search).get('icons');
const shapeCode = /^[a-d]{2}[a-h]$/.test(requestedShapes) ? requestedShapes : 'cde';
let selectedStudy = 'picked';
const studyControl = document.querySelector('#study');
studyControl.add(new Option('所选造型 · '+shapeCode.toUpperCase(), 'picked', true, true), 0);
document.querySelector('#shape-picker').href = 'shapes.html?icons='+shapeCode;
function studyGraphic(set, id) {
  return `<svg class="study-graphic" viewBox="0 0 106 84" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round">${iconStudies[set][id]}</svg>`;
}
