// Offline data adapter for the channel review. All frequencies are MHz.
const ChannelSample = (() => {
  const hops = Array.from({length:16}, (_,k)=>k);
  const mhz = k => 2404+5*k;
  const clamp = (n,lo,hi) => Math.max(lo,Math.min(n,hi));
  const defaults = () => ({bad:8,min:0,cutoff:20,quartile:false,lock:false});
  const grades = ['清洁','尚可','繁忙','拥挤'];
  const fresh = () => ({global:65535,rules:{},tuning:defaults(),adaptive:{}});
  const count = mask => hops.filter(k=>mask & (1<<k)).length;
  const wifi = k => k<=3?'Wi-Fi 1':k>=5&&k<=8?'Wi-Fi 6':k>=10&&k<=13?'Wi-Fi 11':'—';
  const minAllowed = d => d.fw>0 && d.fw<48 ? 8 : 5;
  const canPolicy = d => d.fw===0 || d.fw>=47;
  const canTune = d => d.fw>=52;
  const maskOf = keys => keys.reduce((mask,k)=>mask|(1<<k),0);
  function allowed(config,d) {
    const rule=config.rules[d.serial];
    if (!rule) return config.global;
    return rule.mode==='black' ? 65535 ^ rule.mask : rule.mask;
  }
  function setMode(config,d,mode) {
    const mask=allowed(config,d);
    if (mode==='auto') delete config.rules[d.serial];
    else config.rules[d.serial]={mode,mask:mode==='black'?65535^mask:mask};
  }
  function setAllowed(config,d,mask) {
    const rule=config.rules[d.serial];
    if (rule) rule.mask=rule.mode==='black'?65535^mask:mask;
    else config.global=mask;
  }
  function validateConfig(value) {
    const mask=n=>Number.isInteger(n)&&n>=0&&n<=65535;
    const t=value?.tuning;
    if (!mask(value?.global)||!value.rules||typeof value.rules!=='object'||!t) return fresh();
    if (!Object.values(value.rules).every(r=>r&&['black','white'].includes(r.mode)&&mask(r.mask))) return fresh();
    if (!Number.isInteger(t.bad)||t.bad<2||t.bad>25||!Number.isInteger(t.cutoff)||t.cutoff<10||t.cutoff>50||
        !Number.isInteger(t.min)||(t.min!==0&&(t.min<3||t.min>16))||typeof t.lock!=='boolean'||typeof t.quartile!=='boolean') return fresh();
    const adaptive=value.adaptive;
    const enabled=adaptive && typeof adaptive==='object' && !Array.isArray(adaptive)
      ?Object.entries(adaptive).filter(([,on])=>on===true):[];
    return {...value,adaptive:Object.fromEntries(enabled)};
  }
  // Runtime exclusions never become entries in the user's persisted channel policy.
  function newAdaptation() {
    return {held:0,round:0,bad:hops.map(()=>0),good:hops.map(()=>0),samples:[],events:[]};
  }
  function observeChannels(state,samples,allowed,floor,now,home=65535) {
    state.round++;
    state.samples=samples;
    state.held &= allowed;
    const permitted=count(allowed & ~state.held);
    const homeAvailable=count(home & allowed & ~state.held);
    let recover,avoid;
    for(const k of hops) {
      const s=samples[k],flag=1<<k;
      const valid=Boolean(allowed & flag) && Number.isFinite(s?.busy);
      const bad=valid && (s.busy>=65 || (Number.isFinite(s.loss) && s.loss>=8));
      const good=valid && s.busy<=25 && (s.loss==null || s.loss<=2);
      state.bad[k]=bad?state.bad[k]+1:0;
      state.good[k]=good?state.good[k]+1:0;
      if(state.held & flag) {
        if(state.good[k]>=4 && recover===undefined) recover=k;
      } else if(state.bad[k]>=3 && permitted>floor && (!(home & flag)||homeAvailable>floor)) {
        if(avoid===undefined || s.busy>samples[avoid].busy) avoid=k;
      }
    }
    const k=recover??avoid;
    if(k===undefined) return;
    const restored=recover!==undefined;
    if(restored) state.held &= ~(1<<k);else state.held |= 1<<k;
    state.events.unshift({k,restored,...samples[k],at:now});
    state.events.length=Math.min(state.events.length,6);
    state.bad[k]=state.good[k]=0;
  }
  // Deterministic RF windows for the offline demo. Only the fixture knows when interference moves.
  function adaptiveSample(d,state) {
    const epoch=Math.floor(state.round/12), phase=state.round%12;
    const hotspot=d.active[epoch%d.active.length];
    return hops.map(k=>{
      const drift=Math.round(3*Math.sin(state.round+k));
      const busy=k===hotspot?(phase<5?78:12)+drift:clamp(d.busy[k]+drift,0,100);
      const receiving=d.online && (d.measured & (1<<k)) && !(state.held & (1<<k));
      const loss=receiving?(busy>=65?9.2:0.4):null;
      return {busy,loss};
    });
  }
  function addSweep(d,previous,seed=0) {
    const passes=(previous?.passes??0)+1;
    // Deterministic pseudo-measurements let quick, peak-hold and continuous scans share the accumulator.
    const bins=Array.from({length:81},(_,i)=>{
      const k=clamp(Math.round((i-4)/5),0,15);
      const delta=Math.abs(i-(4+5*k));
      const chance=clamp(d.busy[k]-delta*2,0,100);
      const strong=(passes*37+seed*13+i*3)%100<chance;
      const noise=strong ? -74+Math.round(chance*.32) : -96+Math.round(chance*.18);
      const value=noise+Math.round(2*Math.sin(i+passes+seed));
      const old=previous?.bins[i],sum=(old?.sum??0)+value,hits=(old?.hits??0)+Number(value>-75);
      return {peak:Math.max(old?.peak??-100,value),avg:-Math.round(-sum/passes),busy:Math.round(hits*100/passes),sum,hits};
    });
    return {bins,passes,at:Date.now()};
  }
  function makeScan(d,passes) {
    let scan=null;
    for (let i=0;i<passes;i++) scan=addSweep(d,scan);
    return scan;
  }
  function rfAt(scan,k) {
    if (!scan) return null;
    const bins=scan.bins.slice(3+5*k,6+5*k).filter(x=>x!=null);
    if (!bins.length) return null;
    const peak=Math.max(...bins.map(b=>b.peak)),busy=Math.max(...bins.map(b=>b.busy));
    const avg=-Math.round(bins.reduce((n,b)=>n-b.avg,0)/bins.length);
    const score=Math.round(60*clamp((peak+95)/45,0,1)+40*busy/100);
    const grade=peak>-60||busy>=65?3:peak>-72||busy>=35?2:peak>-82||busy>=15?1:0;
    return {peak,avg,busy,score,grade};
  }
  function init(data) {
    return data.map((input,i)=>{
      const d={...input,fw:Number(input.fw),mode:'hybrid',sort:true,scanJob:null,session:null,report:null,
        home:maskOf([...input.active,...(i?[3,13]:[5,9])]),measured:maskOf(input.active),sampleWindow:input.online?60:0};
      d.scan=makeScan(d,12); d.scan.at-=12000;
      d.stats=hops.map(k=>{
        const present=Boolean(d.home&(1<<k)) && d.online>0;
        const paused=present&&!d.active.includes(k);
        const avg=present?(paused?11.2:k===6?8.6:(k%4+1)*.16):0;
        return {current:d.active.includes(k)&&present?(k===6?9:(k%3)*.3):null,
          avg,peak:Math.ceil(avg*1.7),samples:present?28:0,drops:paused?2:0,seconds:paused?9:0};
      });
      return d;
    });
  }
  function highLoss(d,mask,bad) {
    const order=hops.filter(k=>d.stats[k].samples>=3 && d.stats[k].avg>Math.max(4,bad)).sort((a,b)=>d.stats[b].avg-d.stats[a].avg);
    for (const k of order) if (count(mask)>Math.max(minAllowed(d),6)) mask &= ~(1<<k);
    return mask;
  }
  function cleanest(d) {
    const rf=hops.map(k=>rfAt(d.scan,k));
    let mask=maskOf(hops.filter(k=>!rf[k]||rf[k].grade<2));
    if (count(mask)<Math.max(minAllowed(d),6)) {
      const order=[...hops].sort((a,b)=>(rf[a]?.score??0)-(rf[b]?.score??0));
      mask=maskOf(order.slice(0,Math.max(minAllowed(d),6)));
    }
    return mask;
  }
  function assess(rf,stats,elapsed) {
    const {avg,peak,samples,drops,seconds}=stats;
    if (!(samples||drops||seconds)) return rf ? {score:rf.score,grade:rf.grade} : {score:0,grade:null};
    const ratio=clamp(seconds/Math.max(1,elapsed),0,1);
    const real=clamp((samples?clamp(avg*4,0,60)+clamp(peak/2,0,15):0)+clamp(drops*14+ratio*55,0,50),0,100);
    const score=Math.round(rf?Math.max(.65*real+.35*rf.score,.85*real,.75*rf.score):real);
    let grade=score>=60||avg>=14||drops>=3||ratio>=.4?3:score>=35||avg>=7||drops>=2||ratio>=.2?2:score>=15||avg>=3||drops>=1?1:0;
    if (rf?.grade===3) grade=Math.max(grade,2);
    return {grade,score};
  }
  function collect(d,tuning=defaults()) {
    const s=d.session;
    s.elapsed++;
    if (s.mode!=='passive' && (s.mode==='rf'||s.elapsed%4===1||!d.online)) {
      s.rfPasses++;
      s.rfScan=addSweep(d,s.rfScan);
      d.scan=s.rfScan;
    }
    if (d.online) {
      s.lossTicks++;
      let active=d.measured;
      // Replay a short pause on the busiest active hop during longer review sessions.
      const busiest=hops.filter(k=>d.measured&(1<<k)).sort((a,b)=>(d.stats[b].current??0)-(d.stats[a].current??0))[0];
      if (!tuning.lock && busiest!==undefined && s.elapsed%8>=4 && s.elapsed%8<=5) active &= ~(1<<busiest);
      d.stats.forEach((now,k)=>{
        const row=s.stats[k];
        if (active&(1<<k)) {
          const loss=now.current??0;
          row.avg=(row.avg*row.samples+loss)/(row.samples+1);
          row.peak=Math.max(row.peak,Math.ceil(loss));
          row.samples++;
        } else if (d.home&(1<<k)) {
          if (s.previousActive&(1<<k)) row.drops++;
          row.seconds++;
        }
      });
      s.previousActive=active;
    }
  }
  function startSession(d) {
    d.report=null;
    d.session={mode:d.mode,elapsed:0,rfPasses:0,lossTicks:0,rfScan:null,previousActive:d.measured,stats:hops.map(()=>({avg:0,peak:0,samples:0,drops:0,seconds:0}))};
  }
  function finishSession(d) {
    const s=d.session;
    d.session=null;
    if (!(s.rfPasses||s.lossTicks)) return;
    const rows=hops.map(k=>{
      const rf=rfAt(s.rfScan,k),stats=s.stats[k];
      return {k,rf,...stats,...assess(rf,stats,s.elapsed)};
    });
    d.report={rows,mode:s.mode,elapsed:s.elapsed,rfPasses:s.rfPasses,lossTicks:s.lossTicks};
  }
  function recommended(d,mask) {
    const rows=d.report.rows;
    let result=maskOf(rows.filter(r=>r.grade===null?mask&(1<<r.k):r.grade<2).map(r=>r.k));
    const ordered=[...rows].sort((a,b)=>(a.grade===null?50:a.score)-(b.grade===null?50:b.score) ||
      Number(!!(mask&(1<<b.k)))-Number(!!(mask&(1<<a.k))) || a.k-b.k);
    for (const {k} of ordered) if (count(result)<Math.max(minAllowed(d),6)) result|=1<<k;
    return result;
  }
  return {hops,mhz,grades,defaults,fresh,count,wifi,minAllowed,canPolicy,canTune,allowed,setMode,setAllowed,validateConfig,newAdaptation,observeChannels,adaptiveSample,addSweep,rfAt,init,highLoss,cleanest,startSession,collect,finishSession,recommended};
})();
