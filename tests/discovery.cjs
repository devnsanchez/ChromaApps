// Render the templates in a plain VM, without a WebView, USB or Windows session.
const test = require("node:test");
const assert = require("node:assert/strict");
const vm = require("node:vm");
const fs = require("node:fs");
const cooling = fs.readFileSync("ui/cooling.js", "utf8");
const source = fs.readFileSync("ui/app.js", "utf8")
  .replace("\ninit().catch(", "\nif (false) init().catch(");
function fixture() {
  const nodes = { "#main":{}, "#theme":{}, "#closeToTray":{}, "#startup":{}, "#dialog":{} };
  const context = vm.createContext({
    window:{addEventListener() {}}, document:{addEventListener() {}, querySelector:s=>nodes[s] || null},
    matchMedia:()=>({addEventListener() {}}), paths:{}, structuredClone,
  });
  const run = script => vm.runInContext(script, context);
  run(cooling);
  run(source);
  run("zones=[]; inv={devices:[], conflicts:[], displays:[]}; S=normalize({version:1});");
  return {run, render: code => { run(code); return nodes["#main"].innerHTML; }};
}

function hotplug() {
  const {run} = fixture();
  run(`
    let usb = [], operations = [], paints = 0, notices = 0;
    ready = true; page = "diagnostic";
    render = () => ++paints;
    notify = () => ++notices;
    call = async name => {
      operations.push(name);
      if (name === "inventory") return {devices:usb, conflicts:[], displays:[]};
      if (name === "razer.check") return { lights:{dock:{ready:true}}, lastRead:[{zone:"dock"}] };
      if (["rgb.check","aura.status","direct.status","cam_direct.status"].includes(name)) return {};
      throw Error("Unexpected action " + name);
    };
  `);
  return run;
}

test("HID sample refreshes the dock on connection and clears stale status on disconnection", async () => {
  const run = hotplug();
  await run("discoverRazer([])");
  assert.equal(run("operations.length"),0);
  await run('usb = [{usb:"1532:007E", zones:["dock"]}]; discoverRazer([126])');
  assert.equal(run('zoneState("dock")'),"USB direct");
  assert.equal(run("zones.join()"),"dock");
  const count = run("operations.length");
  await run("discoverRazer([126])");
  await run("discoverRazer(undefined)");
  assert.equal(run("operations.length"),count);
  await run("usb = []; discoverRazer([])");
  assert.equal(run("zones.length"),0);
  assert.equal(run("razer.lastRead"),undefined);
  assert.equal(run("notices"),2);
  assert.equal(run('operations.filter(k => k === "razer.check").length'),1);
  assert.equal(run('operations.some(k => /live|apply|save/.test(k))'),false);
});

test("HID scans wait for idle and ignore stale replies after a newer verification", async () => {
  const run = hotplug();
  for (const flag of ["busy","moving","closing","hidden","dlg.open","stream","window.chromaSmoke"]) {
    await run(flag + " = true; discoverRazer([126])");
    run(flag + " = false");
  }
  assert.equal(run("operations.length"),0);
  await run('usb = [{usb:"1532:007E", zones:["dock"]}]; Promise.all([discoverRazer([126]),discoverRazer([126])])');
  assert.equal(run('operations.filter(k => k === "inventory").length'),1);
  const pending = run("let done; call = () => new Promise(resolve => done = resolve); readRazer()");
  run("++razerRead; done({lights:{dock:{ready:false}}})");
  assert.equal(await pending,false);
  assert.equal(run('zoneState("dock")'),"USB direct");
});

test("generic PC shows the actual detected managers and never invents ASUS or Kraken controls", () => {
  const {run,render}=fixture();
  run('inv.conflicts=[{id:"fancontrol",name:"Fan Control",installed:true,known:true,capabilities:["cooling"]},{id:"openrgb",name:"OpenRGB",running:true,capabilities:["lighting"]}]');
  for (const page of ["home()", "settingsPage()", "migration()", "diagnostic()"]) {
    const html = render(page);
    for (const label of ["Fan Control","Ventilation","OpenRGB","Éclairage"]) assert.ok(html.includes(label));
    assert.doesNotMatch(html, /B550|Armoury|ASUS|Kraken|NZXT/);
  }
  assert.match(render("settingsPage()"), /Mettre à jour/);
  assert.match(render('inv.displays=[{model:"Generic 4K"}];display()'), /Generic 4K/);
  assert.doesNotMatch(render("display()"), /PG32UCDMR/);
});

test("unknown permissions and a missing version are not reported as proof of control", () => {
  const {run}=fixture();
  run('inv.conflicts = [{known:false,installed:false,name:"Undetected"},{known:false,installed:true,name:"RGB <test>",version:null}]');
  const html = run("managersPanel()");
  assert.match(html,/Accès limité/);
  assert.match(html,/Activité inconnue/);
  assert.match(html,/RGB &lt;test&gt;/);
  assert.doesNotMatch(html,/Undetected|<test>|null/);
});

test("la migration distingue la lecture ACPI, le service de commande et les courbes non testées", () => {
  const {run,render}=fixture();
  run(`zones=["board","ring"];
    const direct={readable:true, channels:["cha2","cpu"], verified:false};
    sample={board_provider:"acpi", cpu_sensor:"TSI0", cpu_temp:48, cha2_rpm:0,
      kraken_online:true, kraken_cam_active:true, pump_rpm:2160, fan_rpm:1000, liquid_temp:31,
      cooling_control:{check:{asus:{available:true,provider:"asus",direct}}}};`);
  const html=render("migration()");
  assert.match(html,/TSI0 via ACPI.*AsusFanControlService/);
  assert.match(html,/CHA_FAN2.*rétablissement.*à vérifier/);
  assert.match(html,/0 tr\/min.*prise libre/);
  assert.match(html,/NZXT CAM actif, lecture seule/);
  assert.match(html,/sans NZXT CAM.*coupure.*pas garanties/);
  assert.doesNotMatch(html,/À conserver pour le refroidissement/);
  run('sample.cooling_control.check.asus.provider="acpi"');
  assert.match(render("migration()"),/Nuvoton via ACPI/);
  run('sample = {cpu_temp:45,kraken_online:true,cooling_control:{check:{asus:{direct:{readable:false,message:"Échec <test>"}}}}}');
  const absent=render("migration()");
  assert.match(absent,/origine à vérifier.*carte mère à vérifier.*Échec &lt;test&gt;/);
  assert.match(absent,/Mesures USB du Kraken à vérifier/);
  assert.doesNotMatch(absent,/TSI0|Nuvoton|CHA_FAN2|<test>/);
});
