// Isolated editor logic, with an in-memory JSON round trip and no native IPC.
const test = require("node:test");
const assert = require("node:assert/strict");
const vm = require("node:vm");
const fs = require("node:fs");
const source = fs.readFileSync("ui/app.js", "utf8")
  .replace("\ninit().catch(", "\nif (false) init().catch(");

function curves() {
  const entry = (channel, low, middle) => ({
    preset: "custom", mapping: {name: channel},
    profile: {
      channel, source: "liquid", points: [[20, low], [35, middle], [50, 100]],
      gpu_points: [], fixed: null, smoothing: 0, hysteresis: 0, rise: 0, fall: 0,
    },
  });
  return {version: 1, selected: "kraken_pump", channels: {
    kraken_fan: entry("kraken_fan", 35, 54),
    kraken_pump: entry("kraken_pump", 65, 77),
  }};
}

function fixture() {
  const calls = [];
  let file, confirm, saved;
  const ctx = vm.createContext({
    window: {addEventListener() {}}, paths: {}, structuredClone, clearTimeout,
    document: {querySelector: () => null, querySelectorAll: () => [], addEventListener() {}},
    matchMedia: () => ({addEventListener() {}}),
    compare: (_title, _body, _action, callback) => { confirm = callback; },
    mock: async (name, args) => {
      calls.push(name);
      if (name === "export") { file = JSON.stringify(args.value); return true; }
      if (name === "profile.import") return JSON.parse(file);
      if (name === "settings.save") { saved = structuredClone(args.value); return {ok:true}; }
      assert.fail("Appel inattendu " + name);
    },
  });
  const run = script => vm.runInContext(script, ctx);
  run(source);
  run(`call = mock; dialog = compare; render = notify = go = () => {};
      ready = true; zones = selection = ["board", "ring", "logo"];`);
  return {run, calls, state: run("S"), confirm: () => confirm(),
    file: () => JSON.parse(file), saved: () => saved};
}

test("les deux courbes Kraken passent par l’export puis l’import sans appliquer la scène ni les consignes", async () => {
  const f = fixture();
  f.state.cooling = curves();
  f.state.scene.colors.ring = "#592FFE";
  const before = structuredClone(f.state);
  await f.run('action("export")');
  assert.deepEqual(structuredClone(f.state), before);
  assert.deepEqual(f.file().profiles[0].cooling, curves());
  f.state.scene.colors.ring = "#101010";
  delete f.state.cooling;
  const active = structuredClone(f.state.scene);
  await f.run('action("import")');
  assert.equal(f.state.profiles.length, 0);
  await f.confirm();
  assert.deepEqual(f.saved().scene, active);
  assert.equal(f.saved().cooling, undefined);
  assert.deepEqual(f.saved().profiles[0].cooling, curves());
  assert.deepEqual(f.saved().profiles[0].scene, before.scene);
  assert.deepEqual(f.calls, ["export", "profile.import", "settings.save"]);
});

test("une scène déjà nommée garde ses propres courbes et le nouveau nom évite les doublons", async () => {
  const f = fixture();
  f.state.cooling = curves();
  const previous = curves();
  previous.channels.kraken_fan.profile.points[1][1] = 60;
  f.state.profiles.push(
    {name: "SCÈNE COURANTE", scene: structuredClone(f.state.scene), cooling: previous},
    {name: "Scène courante 2", scene: structuredClone(f.state.scene)},
  );
  const before = structuredClone(f.state.profiles);
  await f.run('action("export")');
  const {profiles} = f.file();
  assert.deepEqual(profiles.slice(0, 2), before);
  assert.equal(profiles[2].name, "Scène courante 3");
  assert.deepEqual(profiles[2].cooling, curves());
  await f.run('action("import")');
  await f.confirm();
  assert.deepEqual(f.saved().profiles, [...before, {...profiles[2], from: "Import local"}]);
});

test("la limite de 128 profils conserve toutes les entrées et ignore l’ordre des clés JSON", async () => {
  const f = fixture();
  f.state.cooling = curves();
  for (let i = 0; i < 127; i++)
    f.state.profiles.push({name: "Profil " + i, scene: structuredClone(f.state.scene)});
  await f.run('action("export")');
  assert.equal(f.file().profiles.length, 128);
  const copy = f.file().profiles[127];
  copy.cooling = Object.fromEntries(Object.entries(copy.cooling).reverse());
  f.state.profiles.push(copy);
  await f.run('action("export")');
  assert.equal(f.file().profiles.length, 128);
  f.state.cooling.channels.kraken_pump.profile.points[1][1]++;
  await assert.rejects(f.run('action("export")'), /128 profils/);
  assert.equal(f.state.profiles.length, 128);
  assert.deepEqual(f.calls, ["export", "export"]);
});

test("un export sans réglage de refroidissement reste compatible avec les profils lumineux", async () => {
  const f = fixture();
  await f.run('action("export")');
  const profile = f.file().profiles[0];
  assert.equal(Object.hasOwn(profile, "cooling"), false);
  f.state.profiles.push(profile);
  await f.run('action("export")');
  assert.equal(f.file().profiles.length, 1);
});
