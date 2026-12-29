// Pure VM. Timer callbacks and IPC are local functions, with no user input.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const vm = require("node:vm");
const test = require("node:test");
const source = fs.readFileSync(process.env.CHROMA_APP_JS || "ui/app.js", "utf8")
  .replace("\ninit().catch(", "\nif (false) init().catch(");
const baseline = !!process.env.CHROMA_APP_JS;
function fixture() {
  const timers = new Map(), calls = [];
  let serial = 0, time = 5000;
  const context = vm.createContext({
    window:{addEventListener() {}}, document:{querySelector:s=>s==="#dialog"?{}:null,addEventListener() {}},
    matchMedia:()=>({matches:false,addEventListener(){}}),
    performance:{now:()=>time}, structuredClone, paths:{},
    setInterval(fn,delay){timers.set(++serial,{fn,delay}); return serial;},
    clearInterval:id=>timers.delete(id),
    callMock:async (name,args)=>{
      calls.push({name,args});
      if (name==="inventory") return {devices:[],conflicts:[],displays:[]};
      if (name==="rgb.check") return {devices:[]};
      return [];
    },
  });
  const run = script => vm.runInContext(script,context);
  run(source);
  run("ready=true; drawMeters = render = () => {}; let frames=0; paint = () => frames++; call = callMock; zones=['board'];");
  return {run,timers,calls,step(ms){time+=ms; for(const t of timers.values()) if(t.delay===66)t.fn();}};
}

test("paused layers, muted and invisible views have no recurring frames", () => {
  const {run,timers,step} = fixture();
  for (const setting of [
    'scene().pausedLayers=["board"]', 'muted=true','document.hidden=true','mini=true','hidden=true',
  ]) {
    run('hidden=muted=mini=document.hidden=false; scene().layers=[{zones:["board"]}]; scene().pausedLayers=[]; '+setting+'; frames=0; updateAnimation()');
    for(let i=0;i<100;i++) step(66);
    if (baseline) console.log(setting,run("frames"));
    else {
      assert.equal(run("frames"),0);
      assert.equal(timers.size,0);
    }
  }
  run('hidden=false; frames=0; updateAnimation(); updateAnimation()');
  assert.equal(timers.size,1);
  step(66);
  assert.equal(run("frames"),1);
  run('scene().layers=[]; scene().mode="react"; pulse=performance.now(); updateAnimation()');
  for(let i=0;i<100;i++) step(66);
  if (!baseline) assert.equal(timers.size,0);
});

test("last enabled colour layer wins without evaluating covered layers", () => {
  const {run} = fixture();
  run('let blends=0; const original=mix; mix=(...args)=>{blends++;return original(...args)}; scene().layers=Array.from({length:20},(_,i)=>({zones:["board"],a:i===19?"#FF0000":"#000000",b:"#FFFFFF",at:50}));');
  assert.equal(run('colorFor("board",0)'),"#FF0000");
  if (baseline) console.log("blends", run("blends"));
  else assert.equal(run("blends"),1);
  assert.equal(run('scene().pausedLayers=["board"]; colorFor("board",0)'),"#A900FF");
});

test("bounded samples keep exact metrics, latest diagnostics and alert callbacks while hidden",()=>{
  const {run}=fixture();
  const bytes=run('hidden=true; let received=0; window.monitorTick=()=>received++; for(let i=0;i<1201;i++) window.onSample({timestamp:1800000000000+i*3000,cpu_temp:null,gpu_temp:54.3,pump_rpm:2111,cpu_load:29,liquid_temp:31.2,reasons:{cpu_temp:"Indisponible"},gpu_fans:[{index:0,percent:45,target_rpm:1450},{index:1,percent:45,target_rpm:1460}],cooling_control:{active:[{channel:"cpu",duty:71}]}}); JSON.stringify(history).length');
  console.log("history JSON (ASCII)",bytes);
  assert.equal(run("received"),1201);
  assert.equal(run("history.length"),1200);
  assert.equal(run("history[0].timestamp"),1800000003000);
  assert.equal(run("history.at(-1).gpu_temp"),54.3);
  assert.equal(run("sample.cooling_control.active[0].duty"),71);
  if (!baseline) assert.equal(run("history[0].cooling_control"),undefined);
});

test("time rules work without process scans, executable rules query each name once",async()=>{
  const {run,calls} = fixture();
  await run('S.rules = [{start:"00:00",end:"00:00",name:"Bureau"}]; rules()');
  assert.equal(run("S.active"),"Bureau");
  if (baseline) console.log("clock requests",calls.length);
  else assert.equal(calls.length,0);
  calls.length=0;
  await run('S.rules=[{exe:"Game.exe"},{exe:"Game.exe"}]; rules()');
  assert.equal(run("S.active"),"Violet");
  assert.equal(calls.length,1);
  if (!baseline) assert.deepEqual([...calls[0].args.names],["Game.exe"]);
});

if (!baseline) test("inventory resumes once, skips overlap and remains active for armed rules",async()=>{
  const {run,calls}=fixture();
  await run("zones=[]; hidden=true; pollDevices()");
  assert.equal(calls.length,0);
  await run("hidden=false; Promise.all([pollDevices(),pollDevices()])");
  assert.equal(calls.filter(c=>c.name==="rgb.check").length,1);
  assert.equal(calls.filter(c=>c.name==="inventory").length,1);
  await run("hidden=true; rulePermit=true; lastCheck=0; pollDevices()");
  assert.equal(calls.filter(c=>c.name==="rgb.check").length,2);
});
