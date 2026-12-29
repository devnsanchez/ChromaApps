// Isolated in-memory DOM. No browser, native application, hardware or input events.
// Dependency for this test only: jsdom 26.
const { JSDOM } = require("jsdom");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const code = fs.readFileSync("ui/cooling.js", "utf8");
const {window} = new JSDOM("<main></main>", {runScripts:"outside-only"});
window.structuredClone = structuredClone;
window.ResizeObserver = class { observe(){} disconnect(){} };
window.eval(code);
const $ = (selector) => window.document.querySelector(selector);
const idle = () => new Promise(resolve => setImmediate(resolve));
const definition = ["kraken_fan", "kraken_pump", "cha1", "cha2", "cha3", "cpu", "aio", "gpu"].map(id=>({
  id, control:id.startsWith("kraken") ? "kraken" : id==="gpu"?"gpu":"asus",
  source:id.startsWith("kraken")?"liquid":id==="gpu"?"gpu":"max",
  requirements:"Consignes de test", floor:id==="kraken_pump"?65:40
}));
const preset = (channel) => ({
  channel,source:definition.find(c=>c.id === channel).source,
  fixed:null,points:[[20,65],[50,100]],gpu_points:[[20,65],[85,100]],
  rise:0,fall:0,hysteresis:0,smoothing:0,
});
const settings = {cooling:{version:1,selected:"cha2",channels:{cha2:{preset:"balanced",profile:preset("cha2")}}}};
let sample = {timestamp:Date.now(),gpu_temp:42,firmware:"6.2",fan_rpm:1017,pump_rpm:2155,liquid_temp:32};
let delay, fail, dialog, sends=[], saved=0, notifications=[];
const checks={kraken:{available:true},gpu:{available:true,fans:2,min:40},asus:{available:false,message:"Windows refuse cet accès"}};
let session={active:[],connected:true,elevated:true,check:{...checks,asus:{available:true,channels:["cha2"]}},
  sample:{cpu_temp:46,cha2_rpm:920}};
