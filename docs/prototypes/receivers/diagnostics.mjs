// Sample history uses device IDs so a renamed device keeps its readings.
const radioHistory = {
  // A stopped reporting 72 seconds ago. Each index is six seconds on the common clock.
  'LHR-B747856C': {
    signal: [-68,-65,-70,-69,-62,-63,-67,-71,-74],
    loss: [.3,.45,.38,.65,.51,.4,.74,.9,1.05],
    rate: [8.6,10.2,9.4,9.8,10.6,9.0,9.4,8.1,7.8],
  },
  'LHR-4F2B16C8': {
    signal: [-62,-62,-59,-60,-59,-63,-65,-64,-60,-57,-57,-60,-58,-56,-54,-56,-59,-59,-58,-56,-57],
    loss: [.2,.2,.1,.3,.2,.5,.8,.6,.3,.2,.2,.2,.3,.1,0,.1,.3,.3,.2,.1,.2],
    rate: [10.1,10.6,11.4,10.9,11.2,10.4,9.8,10.6,11.5,12.1,12.3,11.7,12.6,13.2,13.7,12.8,11.9,11.5,12.4,12.8,12.4],
    polls: 249, retries: 1, frames: 210, air: 8.1, crc: 0.1, timeout: 0.4, missed: 17, badPolls: 2, drops: 0, saturation: 6, deviceDrops: 0, replyDrops: 0.1, total: 53624,
  },
  'LHR-3D80AA61': {
    signal: [-67,-65,-65,-66,-64,-63,-65,-68,-69,-67,-66,-64,-63,-67,-70,-68,-66,-63,-63,-65,-64],
    loss: [.3,.3,.4,.3,.4,.2,.5,.7,1.1,.8,.6,.4,.2,.7,1.2,.9,.5,.4,.3,.5,.4],
    rate: [9.4,9.6,10.1,9.9,10.4,10.7,10.3,9.6,8.9,9.3,9.8,10.4,10.9,9.7,8.2,9.1,10.0,10.8,11.2,10.6,10.8],
    polls: 248, retries: 2, frames: 186, air: 7.4, crc: 0.2, timeout: 0.8, missed: 29, badPolls: 4, drops: 0, saturation: 7, deviceDrops: 0, replyDrops: 0.2, total: 42810,
  },
};

const spectrum = {
  '748DC681': { active:[1,4,7,11,14], busy:[17,8,26,43,12,22,54,9,21,34,38,8,18,13,6,9] },
  '9C2F40A7': { active:[0,2,4,6,8,10,12,15], busy:[9,13,18,31,8,17,15,18,6,22,11,24,9,18,16,7] },
};
export function radioDesk() {
  return `<div id="radio-workbench" class="diagnostics"></div>
    <script id="rf-history" type="application/json">${JSON.stringify(radioHistory)}</script>`;
}

export function channelDesk(receivers) {
  const samples = receivers.map(d => ({
    name:d.name, model:d.model, serial:d.serial, fw:d.fw, online:d.online, mhz:d.diagnostics.mhz, ...spectrum[d.serial],
  }));
  return `<div id="channel-workbench"></div>
    <script id="channel-samples" type="application/json">${JSON.stringify(samples).replaceAll('<','\\u003c')}</script>`;
}
