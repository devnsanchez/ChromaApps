// Chroma UI in memory only. No WebView, USB, input events or user settings.
// NODE_PATH points to the same jsdom 26 installation as cooling-dom.cjs.
const fs = require("node:fs");
const assert = require("node:assert/strict");
const vm = require("node:vm");
const { JSDOM } = require("jsdom");
const load = path => fs.readFileSync(path, "utf8")
  .replace("\ninit().catch(", "\nif (false) init().catch(");
const source = load(process.env.CHROMA_APP_JS || "ui/app.js");
const html = fs.readFileSync("ui/index.html", "utf8");
const icons = fs.readFileSync("ui/icons.js", "utf8");

function fixture(app = source) {
  const dom = new JSDOM(html, {runScripts:"outside-only", pretendToBeVisual:true});
  const w = dom.window, timers = new Map(), calls = [];
  let id = 0, now = 100000;
  w.structuredClone = structuredClone;
  w.matchMedia = () => ({matches:false, addEventListener() {}});
  w.Date.now = () => now;
  w.setInterval = (fn, delay) => { timers.set(++id, {delay,fn}); return id; };
  w.clearInterval = n => timers.delete(n);
  w.mock = async name => {
    calls.push(name);
    if (name === "status") return {version:"test"};
    if (name === "settings.get") return {version:1};
    if (name === "inventory") return {devices:[],conflicts:[],displays:[]};
    if (name === "rgb.check") return {devices:[]};
    if (["aura.status","aura_setup.status","direct.status","cam_direct.status","rules.active"].includes(name)) return [];
    throw Error(name);
  };
  const run = script => vm.runInContext(script, dom.getInternalVMContext());
  run(icons + "\n" + app + "\nlightAccess = true; call = mock; command = render = () => {};");
  const advance = async delay => {
    now += delay;
    for (const t of [...timers.values()]) if (t.delay === delay) await t.fn();
  };
  return {run, timers, calls, advance, doc:w.document, close:()=>w.close()};
}
// Compare two trusted local revisions in one process, alternating the first
// renderer each round. Only the meter update is timed, never file or DOM setup.
function compareMeters(previous) {
  const views = [fixture(load(previous)), fixture(source)];
  try {
    for (const missing of [false, true]) {
      const draws = views.map(({run}) => run(`i => {
        sample = {timestamp:3000*i, cpu_temp:45+i%12, gpu_temp:60+i%9,
          liquid_temp:30+i%3, pump_rpm:1800+i%20};
        if (${missing} && i%8 === 0) { delete sample.gpu_temp; delete sample.pump_rpm; }
        history.push(sample);
        if (history.length > 1200) history.shift();
        drawMeters();
      }`));
      const times = [[], []];
      for (let round = 0; round < 12; ++round) {
        for (const id of round % 2 ? [1,0] : [0,1]) {
          for (let i = 0; i < 120; ++i) {
            const start = performance.now();
            draws[id](round * 120 + i);
            if (round >= 2) times[id].push(performance.now()-start);
          }
        }
      }
      for (const [id, ms] of times.entries()) {
        ms.sort((a,b) => a-b);
        console.log({missing, revision:id ? "current" : "previous", n:ms.length,
          medianUs:Math.round(ms[599]*1000), p95Us:Math.round(ms[1139]*1000)});
      }
    }
  } finally { views.forEach(view => view.close()); }
}
function meters(isMini) {
  const {run,doc,close} = fixture();
  try {
    run("mini = " + isMini);
    const draw = run('(i) => { sample = {cpu_temp:45+i%12,gpu_temp:60+i%9,liquid_temp:30+i%3,pump_rpm:1800+i%20}; history.push(sample); drawMeters(); }');
    for(let i=0;i<40;i++) draw(i);
    const button = doc.querySelector(isMini ? "#mini button" : "#meters button");
    const times = [];
    let replaced = 0;
    for(let i=0;i<120;i++) {
      const t=performance.now();
      draw(i);
      times.push(performance.now()-t);
      if (!button.isConnected) replaced++;
    }
    times.sort((a,b)=>a-b);
    const quantile = p => +times[Math.ceil(p*times.length)-1].toFixed(3);
    const result = {mini:isMini, replaced, p50:quantile(.5), p95:quantile(.95), p99:quantile(.99)};
    if (!process.env.CHROMA_APP_JS) {
      assert.equal(replaced,0);
      assert.equal(doc.querySelector(isMini ? "#meters" : "#mini").childElementCount,0);
      assert.match(doc.querySelector(isMini ? "#mini .box" : "#meters strong").textContent, /56 °C/);
      if (!isMini) assert.equal(doc.querySelector("#meters polyline").getAttribute("points").split(" ").length,32);
    }
    return result;
  } finally { close(); }
}
async function scans(hidden) {
  const {run,advance,calls,close} = fixture();
  try {
    await run("init()");
    if (hidden) run("window.visibility(false)");
    calls.length = 0;
    for (let i=0;i<9;i++) await advance(20000);
    const count = key => calls.filter(name => name === key).length;
    return {hidden,checks:count("rgb.check"),inventories:count("inventory"),calls:calls.length};
  } finally { close(); }
}
async function switchViews() {
  const {run,doc,close} = fixture();
  try {
    await run("init()");
    const meter = doc.querySelector("#meters button");
    run('window.onSample({cpu_load:56.2, reasons:{cpu_temp:"CAM <exemple>"}})');
    assert.equal(meter.title,"CAM <exemple>");
    assert.equal(meter.querySelector("strong").textContent,"— Charge 56 %");
    run('window.trayAction("mini"); window.onSample({cpu_temp:45})');
    const compact = doc.querySelector("#mini .box b");
    assert.equal(compact.textContent,"45 °C");
    assert.equal(meter.querySelector("strong").textContent,"— Charge 56 %");
    run("window.visibility(false); window.onSample({cpu_temp:50})");
    assert.equal(compact.textContent,"45 °C");
    run('window.trayAction("full")');
    assert.equal(meter,doc.querySelector("#meters button"));
    assert.equal(meter.querySelector("strong").textContent,"50 °C");
    assert.equal(meter.title,"CPU");
    assert.equal(meter.querySelector("polyline").getAttribute("points"),"0,26 90,5");
    const line = meter.querySelector("polyline");
    for (const [timestamp, value, hasSegment] of [
      [1000,undefined,false], [4000,45,false], [7000,48,true],
      [20000,52,false], [23000,54,true], [1000,56,false]
    ]) {
      run("window.onSample(" + JSON.stringify({timestamp, cpu_temp:value}) + ")");
      assert.equal(line.hasAttribute("points"),hasSegment);
      assert.equal(line.ownerSVGElement.style.display,hasSegment ? "" : "none");
    }
    run('window.trayAction("mini")');
    assert.equal(compact.textContent,"56 °C");
  } finally {
    // Let the asynchronous inventory/setup callbacks finish before disposing of the DOM.
    await new Promise(resolve => setImmediate(resolve));
    close();
  }
}
async function main() {
  if (process.argv[2] === "--compare") return compareMeters(process.argv[3]);
  console.log("ms",meters(false),meters(true));
  const visible = await scans(false), hidden = await scans(true);
  console.log("180 s",visible,hidden);
  if (!process.env.CHROMA_APP_JS) {
    assert.equal(visible.checks,9);
    assert.equal(visible.inventories,3);
    assert.equal(hidden.calls,0);
    await switchViews();
  }
}
main().catch(e=>{ console.error(e);process.exitCode=1; });