const api={
  inventory:()=>({board:"ROG STRIX B550-F GAMING",gpu:"NVIDIA",devices:[{id:"kraken"}]}),
  sample:()=>sample, getSettings:()=>settings, save:async()=>saved++, toast:v=>notifications.push(v),
  dialog:(title,body,label,callback)=>{dialog={title,body,label,callback}},
  call:async(action,args={})=>{
    switch(action) {
      case "cooling.catalog":return {channels:definition,limits:{cpu:85,gpu:85,max:85,liquid:50}};
      case "cooling.preset":return preset(args.channel);
      case "cooling.check":return checks;
      case "cooling.validate":return {profile:args.profile};
      case "cooling.preview":
      case "cooling.simulate":return args.profile.source==="max" && !args.sample.cpu_temp
        ? {fault:"missing",reason:"CPU absent"} : {duty:73,reason:"simulation"};
      case "cooling.kraken_plan":return {rows:[[20,50,65],[50,100,100]]};
    }
    assert.equal(args.confirm,true);
    if (["cooling.apply","cooling.kraken_apply","cooling.kraken_full"].includes(action)) assert.equal(args.approvedAction,action);
    sends.push([action,structuredClone(args)]);
    if (delay) await delay;
    if (fail) throw new Error("Gestionnaire externe");
    if (action==="cooling.apply") session={...session, active:[{channel:args.profile.channel, duty:73}]};
    if (action==="cooling.restore") session={...session, active:[]};
    if (action==="cooling.disconnect") return {connected:false,elevated:false,active:[]};
    if (action.startsWith("cooling.kraken_")) return {message:"Courbes envoyées, non relisibles"};
    return session;
  }
};
// Call the module's handlers as ordinary functions, without dispatching
// input events. Confirmation is a separate, explicitly invoked callback.
const invoke = async (id) => {
  const el = $(id);
  assert(el, id);
  assert(!el.disabled && !el.hidden,id+" unavailable");
  await el.onclick();
  await idle();
};
const confirm = async () => { const d=dialog;dialog=null;await d.callback();await idle(); };
const sleep = n => new Promise(resolve => setTimeout(resolve, n));
async function settle() {
  for (let i=0; i<200 && window.coolingBusy(); ++i) await sleep(10);
  assert(!window.coolingBusy(), "les envois doivent se terminer");
  await idle();
}
async function test(){
  await window.drawCooling($("main"),api);
  await idle();
  assert.equal($("#cc-sim").getAttribute("aria-pressed"),"true");
  assert.equal(sends.length,0);
  await invoke("#cc-real");
  assert.match($("#cc-detail").textContent,/refuse/);
  assert($("#cc-retry").disabled);
  assert(!$("#cc-save") && !$("#cc-send"));
  await invoke("#cc-sim");
  assert(!$("#cc-retry") && !$("#cc-access") && !$("#cc-full"));
  await invoke('#cc-presets button[value="performance"]');
  $("#cc-fixed").onchange({target:{checked:true}});
  await invoke("#cc-real");
  assert(!$("#cc-fixed").checked);
  assert.equal(saved,0);
  await invoke("#cc-access");
  assert.equal(sends.length,0);
  await confirm();
  assert.match($("#cc-live").textContent,/920/);
  assert.match($("#cc-method").textContent,/à vérifier/);
  const direct = {readable:true, channels:["cha2","aio"], verified:false, reasons:{cha1:"Mode non reconnu."}};
  const boardSample = (provider, source, sensor, rpm) => ({
    ...sample, cpu_temp:45, cpu_sensor:sensor, board_provider:source, cha2_rpm:rpm,
    cooling_control:{...session,check:{...checks,asus:{provider, direct, available:true,channels:["cha2","aio"]}}},
  });
  window.coolingTick(boardSample("asus","acpi","TSI0",0));
  await idle();
  assert.match($("#cc-method").textContent,/AsusFanControlService/);
  assert.match($("#cc-detail").textContent,/TSI0 via ACPI/);
  assert.match($("#cc-detail").textContent,/0 tr\/min.*prise libre/);
  assert.match($("#cc-board").textContent,/évite les écritures ACPI concurrentes/);
  assert.match($("#cc-board").textContent,/CHA_FAN2.*rétablissement.*à vérifier/);
  window.coolingTick(boardSample("acpi","acpi","CPUTIN",920));
  await idle();
  assert.match($("#cc-method").textContent,/Nuvoton via ACPI/);
  assert.match($("#cc-detail").textContent,/CPUTIN \(socket\)/);
  assert.doesNotMatch($("#cc-detail").textContent,/prise libre/);
  assert.match($("#cc-board").textContent,/Smart Fan IV.*BIOS.*60 %.*70 °C/);
  await invoke('[data-cc-channel="aio"]');
  assert.match($("#cc-board").textContent,/100 %.*AIO_PUMP/);
  await invoke('[data-cc-channel="cha1"]');
  assert.match($("#cc-board").textContent,/Mode non reconnu/);
  assert($("#cc-retry").disabled);
  await invoke('[data-cc-channel="cha2"]');
  window.coolingTick(boardSample("asus","asus","ASUS",920));
  await idle();
  assert.match($("#cc-detail").textContent,/services ASUS en secours/);
  assert.doesNotMatch($("#cc-detail").textContent,/CPUTIN/);
  assert.equal(sends.length,1);
  assert.equal(saved,0);
  await invoke('#cc-presets button[value="performance"]');
  assert.equal(dialog,null);
  assert.equal(sends.length,1,"modifier ne doit pas transmettre");
  await invoke("#cc-retry");
  assert.equal(sends.length,1);
  assert.match(dialog.body,/CHA_FAN2/);
  const old = dialog;
  await confirm();
  assert.throws(()=>old.callback(),/expirée/);
  assert.equal(sends.length,2);
  assert.equal(saved,1);
  assert.equal(settings.cooling.channels.cha2.preset,"performance");
  assert.equal(sends[1][1].profile.channel,"cha2");
  assert.match($("#cc-state").textContent,/73/);
  assert.match($("#cc-live").textContent,/920/);
  let release;
  $("#cc-fixed").onchange({target:{checked:true}});
  const slider = $(".cc-fixed input");
  assert.equal(slider.min,"60");
  await idle();
  await invoke("#cc-retry");
  for (const value of [78,81,92]) slider.oninput({target:{value}});
  await assert.rejects(confirm(),/expirée/);
  assert.equal(sends.length,2,"aucune écriture pendant les déplacements");
  await settle();
  await invoke("#cc-retry");
  assert.match(dialog.body,/92 %/);
  delay=new Promise(resolve=>{release=resolve;});
  const sent=confirm();
  assert($("#cc-auto").disabled);
  delay=null;
  release();
  await sent;
  assert.equal(sends.length,3);
  assert.equal(sends.at(-1)[1].profile.fixed,92);
  assert.equal(settings.cooling.channels.cha2.profile.fixed,92);
  window.coolingTick({...sample,cpu_temp:45,cha2_rpm:1234,cooling_control:session});
  await idle();
  assert.match($("#cc-live").textContent,/1.234/);
  assert.equal(sends.length,3);
  await invoke("#cc-auto");
  await confirm();
  assert($("#cc-auto").hidden);
  await invoke('[data-cc-channel="gpu"]');
  assert.equal(sends.length,4);
  const point=$('[data-d="0"]');
  point.value=83;
  point.onchange();
  await settle();
  assert.equal(sends.length,4);
  await invoke("#cc-retry");
  await confirm();
  assert.equal(sends.at(-1)[1].profile.points[0][1],83);
  assert.equal(sends.at(-1)[1].profile.channel,"gpu");
  assert.equal(dialog,null);
  fail=true;
  await invoke('#cc-presets button[value="quiet"]');
  await invoke("#cc-retry");
  await assert.rejects(confirm(), /Gestionnaire externe/);
  assert.match($("#cc-warning").textContent,/Gestionnaire externe/);
  assert.equal(settings.cooling.channels.gpu.preset,"quiet");
  fail=false;
  await invoke("#cc-retry");
  await confirm();
  assert($("#cc-warning").hidden);
  await invoke("#cc-end");
  await confirm();
  await invoke('[data-cc-channel="kraken_fan"]');
  assert.match($(".cc-note").textContent,/USB sans NZXT CAM.*coupure.*pas garanties/);
  assert.match($("#cc-detail").textContent,/Pompe · Équilibré/);
  assert.match($("#cc-detail").textContent,/anciennes courbes/);
  const size=sends.length;
  window.coolingTick({...sample,kraken_cam_active:true,cooling_control:session});
  assert.match($("#cc-state").textContent,/Lecture seule/);
  assert($("#cc-retry").disabled && $("#cc-full").disabled);
  await invoke('#cc-presets button[value="performance"]');
  await settle();
  assert.equal(sends.length,size);
  window.coolingTick({...sample,kraken_cam_active:false,cooling_control:session});
  await invoke("#cc-sim");
  await invoke('[data-cc-channel="kraken_pump"]');
  $("#cc-fixed").onchange({target:{checked:true}});
  await invoke("#cc-real");
  assert.equal(sends.length,size);
  await invoke('#cc-presets button[value="balanced"]');
  await settle();
  assert.equal(sends.length,size);
  await invoke("#cc-retry");
  assert.match(dialog.body,/Radiateur.*Pompe/);
  assert.match(dialog.body,/20 °C.*50 %.*65 %/);
  window.coolingTick({...sample,kraken_cam_active:true,cooling_control:session});
  await assert.rejects(confirm(),/expirée/);
  assert.equal(sends.length,size);
  window.coolingTick({...sample,kraken_cam_active:false,cooling_control:session});
  await idle();
  await invoke("#cc-retry");
  await confirm();
  assert.equal(sends.length,size+1);
  assert.equal(dialog,null);
  assert.equal(sends.at(-1)[0],"cooling.kraken_apply");
  assert.equal(sends.at(-1)[1].live,true);
  assert.equal(sends.at(-1)[1].pump.channel,"kraken_pump");
  assert.equal(sends.at(-1)[1].pump.fixed,null);
  assert.equal(sends.at(-1)[1].fan.channel,"kraken_fan");
  assert.match($("#cc-warning").textContent,/non relisibles/);
  await invoke("#cc-full");
  assert.equal(sends.length,size+1);
  await confirm();
  assert.equal(sends.at(-1)[0],"cooling.kraken_full");
  await invoke("#cc-sim");
  for (const id of ["#cc-end","#cc-auto","#cc-retry","#cc-access","#cc-full"]) assert.equal($(id),null);
  assert.equal(sends.length,size+2);
  // An already prepared worker is idle until the very first actual edit.
  session = {...session,active:[],elevated:true,connected:true};
  sample = {...sample,cooling_control:session,cpu_temp:46};
  settings.cooling.selected="cha2";
  await window.drawCooling($("main"),api);
  await idle();
  assert(!$("#cc-access"), "nouvelle vue en simulation");
  await invoke("#cc-real");
  assert($("#cc-access").hidden);
  assert.equal(sends.length,size+2);
  const label=$('[data-map="name"]');
  label.value="Extracteur";
  label.oninput();
  await settle();
  assert.equal(sends.length,size+2);
  assert.equal(settings.cooling.channels.cha2.mapping.name,"Extracteur");
  await invoke('#cc-presets button[value="quiet"]');
  assert.equal(sends.length,size+2);
  await invoke("#cc-retry");
  await confirm();
  assert.equal(sends.length,size+3);
  assert.equal(sends.at(-1)[0],"cooling.apply");
  assert.equal(dialog,null);
  // A failure cannot be followed by an automatic retry.
  fail=true;
  $("#cc-fixed").onchange({target:{checked:true}});
  $(".cc-fixed input").oninput({target:{value:90}});
  await settle();
  await invoke("#cc-retry");
  await assert.rejects(confirm(), /Gestionnaire externe/);
  assert.equal(sends.length,size+4);
  assert.match($("#cc-warning").textContent,/Gestionnaire externe/);
  assert.equal(settings.cooling.channels.cha2.profile.fixed,90);
  fail=false;
  await invoke("#cc-retry");
  await confirm();
  assert.equal(sends.at(-1)[1].profile.fixed,90);
  assert($("#cc-warning").hidden);
  console.log("OK · simulation par défaut, confirmation unique, refus, dérive, secours, ASUS, NVIDIA et Kraken");
}
test().catch(error=>{console.error(error,notifications);process.exitCode=1;}).finally(()=>window.close());
