// Isolated application logic only. No WebView, USB, process or input device.
const test = require("node:test");
const assert = require("node:assert/strict");
const vm = require("node:vm");
const fs = require("node:fs");
const source = fs.readFileSync("ui/app.js", "utf8")
  .replace("\ninit().catch(", "\nif (false) init().catch(");
function fixture(inputs = {"#dialog":{}}, grants = true) {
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
  if (grants) run("lightAccess=true; asusConsent=true;");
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
    inputs[id] = {setAttribute(){},style:{setProperty(key, value) { this[key] = value; }}};
  run('selection=["board"]; bindInspector()');
  inputs["#hex"].oninput({target:{value:"#FF0"}});
  assert.equal(writes.length,0);
  inputs["#hex"].oninput({target:{value:"FE0010"}});
  assert.equal(inputs["#brightness"].style["--tint"], "#FE0010");
  assert.equal(inputs["#wheel"].style["--value"], 254 / 255);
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
      if (refuse) return {ok:false,active:false,access:"windows",phase:"error",message:"Annulé"};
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
test("un profil Gen1 stabilise la tour seule, même si une autre zone est sélectionnée", async () => {
  const {run,writes,idle,commands} = fixture();
  run(mockAsusSent);
  run(`
    const send = call;
    call = async (action, args) => {
      const answer = await send(action, args);
      for (const r of answer.results || []) if (r.zone === "board" && args.boardProfile)
        r.profileRepeated = true;
      return answer;
    };
    selection = ["logo"];
    S.profiles.push({name:"Océan",scene:model("#0A14DC")});
    choose("Océan");
  `);
  assert.equal(writes.length,0);
  run('choose("Océan",true)');
  await idle();
  const board = writes.filter(w => w.colors.board);
  assert.equal(board.length,1);
  assert.deepEqual(board[0].colors,{board:"#0A14DC"});
  assert.equal(board[0].boardLeds,120);
  assert.equal(board[0].boardGen1,true);
  assert.equal(board[0].boardProfile,true);
  assert.equal(writes.filter(w => !w.colors.board).length,3);
  assert.ok(writes.filter(w => !w.colors.board).every(w => !w.boardProfile));
  assert.deepEqual(commands,[]);
});
test("un profil en vol cède la tour au dernier geste et respecte le cadenas", async () => {
  for (const lock of [true,false]) {
    const {run,writes,idle,commands} = fixture();
    run(mockAsusSent);
    run(`
      zones = ["board"];
      const send = call;
      let release;
      const pending = new Promise(resolve => { release = resolve; });
      call = async (action, args) => {
        const answer = await send(action, args);
        if (args.boardProfile) await pending;
        return answer;
      };
      choose("Bureau",true);
    `);
    if (lock) await run('action("lockZone:board")');
    else run('setColor("#00AABB")');
    assert.deepEqual(commands,["rgb.cancelProfile"]);
    run("release()");
    await idle();
    assert.deepEqual(writes.map(w => w.colors.board),lock ? ["#FFEDD6"] : ["#FFEDD6","#00AABB","#00AABB"]);
    assert.ok(writes.slice(1).every(w => !w.boardProfile));
    assert.equal(run("last[0]?.color"),lock ? undefined : "#00AABB");
  }
});
test("un profil conserve le renvoi simple hors AR42 et exclut le mode statique", async () => {
  const {run,writes,idle} = fixture();
  run(mockAsusSent);
  run('zones=["board"]; choose("Violet",true)');
  await idle();
  assert.deepEqual(writes.map(w => w.settled),[false,true]);
  run('S.outputMethod="static"; choose("Nuit",true)');
  await idle();
  assert.equal(writes.length,3);
  assert.equal(writes[2].boardStatic,true);
  assert.ok(!writes[2].boardProfile);
});
function maintainedFixture() {
  const f = fixture();
  f.run(mockAsusSent);
  f.run(`
    zones = selection = ["board"];
    notify = paintSetup = drawMeters = updateKrakenPanel = () => {};
    discoverRazer = async () => {};
    const usb = call;
    let generation = 0;
    call = async (action, args) => {
      const answer = await usb(action, args);
      if (action === "rgb.live" && args.boardGen1 && (args.boardProfile || args.settled))
        Object.assign(answer.results[0], {profileRepeated:!!args.boardProfile,
          boardMaintained:true, boardRefreshId:++generation});
      return answer;
    };
  `);
  return f;
}
test("le maintien survit à la réduction et au réglage d’une autre zone, puis cède au cadenas", async () => {
  const {run, writes, commands, idle} = maintainedFixture();
  run('choose("Bureau", true)');
  await idle();
  run('zones.push("ring"); selection=["ring"]; setColor("#123456"); window.visibility(false)');
  await idle();
  assert.deepEqual(commands, []);
  await run('action("lockZone:board")');
  await run('action("lockZone:board")');
  await idle();
  assert.deepEqual(commands, ["rgb.cancelProfile"]);
  assert.deepEqual(writes.map(r => r.colors), [{board:"#FFEDD6"},{ring:"#123456"}]);
  run('window.onSample({boardRefreshError:"Trop tard", boardRefreshId:1})');
  assert.equal(run("last.find(r => r.zone === 'board').ok"), true);
  assert.equal(run("last.find(r => r.zone === 'board').boardMaintained"), false);
  assert.equal(run("history.at(-1).boardRefreshId"), undefined);
});
test("une confirmation Gen1 en vol ne réarme pas le maintien après une annulation", async () => {
  const {run, writes, commands, idle} = maintainedFixture();
  await run(`
    const sendFrame = call;
    let release, reached;
    const reply = new Promise(resolve => { release = resolve; });
    const sent = new Promise(resolve => { reached = resolve; });
    call = async (name, args) => {
      const r = await sendFrame(name, args);
      if (args.settled) { reached(); await reply; }
      return r;
    };
    setColor("#00AABB");
    sent;
  `);
  run('choose("Nuit"); release()');
  await idle();
  run('choose("Violet")');
  assert.deepEqual(writes.map(r => r.settled), [false, true]);
  assert.deepEqual(commands, ["rgb.cancelProfile"]);
  assert.equal(run("last[0].boardMaintained"), undefined);
});
test("seule l’erreur du maintien actuel figure dans le détail, sans reprise automatique", async () => {
  const {run, writes, commands, idle} = maintainedFixture();
  run('choose("Bureau", true)');
  await idle();
  run('setColor("#00AABB")');
  await idle();
  run('window.onSample({boardRefreshError:"Ancienne erreur", boardRefreshId:1})');
  assert.equal(run("last[0].ok"), true);
  run('window.onSample({boardRefreshError:"USB indisponible", boardRefreshId:2})');
  run('window.onSample({boardRefreshError:"Doublon", boardRefreshId:2})');
  assert.equal(run("last[0].ok"), false);
  assert.equal(run("last[0].verified"), false);
  assert.equal(run("last[0].color"), "#00AABB");
  assert.match(run("last[0].message"), /USB indisponible/);
  assert.deepEqual(commands, ["rgb.cancelProfile"]);
  assert.deepEqual(writes.map(r => r.colors.board), ["#FFEDD6", "#00AABB", "#00AABB"]);
});
test("un changement de longueur ou une fin de session détectée par l’inventaire arrête le maintien", async () => {
  for (const settings of [true, false]) {
    const {run, writes, commands, idle, inputs} = maintainedFixture();
    run('directSession = {active:true}; setColor("#00AABB")');
    await idle();
    if (settings) {
      inputs["#leds"] = {reportValidity:() => true, value:"90"};
      inputs["#boardMethod"] = {value:"gen1"};
      await run('action("saveLeds")');
    } else {
      await run(`
        inv.devices = [{id:"board", zones:["board"]}];
        call = async action => action === "inventory" ? inv :
          action === "rgb.check" ? status : {active:false};
        refresh();
      `);
    }
    assert.deepEqual(commands, ["rgb.cancelProfile"]);
    assert.deepEqual(writes.map(r => r.settled), [false, true]);
  }
});
function recoveryFixture(access="relay") {
  const f=fixture({"#dialog":{},"#modalError":{}});
  const {run}=f;
  run(mockAsusSent);
  const send=run("call");
  const session=(active,phase=active?"active":"restored")=>({access,active,phase,ok:phase!=="error"});
  const state={starts:[],blocked:[],failures:0,lease:session(false,"idle"),onStart:null,loseSettled:false};
  run(`(state,callStub)=>{
    S.outputMethod="auto";
    notify=()=>{};
    refresh=async()=>{directSession=state.lease;};
    directSession=state.lease;
    call=callStub;
  }`)(state,async(action,args)=>{
    if(action==="access.tower") return {lights:true,tower:args.enabled};
    if(action==="direct.status") return state.lease;
    if(action==="direct.stop") return state.lease=session(false);
    if(action==="direct.start") {
      state.starts.push(structuredClone(args));
      state.onStart?.();
      if(state.starts.length<=state.failures)
        return state.lease={...session(false,"error"),message:"Relais temporairement indisponible"};
      return state.lease=session(true);
    }
    if(action==="rgb.check" && args?.target==="board")
      return {devices:[{id:"board",detected:true,ready:state.lease.active,needsExclusive:!state.lease.active,
        conflicts:state.lease.active?[]:["ASUS LightingService"]}]};
    if(action==="rgb.live" && args.colors.board) {
      if(args.settled && state.loseSettled) {
        state.loseSettled=false;
        state.lease=session(false);
      }
      if(!state.lease.active) {
        state.blocked.push(args.settled);
        // Même une implémentation qui relance sans limite doit rendre la main au test.
        const status=state.blocked.length>4?"blocked":"exclusiveRequired";
        return {ok:false,results:[{zone:"board",ok:false,status}]};
      }
    }
    return send(action,args);
  });
  const active=()=>run('lease=>{directSession=lease; towerAccess="active"}')(state.lease=session(true));
  const restore=()=>run("updateAsusPanel")(state.lease=session(false));
  return {...f,state,active,restore};
}
function startupFixture(access) {
  const f = recoveryFixture(access);
  f.run(`status.devices=[{id:"board",detected:true,needsExclusive:true,conflicts:["ASUS LightingService"]}];
    S.autoTower=true; towerStartupPending=true;`);
  return f;
}
test("l’ouverture visible vérifie une seule fois la tour, puis rend le relais sans envoyer de couleur",async()=>{
  const {run,writes,state,commands}=startupFixture("relay");
  run("hidden=true;prepareTowerAtLaunch()");
  assert.deepEqual(state.starts,[]);
  await run("hidden=false;prepareTowerAtLaunch()");
  await run("prepareTowerAtLaunch()");
  assert.deepEqual(state.starts,[{confirm:true,silent:true}]);
  assert.equal(run("status.devices[0].ready && directSession.active"),true);
  await run("window.requestClose()");
  assert.equal(state.lease.phase,"restored");
  assert.deepEqual(commands,["quit"]);
  assert.equal(writes.length,0);
});
test("une détection globale en échec ne masque pas la tour et une mise à jour peut restituer le relais inutilisé",async()=>{
  const {run,state,writes,commands}=startupFixture("relay");
  await run("status.devices=[];savedSettings=JSON.stringify(S);prepareTowerAtLaunch()");
  assert.equal(state.starts.length,1);
  assert.equal(state.lease.active,true);
  await run("towerSent=true;window.prepareUpdate()");
  assert.equal(state.lease.active,true);
  await run("towerSent=false;window.prepareUpdate()");
  assert.equal(state.lease.phase,"restored");
  assert.deepEqual(commands,[]);
  await run("window.prepareUpdate()");
  assert.deepEqual(commands,["quitForUpdate"]);
  assert.equal(writes.length,0);
});
test("le premier changement attend la vérification native et ne transmet que la dernière couleur",async()=>{
  const {run,writes,state,idle}=startupFixture("relay");
  run(`const simulatedStart=call;
    call=async (action,args)=>{
      if(action==="rgb.check")throw Error("La vérification native suffit");
      const response=await simulatedStart(action,args);
      if(action==="direct.start")return {...response,started:true,board:{id:"board",ready:true,detected:true,conflicts:[]}};
      return response;
    };
    prepareTowerAtLaunch();setColor("#1424FF");setColor("#27FF00")`);
  await idle();
  assert.equal(state.starts.length,1);
  assert.deepEqual(state.blocked,[]);
  assert.deepEqual(writes.map(w=>w.colors),[{board:"#27FF00"}]);
});
test("l’autorisation Windows refusée au lancement ne revient pas pendant le geste suivant",async()=>{
  const {run,writes,state,idle}=startupFixture("windows");
  state.failures=1;
  await run("prepareTowerAtLaunch()");
  run('prepareTowerAtLaunch();setColor("#27FF00")');
  await idle();
  assert.deepEqual(state.starts,[{confirm:true}]);
  assert.equal(run("towerAccess"),"paused");
  assert.match(run("towerError"),/indisponible/);
  assert.equal(writes.length,0);
});
test("le lancement ne suspend jamais ASUS si l’accès est désactivé, inutile ou en conflit",async()=>{
  for(const init of ['S.autoTower=false','scene().locked=["board"]','mini=true','document.hidden=true',
    'window.chromaSmoke=true','window.benchmark=true','aura.active=true','zones=["ring"]',
    'status.devices[0].detected=false','status.devices[0].needsExclusive=false',
    'status.devices[0].conflicts.push("OpenRGB")','towerAccess="paused"']) {
    const {run,state,writes}=startupFixture("windows");
    await run(init+";prepareTowerAtLaunch()");
    assert.deepEqual(state.starts,[],init);
    assert.equal(writes.length,0);
  }
});
test("après expiration ASUS, le relais et les droits directs attendent le prochain geste",async()=>{
  for(const access of ["relay","direct"]) {
    const {run,writes,idle,state,active,restore}=recoveryFixture(access);
    active();
    restore();
    await idle();
    assert.deepEqual(state.starts,[]);
    assert.deepEqual(state.blocked,[]);
    assert.equal(writes.length,0);
    run('setColor("#00FF0D")');
    await idle();
    assert.deepEqual(state.starts,[{confirm:true,silent:true}]);
    assert.deepEqual(writes.map(w=>w.colors),[{board:"#00FF0D"}]);
  }
});
test("une perte ASUS pendant l’envoi ou la confirmation Gen1 rejoue la dernière couleur au complet",async()=>{
  for(const settled of [false,true]) {
    const {run,writes,idle,state,active}=recoveryFixture();
    active();
    if(settled) {
      run('S.outputMethod="gen1"');
      state.loseSettled=true;
    } else state.lease={...state.lease,active:false,phase:"restored"};
    state.onStart=()=>run('setColor("#112233"); setColor("#00FF0D")');
    run('setColor("#123456")');
    await idle();
    assert.deepEqual(state.blocked,[settled]);
    assert.deepEqual(state.starts,[{confirm:true,silent:true}]);
    assert.deepEqual(writes.map(w=>[w.colors.board,w.settled]),settled?
      [["#123456",false],["#00FF0D",false],["#00FF0D",true]] : [["#00FF0D",false]]);
  }
});
test("une erreur de relais autorise un seul nouvel essai silencieux par rafale",async()=>{
  for(const failures of [1,3]) {
    const {run,writes,idle,state}=recoveryFixture();
    state.failures=failures;
    run('setColor("#FF0000"); setColor("#112233"); setColor("#00FF0D")');
    await idle();
    assert.equal(state.starts.length,2);
    assert.equal(state.starts[0].confirm,true);
    assert.deepEqual(state.starts[1],{confirm:true,silent:true});
    assert.deepEqual(writes.map(w=>w.colors),failures===1?[{board:"#00FF0D"}]:[]);
    assert.equal(run('last.find(r=>r.zone==="board").ok'),failures===1);
  }
});
test("un relais indisponible sur toute une rafale peut reprendre au geste suivant",async()=>{
  const {run,writes,idle,state,active,restore}=recoveryFixture();
  active();
  restore();
  state.failures=2;
  run('setColor("#00FF0D")');
  await idle();
  assert.equal(state.starts.length,2);
  assert.equal(writes.length,0);
  run('setColor("#12CC34")');
  await idle();
  assert.equal(state.starts.length,3);
  assert(state.starts.every(s=>s.silent && s.confirm));
  assert.deepEqual(writes.map(w=>w.colors),[{board:"#12CC34"}]);
});
test("la reprise s’arrête si ASUS interrompt chaque confirmation Gen1",async()=>{
  const {run,writes,idle,state,active}=recoveryFixture();
  active();
  state.loseSettled=true;
  state.onStart=()=>{state.loseSettled=true;};
  run('S.outputMethod="gen1"; setColor("#00FF0D")');
  await idle();
  assert.deepEqual(state.starts,[{confirm:true,silent:true}]);
  assert.deepEqual(state.blocked,[true,true]);
  assert.equal(writes.length,2);
  assert.equal(run("last[0].ok"),false);
});
test("la reprise n’écrit pas après un verrouillage, un masquage ou une déconnexion",async()=>{
  for(const change of ['scene().locked=["board"]','hidden=true','zones=[]','aura.active=true']){
    const {run,writes,idle,state}=recoveryFixture();
    state.onStart=()=>run(change);
    run('setColor("#00FF0D")');
    await idle();
    assert.equal(state.starts.length,1);
    assert.equal(state.lease.active,false);
    assert.equal(writes.length,0);
  }
});
test("un relais disparu ne déclenche pas l’accord Windows pendant une reprise",async()=>{
  const {run,writes,idle,state,active,restore}=recoveryFixture();
  active();
  restore();
  run(`
    const forward=call;
    let attempts=[];
    call = async (name,args) => {
      if(name!=="direct.start") return forward(name,args);
      attempts.push(args);
      return {ok:false,active:false,access:"windows",phase:"approvalRequired"};
    };
    setColor("#00FF0D");
  `);
  await idle();
  run('setColor("#FFFFFF")');
  await idle();
  assert.equal(run("attempts.length"),1);
  assert.equal(run("attempts[0].silent"),true);
  assert.equal(writes.length,0);
  assert.equal(state.lease.active,false);
});
test("rendre la main à ASUS empêche la reprise même après un retour de visibilité",async()=>{
  const {run,writes,idle,state,active}=recoveryFixture();
  active();
  await run(`
    let release;
    dialog=(title,body,label,accept)=>{release=accept;};
    leaseDialog();
    release();
  `);
  run(`
    paintSetup=checkSetup=resumeDashboard=()=>{};
    readRazer=async()=>false;
    window.visibility(false); window.visibility(true);
    setColor("#00FF0D");
  `);
  await idle();
  assert.deepEqual(state.starts,[]);
  assert.equal(writes.length,0);
  await run('action("resend")');
  await idle();
  assert.equal(state.starts.length,0);
  assert.equal(run("asusConsent"),false);
  await run('action("resumeTower")');
  await run('action("resend")');
  await idle();
  assert.equal(state.starts.length,1);
  assert.deepEqual(writes.map(w=>w.colors),[{board:"#00FF0D"}]);
});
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
test("la lecture partagée du Kraken distingue le client CAM, le service et le droit d’écrire", () => {
  const {run, calls, commands} = fixture();
  run(`
    inv.cam={available:true};
    status.devices=[{id:"kraken",ready:true}];
    sample={kraken_online:true,kraken_shared:true,kraken_cam_active:true,cam_service_active:true,
      liquid_temp:31.2,pump_rpm:2117,fan_rpm:980};
  `);
  const shared = run("krakenPanel()");
  assert.match(shared,/lecture partagée/);
  assert.match(shared,/NZXT CAM est actif/);
  assert.match(shared,/Liquide 31,2 °C · Pompe 2117 tr\/min · Ventilateur 980 tr\/min/);
  assert.doesNotMatch(shared,/watchKraken|camLease|quickLight:kraken/);
  const free = run("sample.kraken_cam_active=false; sample.cam_service_active=false; krakenPanel()");
  assert.match(free,/lecture partagée/);
  assert.match(free,/watchKraken/);
  assert.match(free,/quickLight:kraken/);
  assert.doesNotMatch(free,/NZXT CAM est actif|camLease/);
  const service = run("sample.cam_service_active=true; status.devices[0].ready=false; krakenPanel()");
  assert.match(service,/Suspendre CAMService/);
  assert.doesNotMatch(service,/quickLight:kraken/);
  assert.deepEqual(calls, []);
  assert.deepEqual(commands, []);
});
test("un relevé perdu expose sa cause, sans recycler les dernières vitesses du Kraken", () => {
  const {run} = fixture();
  const error = run(`
    inv.cam={available:true};
    status.devices=[{id:"kraken",ready:true}];
    sample={kraken_online:false, kraken_watch_message:"Lecture refusée <USB>", liquid_temp:32.7,
      pump_rpm:2168,fan_rpm:1019};
    krakenPanel()
  `);
  assert.match(error,/Lecture refusée &lt;USB&gt;/);
  assert.doesNotMatch(error,/2168|1019|32,7|camLease|watchKraken|quickLight:kraken/);
  const partial = run('krakenMetrics({liquid_temp:27.5,pump_rpm:0,fan_rpm:null})');
  assert.equal(partial,"Liquide 27,5 °C · Pompe 0 tr/min · Ventilateur —");
  const exclusive = run(`
    camSession={phase:"active", active:true, message:"Accès temporaire"};
    krakenPanel({kraken_online:true,kraken_watching:true,kraken_cam_active:false})
  `);
  assert.match(exclusive,/Suivi USB exclusif actif/);
  assert.match(exclusive,/Relancer CAMService/);
  assert.doesNotMatch(exclusive,/watchKraken|Suspendre CAMService/);
});
test("le panneau Kraken renouvelle ses commandes uniquement si la disponibilité change", () => {
  const panel = {dataset:{}}, state = {}, reading = {};
  const {run} = fixture({"#krakenPanel":panel, "#krakenState":state, "#krakenReading":reading});
  run(`
    sample={kraken_online:true,kraken_shared:true,kraken_cam_active:false,cam_service_active:true,
      liquid_temp:31.2,pump_rpm:2117,fan_rpm:980};
    updateKrakenPanel(sample)
  `);
  assert.match(panel.innerHTML,/Suspendre CAMService/);
  panel.innerHTML = "inchangé";
  run("sample.pump_rpm=2141; updateKrakenPanel(sample)");
  assert.equal(panel.innerHTML,"inchangé");
  assert.match(reading.textContent,/Pompe 2141 tr\/min/);
  run("sample.kraken_cam_active=true; updateKrakenPanel(sample)");
  assert.match(panel.innerHTML,/NZXT CAM est actif/);
  assert.doesNotMatch(panel.innerHTML,/camLease|watchKraken/);
  run('updateKrakenPanel({kraken_online:false,kraken_watch_message:"USB indisponible"})');
  assert.match(panel.innerHTML,/USB indisponible/);
  assert.doesNotMatch(panel.innerHTML,/2141|camLease/);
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
    S.keepLights=true;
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
  assert.deepEqual(commands,["rgb.cancelProfile","keep","quit"]);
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
  for(const init of ["towerSent=false","S.keepLights=false","delete S.keepLights","aura.active=true","directSession.active=false"]){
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


test("sans accord, une sauvegarde ou un profil importé ne peut autoriser le matériel", async()=>{
  const {run,writes,calls}=fixture(undefined,false);
  await run('S=normalize({version:1,autoTower:true,lightAccess:true,asusConsent:true});towerStartupPending=true;prepareTowerAtLaunch()');
  run('setColor("#F0E123");quickFixed({board:"#FFAA33"});choose("Nuit",true)');
  assert.equal(run("lightAccess || asusConsent"),false);
  assert.deepEqual(calls,[]);
  assert.deepEqual(writes,[]);
  await assert.rejects(run("transmit({board:1})"),/Active les envois/);
  await assert.rejects(run("acquireTower()"),/suspension ASUS/);
});

// Exercise the real startup and dialog callbacks without a browser or input events.
function lightingPromptFixture() {
  const form = {}, submit = {}, error = {};
  const modal = {
    firstChild:form, shows:0, open:false,
    setAttribute() {},
    showModal() { this.shows++; this.open = true; },
    close() { this.open = false; },
    querySelector(selector) {
      if (selector === "form") return form;
      if (selector === "[type=submit]:disabled" && !submit.disabled) return null;
      return submit;
    }
  };
  const f = fixture({"#dialog":modal, "#modalError":error, "#main":{}, "#menu":{},
    "#sub":{}, "#head":{}, "#engine":{}, "#quick":{}}, false);
  f.run(`
    ready = false;
    document.body = {classList:{toggle(){}}};
    theme = drawMeters = updateAnimation = checkSetup = () => {};
    globalThis.setInterval = () => {};
    let grants = [], reply = {lights:true, tower:true, asus:{access:"session"},
      cooling:{connected:true,elevated:true,active:[]}};
    call = async (name, args) => {
      if (name === "access.session") { grants.push(args); return reply; }
      if (name === "settings.get") return {version:1,autoTower:true,lightAccess:true,closeToTray:true};
      if (name === "inventory") return {devices:[{id:"ring",zones:["ring"]}]};
      if (name === "rgb.check") return {devices:[]};
      if (["status","aura.status","direct.status","cam_direct.status"].includes(name)) return {};
      return callMock(name,args);
    };
  `);
  return {...f, modal, error, approve:() => form.onsubmit({preventDefault(){}})};
}

test("les sondes installées autorisent le suivi seul, même après une réouverture depuis la zone de notification", async () => {
  for (const tray of [false, true]) {
    const {run,modal,inputs,commands,calls,writes,saves} = lightingPromptFixture();
    await run(`window.chromaSensorsReady = window.chromaNeedsUac = true; window.trayStart = ${tray}; init()`);
    run('window.trayAction("sensors"); window.onSample({cpu_temp:46.5}); nav()');
    assert.equal(run("history.at(-1).cpu_temp"), 46.5);
    assert.match(inputs["#head"].innerHTML, /data-act="authorizeControls".*LED et refroidissement/);
    assert.doesNotMatch(inputs["#head"].innerHTML, /data-act="toggle"/);
    await run('window.requestClose()');
    assert.deepEqual(commands, ["hide"]);
    run('window.visibility(false); window.trayAction("toggle"); window.visibility(true); requestSessionAtStartup()');
    assert.equal(modal.shows, 0);
    assert.equal(run("lightAccess || asusConsent || muted || grants.length"), 0);
    await run("window.prepareUpdate()");
    assert.deepEqual(commands, ["hide","quitForUpdate"]);
    assert.deepEqual([calls,writes,saves], [[],[],[]]);
  }
});

test("le suivi reste ouvert après un refus Windows, seule une action explicite peut réessayer", async () => {
  const {run,modal,inputs,commands,calls,writes} = lightingPromptFixture();
  await run("window.chromaSensorsReady = window.chromaNeedsUac = true; init()");
  run(`
    let granted = reply, rejectGrant, message;
    notify = m => message = m;
    reply = new Promise((_, reject) => rejectGrant = reject);
    let pending = action("authorizeControls");
    window.trayAction("open");
    action("authorizeControls");
  `);
  assert.equal(run("grants.length"), 1);
  assert.equal(modal.open, true);
  assert.match(modal.innerHTML, /LED.*ASUS.*refroidissement/);
  await run('rejectGrant(Error("Annulé")); pending');
  assert.equal(modal.open, false);
  assert.equal(run("message"), "Annulé");
  run('window.trayAction("sensors"); window.onSample({cpu_temp:45}); requestSessionAtStartup()');
  assert.equal(run("grants.length"), 1);
  assert.equal(run("lightAccess || asusConsent"), false);
  assert.equal(run("history.at(-1).cpu_temp"), 45);
  await run('reply = granted; action("authorizeControls")');
  run('window.visibility(true); nav()');
  assert.equal(run("lightAccess && asusConsent && sample.cooling_control.elevated"), true);
  assert.equal(run("grants.length"), 2);
  assert.match(inputs["#head"].innerHTML, /data-act="toggle"/);
  assert.deepEqual([commands,calls,writes], [[],[],[]]);
});

test("avec les sondes et sans UAC, fermer la demande manuelle conserve le suivi", async () => {
  const {run,modal,approve,commands} = lightingPromptFixture();
  await run("window.chromaSensorsReady = true; init()");
  assert.equal(modal.shows, 0);
  await run('action("authorizeControls")');
  assert.match(modal.innerHTML, /Annuler/);
  await run('action("close")');
  assert.equal(modal.open, false);
  run('window.trayAction("open")');
  assert.equal(run("grants.length"), 0);
  await run('action("authorizeControls")');
  await approve();
  assert.equal(run("lightAccess && asusConsent"), true);
  assert.deepEqual(commands, []);
});

test("sans UAC, un seul accord ouvre les accès LED, ASUS et CPU sans envoi", async () => {
  const {run,modal,approve,inputs,calls,writes,saves} = lightingPromptFixture();
  await run("init()");
  assert.equal(modal.open, true);
  assert.match(modal.innerHTML, /LED.*ASUS.*sondes CPU/);
  assert.match(modal.innerHTML, /data-act="quit"/);
  assert.doesNotMatch(modal.innerHTML, /data-act="close"|Annuler/);
  await run('action("close"); window.trayAction("toggle"); dialog("Autre", "")');
  assert.equal(modal.open, true);
  assert.equal(modal.shows, 1);
  assert.equal(run("lightAccess || asusConsent || muted || grants.length"), 0);
  await approve();
  assert.equal(modal.open, false);
  assert.deepEqual(run("structuredClone(grants)"), [{confirm:true}]);
  assert.equal(run("lightAccess && asusConsent && sample.cooling_control.elevated"), true);
  assert.equal(run("rulePermit"), false);
  assert.equal(run("automaticTower(directSession)"), true);
  assert.doesNotMatch(run("lightsToolbar()"), /towerConsent/);
  run('window.visibility(false); window.trayAction("open"); nav()');
  assert.equal(modal.shows, 1);
  assert.match(inputs["#head"].innerHTML, /data-act="toggle"/);
  assert.match(run("inspector()"), /data-act="resend"/);
  assert.doesNotMatch(inputs["#head"].innerHTML + run("inspector()"), /lightsAccess|LED en direct|Activer les LED/);
  assert.deepEqual([calls,writes,saves], [[],[],[]]);
});

test("l’UAC remplace le bouton Autoriser, même lors d’une seconde ouverture pendant la demande", async () => {
  const {run,modal,commands,calls,writes,saves} = lightingPromptFixture();
  await run(`
    window.chromaNeedsUac = true;
    let resolveAccess, granted = reply;
    reply = new Promise(resolve => resolveAccess = resolve);
    init()
  `);
  assert.equal(modal.open, true);
  assert.doesNotMatch(modal.innerHTML, /type="submit"|>Autoriser</);
  run('window.trayAction("open"); window.trayAction("toggle"); requestSessionAtStartup()');
  assert.equal(run("grants.length"), 1);
  assert.equal(run("lightAccess || asusConsent || muted"), false);
  run("resolveAccess(granted)");
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(modal.open, false);
  assert.equal(run("lightAccess && asusConsent && sample.cooling_control.connected"), true);
  run('window.visibility(false); window.trayAction("profiles")');
  assert.equal(run("grants.length"), 1);
  assert.deepEqual([commands,calls,writes,saves], [[],[],[],[]]);
});

test("un refus Windows ou des droits partiels ferment Chroma sans nouvelle demande", async () => {
  for (const result of ['{lights:true,tower:false}', '{lights:true,tower:true,cooling:{connected:true,elevated:false}}', 'Promise.reject(Error("Annulé"))']) {
    const {run,modal,commands,calls,writes} = lightingPromptFixture();
    await run(`window.chromaNeedsUac = true; reply = ${result}; init()`);
    await new Promise(resolve => setImmediate(resolve));
    run('window.trayAction("open")');
    assert.equal(run("grants.length"), 1);
    assert.equal(run("lightAccess || asusConsent"), false);
    assert.equal(modal.shows, 1);
    assert.deepEqual(commands, ["quit"]);
    assert.deepEqual([calls,writes], [[],[]]);
  }
});

test("un refus ou une erreur laisse la demande ouverte, Échap quitte sans réduire", async () => {
  const {run,modal,error,approve,commands,writes} = lightingPromptFixture();
  await run("init()");
  run("reply = {lights:false}");
  await approve();
  assert.match(error.textContent, /incomplet/);
  run('call = async () => {throw Error("Échec IPC")}');
  await approve();
  assert.match(error.textContent, /Échec IPC/);
  assert.equal(modal.open, true);
  assert.equal(run("lightAccess"), false);
  let prevented = false;
  modal.oncancel({preventDefault(){ prevented = true; }});
  assert.equal(prevented, true);
  assert.deepEqual(commands, ["quit"]);
  assert.deepEqual(writes, []);
});

test("un démarrage masqué attend la première ouverture et les tests restent sans demande", async () => {
  for (const mode of ["open","mini","profiles","toggle"]) {
    const {run,modal,approve,writes} = lightingPromptFixture();
    await run("window.trayStart = true; init()");
    assert.equal(modal.shows, 0);
    run(`window.trayAction("${mode}"); window.visibility(true)`);
    assert.equal(modal.shows, 1);
    await approve();
    assert.equal(run("lightAccess && !muted"), true);
    assert.deepEqual(writes, []);
  }
  for (const flag of ["window.chromaSmoke","window.benchmark","document.hidden"]) {
    const {run,modal} = lightingPromptFixture();
    run(`ready = true; ${flag} = true; requestSessionAtStartup()`);
    assert.equal(modal.shows, 0);
    assert.equal(run("grants.length"), 0);
  }
});

test("l’aperçu conserve la dernière modification sans réveiller les contrôleurs", async () => {
  const {run, writes, calls, saves, idle} = fixture(undefined, false);
  run('selection=["ring"]; setColor("#123456"); setColor("#123ABC")');
  await idle();
  assert.equal(saves.length, 1);
  assert.equal(saves[0].scene.colors.ring, "#123ABC");
  assert.equal(run("savedSettings === JSON.stringify(S)"), true);
  assert.deepEqual(calls, []);
  assert.deepEqual(writes, []);
  const preview = run("inspector()");
  assert.doesNotMatch(preview, /lightsAccess|Activer les LED/);
  assert.doesNotMatch(preview, /data-act="(test|resend|report)"/);
});

test("une réponse partielle ou contradictoire ne confirme pas une couleur", async () => {
  const {run, inputs, idle} = fixture({"#dialog":{}, "#sync":{}});
  run(`
    selection=["ring","logo"];
    call = (action, args) => action === "rgb.live" ? {results:[
      {zone:"ring",color:"#123456",ok:true,verified:false},
      {zone:"mouse",ok:true,verified:true}
    ]} : callMock(action,args);
    setColor("#123456");
  `);
  await idle();
  assert.equal(run('last.find(r=>r.zone==="ring").ok'), true);
  assert.equal(run('last.find(r=>r.zone==="logo").ok'), false);
  assert.equal(run('last.some(r=>r.zone==="mouse")'), false);
  assert.match(inputs["#sync"].innerHTML, /Logo Kraken · échec/);
  for (const result of [
    [], [null], [{zone:"ring",ok:true,color:"#123ABC"}],
    [{zone:"ring",ok:true},{zone:"ring",ok:true}],
    [{zone:"ring",ok:false,verified:true}]
  ]) {
    const item = run('zoneResults({ring:"#123456"},' + JSON.stringify(result) + ')[0]');
    assert.equal(item.ok, false);
    assert.equal(item.verified, false);
  }
});

test("le branchement d’un autre modèle annule la couleur différée et écarte la réponse tardive", async () => {
  const {run, idle, writes} = fixture();
  run(`
    zones=selection=["mouse"];
    inv.devices=[{usb:"1532:007D",zones:["mouse"]}];
    let finish;
    call = async (action, args) => {
      if (action === "inventory") return {devices:[{usb:"1532:007C",zones:["mouse"]}]};
      if (action.endsWith(".status") || action === "rgb.check") return {devices:[]};
      const response = await callMock(action, args);
      if (action === "rgb.live") await new Promise(resolve => finish=resolve);
      return response;
    };
    setColor("#903BAC");
  `);
  await run("refresh()");
  run("finish()");
  await idle();
  assert.equal(writes.length, 1);
  assert.equal(run("last.length"), 0);
  assert.equal(run("liveKeys.length"), 0);
  assert.equal(run("outputs.get('razer').final.size"), 0);
});

test("un essai temporisé ne déclare pas de retour sans réponse de restauration", async () => {
  const {run} = fixture();
  run(`
    call = async () => ({results:[
      {zone:"ring",color:"#123456",ok:true},
      {zone:"logo",color:"#123456",ok:false}
    ]});
  `);
  const results = await run('transmit({ring:"#123456",logo:"#123456"},true,{ring:"#000000",logo:"#000000"})');
  assert.equal(results.length, 3);
  assert.equal(results[2].zone, "ring");
  assert.equal(results[2].ok, false);
  assert.match(results[2].message, /^Retour · /);
});

test("une déconnexion pendant Aura ou un essai annule les suites et la confirmation", async () => {
  for (const withAura of [false, true]) {
    const {run, writes} = fixture();
    run(`
      aura.active = ${withAura};
      call = async (action, args) => {
        const colors = args.colors;
        zoneGeneration.set("mouse", 1);
        if (action === "rgb.apply") throw Error("Envoi vers une nouvelle souris");
        if (action === "rgb.test") return {results:[{zone:"mouse",ok:true,verified:true}]};
        return callMock(action,args);
      };
    `);
    const transmission = withAura
      ? 'transmit({board:"#123456", mouse:"#123456"})'
      : 'transmit({mouse:"#123456"},true,{mouse:"#000000"})';
    await assert.rejects(run(transmission), /appareils ont changé/);
    assert.equal(writes.length, Number(withAura));
    assert.equal(run("busy"), false);
    assert.equal(run("last.length"), 0);
  }
});
