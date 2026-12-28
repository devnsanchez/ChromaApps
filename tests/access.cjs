// Isolated application logic only. No WebView, USB, process or input device.
const test = require("node:test");
const assert = require("node:assert/strict");
const vm = require("node:vm");
const fs = require("node:fs");
const source = fs.readFileSync("ui/app.js", "utf8")
  .replace("\ninit().catch(", "\nif (false) init().catch(");
function fixture(inputs = {"#dialog":{}}) {
  const calls = [], writes = [], commands = [], saves = [];
  const context = vm.createContext({
    window:{addEventListener() {}}, paths:{},
    document:{querySelector:s => inputs[s] || null, querySelectorAll:() => [], addEventListener() {}},
    structuredClone, setTimeout, clearTimeout, performance,
    matchMedia:() => ({addEventListener() {}}),
    send(cmd) { commands.push(cmd); },
    callMock:async (name, args) => {
      if (name === "settings.save") {saves.push(structuredClone(args.value)); return {ok:true};}
      calls.push(name);
      assert.equal(args.confirm, true);
      assert(["rgb.live","aura.apply"].includes(name));
      writes.push(structuredClone(args));
      return {results:Object.entries(args.colors).map(([zone,color])=>({zone,color,ok:true,verified:args.settled}))};
    },
  });
  const run = script => vm.runInContext(script, context);
  run(source);
  run(`
    call = callMock; command = send; render = paint = () => {};
    zones = ["board","ring","logo","keyboard","mouse","dock"];
    selection = [...zones]; ready = true; S.boardLeds = 120; S.outputMethod = "gen1";
  `);
  async function idle() {
    const limit = Date.now()+10000;
    while (run("!!(liveBusy() || settling() || liveSaveTimer || pendingSaves)")) {
      assert(Date.now()<limit,"file d’envoi bloquée");
      await new Promise(resolve=>setTimeout(resolve,10));
    }
  }
  return {run, inputs, calls, writes, commands, saves, idle};
}

