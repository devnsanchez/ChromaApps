// Pure JS. No WebView, registry, desktop, input or hardware access.
const test = require("node:test");
const assert = require("node:assert/strict");
const vm = require("node:vm");
const fs = require("node:fs");
const source = fs.readFileSync("ui/app.js", "utf8")
  .replace(/\ninit\(\)\.catch\(/, "\nif (false) init().catch(");
function fixture() {
  const commands = [], saves = [];
  const context = vm.createContext({
    window:{addEventListener() {}},
    document:{querySelector:() => null, addEventListener() {}},
    structuredClone, clearTimeout,
    matchMedia:() => ({addEventListener() {}}),
    send(cmd) { commands.push(cmd); },
    saveMock:async (name, args) => {
      assert.equal(name, "settings.save");
      saves.push(structuredClone(args.value));
      return {ok:true};
    },
  });
  const run = script => vm.runInContext(script, context);
  run(source);
  run("lightAccess = true; call = saveMock; command = send; window.busyQuit = () => send('busy');");
  return {run, commands, saves};
}

test("close to tray survives a restart and does not change Windows startup", async () => {
  const {run, commands, saves} = fixture();
  await run("boot = true; S = normalize({version:1}); window.requestClose()");
  await run("action('quit')");
  await run("setCloseToTray(false)");
  await run("S = normalize(JSON.parse(savedSettings)); window.requestClose()");
  await run("setCloseToTray(true)");
  await run("S = normalize(JSON.parse(savedSettings)); window.requestClose()");
  await run("window.trayUnavailable = true; window.requestClose()");
  assert.deepEqual(commands, ["quit", "quit", "quit", "hide", "quit"]);
  assert.equal(run("boot"), true);
  assert.deepEqual(saves.map(s => s.closeToTray), [false, true]);
});

test("fermer pendant la demande d’accès quitte même si la réduction est activée", async () => {
  const {run, commands, saves} = fixture();
  await run("lightAccess = false; S.closeToTray = true; window.requestClose()");
  assert.deepEqual(commands, ["quit"]);
  assert.deepEqual(saves, []);
});

test("failed save rolls back and a busy writer prevents quitting", async () => {
  const {run, commands} = fixture();
  run("call = async () => { throw Error('refus'); }");
  await assert.rejects(run("setCloseToTray(false)"), /refus/);
  await run("window.requestClose()");
  await run("S.closeToTray = false; busy = true; window.requestClose()");
  assert.deepEqual(commands, ["quit", "busy"]);
});

test("closing immediately after switching off waits for the save", async () => {
  const {run, commands} = fixture();
  const started = run(`
    let finish;
    new Promise(start => {
      call = () => new Promise(resolve => {finish = resolve; start();});
    });
  `);
  const save = run("setCloseToTray(false)");
  const exit = run("window.requestClose()");
  assert.deepEqual(commands, []);
  await started;
  run("finish({ok:true})");
  await Promise.all([save, exit]);
  assert.deepEqual(commands, ["quit"]);
});

test("Quitter depuis la zone de notification sauvegarde la dernière couleur avant de fermer", async () => {
  const {run, commands, saves} = fixture();
  await run('S.closeToTray = true; S.scene.colors.board = "#76FF3E"; liveSaveTimer = 1; window.requestClose(true)');
  assert.equal(saves.length, 1);
  assert.equal(saves[0].scene.colors.board, "#76FF3E");
  assert.deepEqual(commands, ["quit"]);
  await run('osdBusy = true; window.requestClose(true)');
  assert.deepEqual(commands, ["quit", "busy"]);
});
