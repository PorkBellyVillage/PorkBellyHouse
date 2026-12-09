(() => {
  const scenes = {
    linked:'手动关联 · USB 直连', independent:'两只独立接收器', spare:'一只空闲备用机',
    wireless:'自动加入 · 无线供电', standby:'自动加入 · 待命', weak:'自动加入 · 信号弱',
    lost:'手动关联 · 无应答', missing:'主机已拔出', starting:'中继启动中', searching:'中继搜索中',
    full:'R1、R2 均已占用', reading:'等待读取角色', legacy:'旧固件', busy:'无法打开 USB',
    failure:'关联时主机写入失败'
  };
  const devices=JSON.parse(document.getElementById('slot-samples').textContent).map(window.SlotViews.receiverModel);
  const network=['0x48DC6810','0x9C2F40A7'];
  const key='pbh-prototype/repeater/v1';
  const port=(peer,health='live',auto=false)=>({peer,health,auto,on:true});
  function create(scene) {
    const nodes=devices.map(()=>({usb:true,access:'ready',allow:true,ports:[null,null],parent:null}));
    const [a,b]=nodes;
    const state={scene,nodes,host:1,inspect:0,placement:false,setup:null,fault:scene==='failure',notice:''};
    if(!['independent','spare','reading','legacy','busy','failure'].includes(scene)) {
      a.parent={host:1,slot:0};
      const auto=['weak','wireless','standby'].includes(scene);
      b.ports[0]=port(0,['weak','lost','standby','starting','searching'].includes(scene)?scene:'live',auto);
      if(auto||scene==='lost') a.usb=false;
      if(scene==='missing') b.usb=false;
      if(scene==='full') b.ports[1]=port(null,'standby',true);
    }
    if(['reading','legacy','busy'].includes(scene)) a.access=scene;
    return state;
  }
  let state=create('linked');
  try {
    const saved=JSON.parse(sessionStorage.getItem(key));
    if(saved && Object.hasOwn(scenes,saved.scene) && saved.nodes?.length===2 && saved.nodes.every(n=>n.ports?.length===2)) state=saved;
  } catch { /* Offline storage is optional. */ }
  const rows=i=>state.scene==='spare'&&i===0?[]:devices[i].slots;
  const paired=i=>rows(i).filter(Boolean).length;
  const online=i=>rows(i).filter(s=>s?.online).length;
  const reachable=i=>state.nodes[i].usb && state.nodes[i].access==='ready';
  const role=i=>state.nodes[i].parent?'中继器':paired(i)||state.nodes[i].ports.some(p=>p?.on)?'主机':'备用机';
  function reason(host,peer,slot) {
    const h=state.nodes[host],r=state.nodes[peer];
    if(!reachable(host)||!reachable(peer)) return '关联需要两只支持中继的接收器同时通过 USB 连接。';
    if(host===peer||h.parent) return '请选择独立的主机和候选接收器。';
    if(r.parent) return devices[peer].name+' 已关联 R'+(r.parent.slot+1)+'，需再接入一只接收器。';
    if(!r.allow) return '请先在候选设备上启用「允许成为中继」。';
    if(h.ports[slot]) return '该中继位已经被占用。';
    if(paired(peer)&&!paired(host)) return '应使用有配对设备的接收器作为主机。';
    return '';
  }
  function save() {
    try {sessionStorage.setItem(key,JSON.stringify(state));} catch { /* Session remains interactive. */ }
  }
  let buckets=new Map();
  function choose(scene) {state=create(scene);buckets=new Map();save();}
  function portState(p) {
    if(!p) return 'empty';
    if(!p.on) return 'off';
    if(p.health==='starting'||p.health==='searching') return 'lost';
    return p.health;
  }
  function telemetry(p) {
    const status=portState(p);
    const samples={live:[0.2,28,26,24],weak:[3.4,20,12,10],standby:[9.6,0,0,0],lost:[12.8,18,0,0],off:[null,0,0,0]};
    const readings=samples[status]||[null,0,0,0];
    if(p?.lastAnswerAt && (p.peer==null||!p.on)) readings[0]=Number(((Date.now()-p.lastAnswerAt)/1000).toFixed(1));
    return readings;
  }
  function loss(host,i) {
    const s=rows(host)[i];
    if(!s?.online||!Number.isFinite(parseFloat(s.loss))) return null;
    const base=Math.max(0,parseFloat(s.loss)),ratio=Number((i%2?7.6:4.8).toFixed(1));
    const statuses=state.nodes[host].ports.map(portState);
    const saved=statuses.includes('live')?ratio:statuses.includes('weak')?ratio*.4:0;
    // Each mock route starts with the shared receiver's post-recovery loss.
    const own=state.scene==='standby'?base:Math.min(100,base+ratio);
    const merged=Math.max(0,own-saved);
    const polls=Number(s['imu-hz'])||200;
    return {own,merged,saved:own-merged,polls};
  }
  function bucket(host,i,s) {
    const id=host+'/'+i+'/'+(s.pairId||s['device-id']);
    if(!buckets.has(id)) buckets.set(id,[{n:0,sum:0},{n:0,sum:0}]);
    return buckets.get(id);
  }
  function sample() {
    state.nodes.forEach((h,host)=>{
      if(!reachable(host)||h.parent) return;
      const on=h.ports.some(p=>p?.on);
      rows(host).forEach((s,i)=>{
        const m=loss(host,i);
        if(m) {const item=bucket(host,i,s)[+on];item.sum+=m.merged;item.n++;}
      });
    });
  }
  function cycleReadings(host) {
    const n=state.nodes[host].ports.filter(p=>p?.on).length, reserve=n*500;
    const cycle=online(host)*1450+900+reserve;
    return {reserve,cycle,frequency:Math.round(1e6/cycle)};
  }
  function link(host,peer,slot) {
    const why=reason(host,peer,slot);
    if(why) return why;
    const r=state.nodes[peer], h=state.nodes[host];
    r.parent={host,slot};
    h.ports[slot]=port(peer);
    if(state.fault) {
      state.fault=false;h.ports[slot].on=false;h.ports[slot].needsActivation=true;
      return '设备角色已写入，主机未确认启用。请在该中继位重试启用，或让接收器恢复独立。';
    }
    state.setup={host,peer,slot,stage:'usb'};state.placement=true;
    return devices[peer].name+' 已关联到 R'+(slot+1)+'，可以开始放置。';
  }
  function autoJoin(host,peer,slot) {
    if(reason(host,peer,slot)||paired(peer)||!online(host)) return false;
    state.nodes[peer].parent={host,slot};
    state.nodes[host].ports[slot]=port(peer,'live',true);
    return true;
  }
  function detach(peer,clearHost) {
    const r=state.nodes[peer], ref=r.parent;
    if(!ref) return;
    const p=state.nodes[ref.host].ports[ref.slot];
    if(p) {
      if(p.auto) state.nodes[ref.host].ports[ref.slot]=null;
      else {
        // A manual socket stays known after its last answer, even after its mask bit is cleared.
        const age=telemetry(p)[0];
        p.lastAnswerAt=age==null?null:Date.now()-age*1000;
        if(clearHost&&reachable(ref.host))p.on=false;
        p.peer=null;p.health='lost';delete p.needsActivation;
        if(!p.on&&!p.lastAnswerAt)state.nodes[ref.host].ports[ref.slot]=null;
      }
    }
    r.parent=null;state.setup=null;
  }
  function expireKnownPorts() {
    let changed=false;
    for(const h of state.nodes) h.ports.forEach((p,k)=>{
      if(p&&!p.auto&&p.peer==null&&!p.on&&Date.now()-(p.lastAnswerAt||0)>=600000) {
        h.ports[k]=null;changed=true;
      }
    });
    return changed;
  }
  window.RepeaterModel={devices,network,scenes,get current(){return state;},rows,paired,online,reachable,role,reason,choose,save,portState,telemetry,cycleReadings,loss,bucket,sample,link,autoJoin,detach,expireKnownPorts};
})();