test("both themes use the suite surfaces, text, controls and focus", () => {
  const css = fs.readFileSync("ui/style.css", "utf8");
  const palettes = [...css.matchAll(/:root(?:\.light)?\s*\{([^}]+)\}/g)];
  assert.equal(palettes.length, 2);
  const expected = [
    ["111419","191d23","242a32","303740","8795a5","f2f5f8","aab5c2","101b25","c8e5ff","92c8f6"],
    ["f2f5f8","ffffff","e6ebf0","d3dae0","697786","18222c","505f6f","ffffff","114574","185a8d"],
  ];
  for (const [index, [, declarations]] of palettes.entries()) {
    const palette = Object.fromEntries([...declarations.matchAll(/--(\w+):\s*#([\da-f]+);/gi)]
      .map(([, name, value]) => [name, value]));
    const roles = ["bg", "panel", "card", "line", "border", "text", "muted", "on", "focus", "accent"];
    assert.deepEqual(roles.map(role => palette[role]), expected[index]);
  }
});

test("the frame and the web view resolve the same theme without an RGB operation", () => {
  const {run, calls, writes} = fixture();
  run(`
    let systemLight, cssLight, nativeLight;
    document.documentElement = {classList:{toggle(name, on) { if (name === "light") cssLight = on; }}};
    matchMedia = () => ({matches:systemLight});
    command = (name, payload) => { if (name === "frameTheme") nativeLight = payload.light; };
  `);
  for (const [mode, system, expected] of [
    ["dark", true, false], ["light", false, true], ["system", true, true], ["system", false, false],
  ]) {
    run(`S.theme = "${mode}"; systemLight = ${system}; cssLight = nativeLight = null; theme()`);
    assert.equal(run("cssLight"), expected);
    assert.equal(run("nativeLight"), expected);
  }
  assert.deepEqual(calls, []);
  assert.deepEqual(writes, []);
});

test("un geste envoie immédiatement aux trois contrôleurs, sans dialogue ni suspension", async () => {
  const {run, calls, writes, saves, idle} = fixture();
  run('scene().locked=["dock"]; selection.push("monitor"); setColor("#123456")');
  assert.deepEqual(calls, ["rgb.live","rgb.live","rgb.live"]);
  assert.deepEqual(writes.map(r=>r.colors), [
    {board:"#123456"}, {ring:"#123456",logo:"#123456"}, {keyboard:"#123456",mouse:"#123456"}
  ]);
  assert.equal(writes[0].boardGen1,true);
  assert.equal(writes[0].boardLeds,120);
  assert.equal(saves.length,0);
  assert(!run("dlg.open"));
  await idle();
  assert.equal(writes.length,4);
  assert.equal(writes.at(-1).settled,true);
  assert.deepEqual(writes.at(-1).colors, writes[2].colors);
  assert.equal(saves.length,1);
  assert.equal(saves[0].scene.colors.keyboard,"#123456");
  assert.equal(saves[0].scene.colors.dock,"#A900FF");
});
test("la dernière couleur gagne sans ralentir les autres contrôleurs", async () => {
  const {run,writes,idle,saves} = fixture();
  run(`
    let release;
    const slow = new Promise(resolve => { release = resolve; });
    call = async (name,args) => {
      const result = await callMock(name,args);
      if (args.colors?.board) await slow;
      return result;
    };
    setColor("#FF0000");
    for (let i=0;i<80;i++) setColor(hex([i,0,45]));
    setColor("#0000FF");
    selection=["ring"]; setColor("#11aa33");
  `);
  await new Promise(resolve => setTimeout(resolve,100));
  assert.equal(writes.filter(w=>w.colors.board).length,1);
  assert.deepEqual(writes.filter(w=>w.colors.ring).at(-1).colors,{ring:"#11AA33",logo:"#0000FF"});
  run("release()");
  await idle();
  assert.deepEqual(writes.filter(w=>w.colors.board).map(w=>w.colors.board),["#FF0000","#0000FF"]);
  assert.deepEqual(writes.filter(w=>w.settled).map(w=>w.colors),[{keyboard:"#0000FF",mouse:"#0000FF",dock:"#0000FF"}]);
  assert.equal(saves.length,1);
});
test("annuler renvoie les bonnes zones malgré une nouvelle sélection", async () => {
  const {run,writes,idle} = fixture();
  await run('selection=["board"]; action("color:#ABCDEF")');
  await run('selection=["mouse"]; action("undo")');
  await idle();
  assert.deepEqual(writes.map(w=>w.colors),[{board:"#ABCDEF"},{board:"#A900FF"}]);
});
test("ni le démarrage, ni une règle en aperçu, ni une zone verrouillée ne commandent le matériel", async () => {
  const {run,calls} = fixture();
  await run('choose("Nuit"); selection=["board"]; scene().locked=["board"]; liveScene()');
  run('selection=["monitor"]; liveScene(); selection=["other"]; liveScene(); window.chromaSmoke=true; liveScene(zones)');
  assert.deepEqual(calls,[]);
});
test("une erreur ASUS n'empêche ni le Kraken ni les accessoires, pas de relance de service", async()=>{
  const {run,writes,calls,idle} = fixture();
  run(`
    call = (action,args) => {
      if (args.colors?.board) throw Error("USB occupé");
      return callMock(action,args);
    };
    setColor("#0000AA");
  `);
  await idle();
  assert.equal(run('last.find(r=>r.zone==="board").message'),"USB occupé");
  assert.equal(run('last.filter(r=>r.ok).length'),5);
  assert(writes.some(w=>w.colors.ring));
  assert(calls.every(c=>c==="rgb.live"));
});
test("extinction et rétablissement respectent les verrous, les pixels et la luminosité",async()=>{
  const {run,writes,idle}=fixture();
  run('scene().master=50; scene().pixels.ring=Array(8).fill("#FF0000"); scene().locked=["keyboard","mouse","dock","logo","board"]');
  await run('action("toggle")');
  await run('action("toggle")');
  await idle();
  assert.deepEqual(writes[0].colors, {ring:"#000000"});
  assert.deepEqual(writes[0].pixels, {});
  assert.deepEqual(writes[1].pixels, {ring:Array(8).fill("#800000")});
});
test("l’activation d’un profil est distincte de l’aperçu et du test matériel",async()=>{
  const {run,writes,idle}=fixture();
  run('zones=selection=["board"]; choose("Bureau");');
  assert.deepEqual(writes,[]);
  run('choose("Nuit",true)');
  await idle();
  assert.deepEqual(writes.map(w=>w.colors),[{board:"#000000"}]);
});
test("les fonctions de saisie HEX et de luminosité envoient la valeur sans validation", async()=>{
  const {run,inputs,writes,idle} = fixture();
  for (const id of ["#effect","#wheel","#wheel i","#hex","#color","#brightness","#brightnessVal"])
    inputs[id] = {setAttribute(){},style:{}};
  run('selection=["board"]; bindInspector()');
  inputs["#hex"].oninput({target:{value:"#FF0"}});
  assert.equal(writes.length,0);
  inputs["#hex"].oninput({target:{value:"FE0010"}});
  assert.deepEqual(writes[0].colors,{board:"#FE0010"});
  inputs["#brightness"].value = "50";
  inputs["#brightness"].oninput();
  await idle();
  assert.deepEqual(writes.at(-1).colors,{board:"#7F0008"});
});
test("le choix reste visible sur une zone éteinte ou recouverte par un calque", async()=>{
  const {run,writes,idle}=fixture();
  run(`
    selection=["board"]; scene().modes.board="off"; scene().master=0;
    scene().layers=[{zones:["board"],a:"#111111",b:"#222222",at:50}];
    setColor("#123456");
  `);
  await idle();
  assert.equal(run("scene().layers.length"),1);
  assert.deepEqual(writes[0].colors,{board:"#123456"});
});
test("la vue Tour sélectionne la carte sans allumer les autres appareils", async()=>{
  const {run,writes,idle}=fixture();
  await run('selection=["mouse"]; action("mode:tower")');
  assert.equal(run("selection.join()"),"board");
  assert.equal(writes.length,0);
  run('setColor("#76FF3E")');
  await idle();
  assert.deepEqual(writes.map(r=>r.colors),[{board:"#76FF3E"}]);
});
const mockTower = `
  let requests=0, restores=0, granted=false, refuse=false, disconnected=false;
  let openAccess;
  const waiting = new Promise(resolve=>{openAccess=resolve});
  call = async (action, args) => {
    if (action==="direct.start") {
      requests++;
      await waiting;
      if (refuse) return {ok:false,active:false,message:"Annulé"};
      granted=true;
      return {ok:true,active:true};
    }
    if (action==="direct.stop") {
      restores++;
      return {ok:true,active:false};
    }
    if (action==="rgb.check" && args?.target!=="board") throw Error("Kraken occupé");
    if (action==="rgb.check")
      return {devices:disconnected ? [] : [{id:"board",ready:granted,conflicts:[]}]};
    if (action==="rgb.live" && args.colors.board && !granted)
      return {ok:false,results:[{zone:"board",ok:false,status:"exclusiveRequired"}]};
    return callMock(action,args);
  };
`;
test("la première couleur attend le contrôle ASUS, les suivantes sont regroupées et le Kraken reste libre",async()=>{
  const {run,writes,idle}=fixture();
  run(mockTower);
  await run('selection=["board","ring"]; setColor("#123456"); Promise.resolve()');
  assert.equal(run("requests"),1);
  assert.equal(run("towerAccess"),"asking");
  assert.deepEqual(writes.map(r=>r.colors),[{ring:"#123456"}]);
  run('selection=["board"]; setColor("#234567"); setColor("#76FF3E"); openAccess()');
  await idle();
  assert.deepEqual(writes.filter(r=>r.colors.board).map(r=>r.colors),[{board:"#76FF3E"}]);
  assert.equal(writes.at(-1).boardGen1,true);
  assert.equal(writes.at(-1).boardLeds,120);
  run('setColor("#ABCDEF")');
  await idle();
  assert.equal(run("requests"),1);
  assert.equal(writes.at(-1).colors.board,"#ABCDEF");
  assert.equal(run("restores"),0);
});
test("un refus ne provoque aucune boucle d’autorisation, Renvoyer permet un nouvel essai",async()=>{
  const {run,writes,idle}=fixture();
  run(mockTower);
  run('selection=["board"]; refuse=true; openAccess(); setColor("#123456")');
  await idle();
  run('setColor("#112233"); setColor("#334455")');
  await idle();
  assert.equal(run("requests"),1);
  assert.equal(writes.length,0);
  await run('refuse=false; action("resend")');
  await idle();
  assert.equal(run("requests"),2);
  assert.deepEqual(writes.map(r=>r.colors),[{board:"#334455"}]);
});
test("si la tour disparaît après accord, le service est restitué sans écrire",async()=>{
  const {run,writes,idle}=fixture();
  run(mockTower);
  run('selection=["board"]; disconnected=true; openAccess(); setColor("#445566")');
  await idle();
  assert.equal(run("restores"),1);
  assert.equal(writes.length,0);
});
test("une carte libérée après un refus accepte la nouvelle couleur sans redemander les droits",async()=>{
  const {run,writes,idle}=fixture();
  run(mockTower);
  run('selection=["board"]; refuse=true; openAccess(); setColor("#345678")');
  await idle();
  run('granted=true; setColor("#0828FF")');
  await idle();
  assert.equal(run("requests"),1);
  assert.deepEqual(writes.map(r=>r.colors),[{board:"#0828FF"}]);
});
const mockAsusSent = `
  selection=["board"];
  call=async (action,args)=>{
    const response=await callMock(action,args);
    for (const result of response.results || []) {
      if (result.zone==="board") Object.assign(result,{status:"sent",verified:false});
    }
    return response;
  };
`;
test("Gen1 renvoie seulement la dernière couleur au repos et annule la reprise en cas de verrou",async()=>{
  const {run,writes,idle}=fixture();
  run(mockAsusSent);
  run('setColor("#00C2FF")');
  await new Promise(resolve=>setTimeout(resolve,80));
  run('setColor("#0828FF")');
  await idle();
  assert.deepEqual(writes.map(w=>[w.colors.board,w.settled]),
    [["#00C2FF",false],["#0828FF",false],["#0828FF",true]]);
  run('setColor("#FFA000"); scene().locked=["board"]');
  await idle();
  assert.equal(writes.length,4);
  assert.equal(writes.at(-1).settled,false);
});
test("le mode fixe embarqué ne fait pas de reprise Gen1",async()=>{
  const {run,writes,idle}=fixture();
  run(mockAsusSent);
  run('S.outputMethod="static"; setColor("#0828FF")');
  await idle();
  assert.equal(writes.length,1);
  assert.equal(writes[0].boardStatic,true);
});
test("la reprise USB tolère une première détection vide et conserve le diagnostic des autres zones",async()=>{
  const {run,writes,idle}=fixture();
  run(mockTower);
  run(`
    status.devices = [{id:"kraken",ready:true},{id:"board",ready:false}];
    let checks=0;
    const forward=call;
    call = (action,args) => action==="rgb.check" && checks++===0 ? {devices:[]} : forward(action,args);
    selection=["board"]; openAccess(); setColor("#0828FF");
  `);
  await idle();
  assert.equal(run("checks"),2);
  assert.equal(run("status.devices.length"),2);
  assert.equal(run("status.devices.every(d=>d.ready)"),true);
  assert.equal(run("restores"),0);
  assert.deepEqual(writes.map(r=>r.colors),[{board:"#0828FF"}]);
});
test("aucune élévation en arrière-plan ou si plusieurs gestionnaires bloquent la carte",async()=>{
  const {run,writes,idle}=fixture();
  run(mockTower);
  run('hidden=true; selection=["board"]; setColor("#AA0000")');
  await idle();
  run('hidden=false; towerAccess="idle"; const forward=call; call=(name,args)=>name==="rgb.live" ? {results:[{zone:"board",ok:false,status:"blocked"}]} : forward(name,args); setColor("#BB0000")');
  await idle();
  assert.equal(run("requests"),0);
  assert.equal(writes.length,0);
});
test("les sondes du Kraken s’affichent sans consentement et sans dépendre de CAM", () => {
  const {run, calls, commands} = fixture();
  for (const service of [true,false]) {
    run(`sample={kraken_online:true,kraken_auto:true,cam_service_active:${service},liquid_temp:27.7,pump_rpm:2168,fan_rpm:1019}`);
    const html = run("krakenPanel()");
    assert.match(html,/27,7 °C/);
    assert.match(html,/Pompe 2168 tr\/min/);
    assert.match(html,/Ventilateur 1019 tr\/min/);
    assert.match(html,/Sondes USB actives/);
    assert.doesNotMatch(html,/Lire les sondes/);
  }
  assert.deepEqual(calls, []);
  assert.deepEqual(commands, []);
});
test("l’accès ASUS mémorisé ne présente pas une nouvelle demande à chaque session", () => {
  const {run, calls} = fixture();
  run('status.devices=[{id:"board",needsExclusive:true,conflicts:["ASUS LightingService"]}]');
  for (const mode of ["direct","relay","windows"]) {
    run(`directSession={access:"${mode}",active:false}`);
    assert.equal(run("needsTowerAccess()"),mode==="windows");
  }
  run('directSession={access:"relay",phase:"error",ok:false,active:false,message:"Échec"}');
  assert.doesNotMatch(run("asusControls()"),/accès automatique/);
  assert.deepEqual(calls,[]);
});
test("quitter attend la couleur fixe Razer et la tour puis libère le relais sans rallumer ASUS", async () => {
  const {run, commands, writes, saves} = fixture();
  run(`
    directSession = {active:true,access:"relay"};
    const sendFrame=call;
    call = async (name,args) => {
      if(name==="direct.keep"){
        if(!args.confirm || settling() || liveBusy()) throw Error("Fermeture prématurée");
        command("keep");
        return {ok:true,active:false,phase:"kept"};
      }
      const r=await sendFrame(name,args);
      for (const result of r.results || []) result.status="sent";
      return r;
    };
    quickFixed({board:"#009988",keyboard:"#009988",mouse:"#009988",dock:"#009988"});
    quickFixed({board:"#00FF2C",keyboard:"#00FF2C",mouse:"#00FF2C",dock:"#00FF2C"});
  `);
  await run("window.requestClose()");
  assert.deepEqual(commands,["keep","quit"]);
  assert.equal(saves.at(-1).asusHeld,true);
  for (const k of ["board","keyboard","mouse","dock"]) {
    assert.equal(saves.at(-1).scene.colors[k],"#00FF2C");
    assert.equal(writes.filter(w=>w.settled && w.colors[k]==="#00FF2C").length,1);
  }
  run("S=normalize(JSON.parse(savedSettings))");
  assert.equal(run("raw('board')"),"#00FF2C");
  assert.equal(run("razer.ready"),true);
});
test("une sortie sans envoi confirmé, avec restitution choisie ou en mode Aura ne retient pas le service", async()=>{
  for(const init of ["towerSent=false","S.keepLights=false","aura.active=true","directSession.active=false"]){
    const {run,calls,commands}=fixture();
    await run('directSession={active:true};towerSent=true;'+init+';window.requestClose()');
    assert.deepEqual(commands,["quit"]);
    assert.deepEqual(calls,[]);
  }
});
// Pure state transitions and a stub IPC. These tests never launch an installer
// or access a real WebView, device, service or Windows session.
function setupFixture() {
  const inputs = {"#dialog":{}, "#main":{
    insertAdjacentHTML(where, html) {
      assert.equal(where, "beforebegin");
      assert.match(html, /id="asusOffer"/);
      inputs["#asusOffer"] = {
        dataset:{}, querySelector:() => null, remove() {delete inputs["#asusOffer"];}
      };
    }
  }};
  const fixtureState = fixture(inputs);
  fixtureState.run(`
    let setupCalls = [], notices = [], cancelled = false, installs = 0;
    let probe = {available:true, installed:false, eligible:true, busy:false, version:"1.0.1"};
    let afterInstall = {access:"relay", ok:true, active:false};
    directSession = {access:"windows", active:false};
    notify = text => notices.push(text);
    drawMeters = updateAnimation = () => {};
    call = async (name, args) => {
      if (name === "settings.save") return callMock(name, args);
      if (name === "razer.check") return {};
      setupCalls.push(name);
      if (name === "aura_setup.status") return {...probe};
      if (name === "direct.status") return {...afterInstall};
      if (name !== "aura_setup.install" || args?.confirm !== true) throw Error("IPC inattendu");
      installs++;
      if (cancelled) return {cancelled:true,ok:false,installed:false,message:"Annulé"};
      probe = {...probe,installed:true,eligible:false};
      return {ok:true,installed:true,cancelled:false};
    };
  `);
  return fixtureState;
}

test("l’offre ASUS attend le premier affichage réel et ne lance rien automatiquement", async () => {
  const {run, inputs, writes, commands} = setupFixture();
  for (const flag of ["window.benchmark", "window.chromaSmoke", "mini", "document.hidden", "hidden"]) {
    await run(flag + " = true; checkSetup()");
    run(flag + " = false");
  }
  assert.equal(run("setupCalls.length"), 0);
  await run("hidden = true; window.visibility(true); Promise.resolve()");
  assert.equal(run("setupCalls.join()"), "aura_setup.status");
  assert.equal(run("offerSetup()"), true);
  for (const route of ["home", "studio", "profiles", "monitor", "cooling"]) {
    assert.equal(run(`page = "${route}"; offerSetup()`), true);
  }
  const content = run("setupContent(false)");
  assert.equal(inputs["#asusOffer"].innerHTML, content);
  assert.match(content, /Installer l’accès ASUS/);
  assert.match(content, /Plus tard/);
  assert.match(content, /MSI local.*non signé/);
  assert.match(content, /Un seul accord Windows/);
  assert.equal(run("dlg.open || false"), false);
  assert.equal(run("installs"), 0);
  run("window.visibility(false)");
  assert.equal(inputs["#asusOffer"], undefined);
  await run("probe.installed=true; window.visibility(true); Promise.resolve()");
  assert.equal(inputs["#asusOffer"], undefined);
  assert.equal(run("setupCalls.join()"), "aura_setup.status,aura_setup.status");
  assert.deepEqual(writes, []);
  assert.deepEqual(commands, []);
});

test("une session active, un autre dialogue ou un envoi bloquent l’installation ASUS", async () => {
  const {run} = setupFixture();
  await run("checkSetup()");
  for (const flag of ["busy", "closing", "dlg.open", "openingUpdate", "osdBusy", "stream", "ambient",
    "directSession.active", "camSession.active", "aura.active", "sample.kraken_watching", "rulesBusy",
    "rulePermit", "pendingSaves", "hidden", "mini", "window.chromaSmoke", "window.benchmark"]) {
    assert.equal(run(flag + " = true; offerSetup()"), false, flag);
    await run('action("installAsus")');
    run(flag + " = false");
  }
  run('outputs.set("razer",{running:true})');
  await run('action("installAsus")');
  run('outputs.set("razer",{timer:1})');
  await run('action("installAsus")');
  run('outputs.clear()');
  for (const patch of [{installed:true}, {available:false}, {eligible:false}, {busy:true}]) {
    assert.equal(run(`asusSetup = {...probe,...${JSON.stringify(patch)}}; offerSetup()`), false);
    await run('action("installAsus")');
  }
  assert.equal(run("setupCalls.join()"), "aura_setup.status");
  assert.equal(run("installs"), 0);
});

test("Plus tard reste mémorisé et le bouton dans Paramètres vérifie les deux statuts après installation", async () => {
  const {run, saves, writes} = setupFixture();
  await run("checkSetup()");
  await run('action("deferAsus")');
  assert.equal(saves.at(-1).deferAsusSetup, true);
  await run("S = normalize(JSON.parse(savedSettings)); checkSetup(true)");
  assert.equal(run("offerSetup()"), false);
  await run('action("installAsus")');
  assert.equal(run("installs"), 0);
  assert.match(run('page="settings"; asusControls()'), /Installer l’accès ASUS/);
  await run('action("installAsus")');
  assert.equal(run("installs"), 1);
  assert.equal(run("setupCalls.slice(-4).join()"), "aura_setup.status,aura_setup.install,aura_setup.status,direct.status");
  assert.equal(run("directSession.access"), "relay");
  assert.doesNotMatch(run("asusControls()"), /Installer l’accès ASUS/);
  assert.equal(run('page="home"; offerSetup()'), false);
  assert.deepEqual(writes, []);
});

test("un refus Windows ne relance jamais l’installation ASUS", async () => {
  const {run, saves} = setupFixture();
  await run('cancelled=true; afterInstall.access="windows"; checkSetup()');
  await run('action("installAsus")');
  assert.equal(saves.at(-1).deferAsusSetup, true);
  await run('setupDismissed=false; S=normalize(JSON.parse(savedSettings)); checkSetup(true)');
  assert.equal(run("offerSetup()"), false);
  assert.equal(run("installs"), 1);
  assert.match(run('page="settings"; asusControls()'), /Installer l’accès ASUS/);
});

test("le précontrôle ASUS empêche un doublon et annule une demande devenue inapplicable", async () => {
  for (const change of ["hidden=true", "dlg.open=true", "directSession.active=true", "busy=true", ""]) {
    const {run, commands} = setupFixture();
    await run("checkSetup()");
    run(`
      const request = action("installAsus");
      action("installAsus");
      savedSettings = JSON.stringify(S);
      window.prepareUpdate();
      ${change}
    `);
    await run("request");
    assert.deepEqual(commands, []);
    assert.equal(run("installs"), change ? 0 : 1);
    assert.equal(run("installingSetup"), false);
  }
  const {run} = setupFixture();
  await run("checkSetup()");
  await run('probe.installed=true; action("installAsus")');
  assert.equal(run("installs"), 0);
});

test("only an idle GUI with a saved scene may accept an update", async () => {
  const {run, commands} = fixture();
  run("ready = true; savedSettings = JSON.stringify(S); window.prepareUpdate()");
  assert.deepEqual(commands, ["quitForUpdate"]);
  for (const flag of ["busy","dlg.open","aura.active","camSession.active","directSession.active",
    "rulesBusy","rulePermit","sample.kraken_watching","stream","pendingSaves","osdBusy"]) {
    run(flag + " = true; window.prepareUpdate(); " + flag + " = false;");
  }
  run("S.scene.master = 55; window.prepareUpdate()");
  assert.equal(commands.length, 1);
  await run("save()");
  run("window.prepareUpdate()");
  assert.equal(commands.length, 2);
});
