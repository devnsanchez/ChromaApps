// Standalone rendering of Chroma. Read-only native actions, sandboxed profile edits.
const fs = require("node:fs"),
  path = require("node:path"),
  assert = require("node:assert/strict"),
  { setTimeout: delay } = require("node:timers/promises"),
  { execFileSync } = require("node:child_process"),
  { chromium } = require("playwright");
const read = (f) => fs.readFileSync(f, "utf8");
const cli = path.resolve("target/release/chroma-cli.exe");
const native = ({ action, ...a }) =>
  JSON.parse(
    execFileSync(cli, [action, "-"], { input: JSON.stringify(a), encoding: "utf8", windowsHide: true }),
  );
const src = read("ui/index.html")
  .replace("<!--LOGO-->", read("assets/brand.svg"))
  .replace(/\/\*([A-Z]+)\*\//g, (_, k) =>
    read(
      "ui/" +
        ({ STYLE: "style.css", COOLSTYLE: "cooling.css", COOL: "cooling.js" }[k] ||
          k.toLowerCase() + ".js"),
    ),
  );
const passive = ["inventory", "sensors", "rgb.check", "razer.check", "display.read"];
(async () => {
  const browser = await chromium.launch({ executablePath: process.env.CHROMA_CHROME || undefined });
  try {
    fs.mkdirSync("evidence", { recursive: true });
    let db = { version: 1 };
    const captured = {},
      samples = [];
    for (const a of passive) {
      const file = "evidence/" + a + ".json";
      if (!fs.existsSync(file) || process.env.REFRESH)
        fs.writeFileSync(file, JSON.stringify(native({ action: a }), null, 2));
      captured[a] = JSON.parse(read(file).replace(/^\uFEFF/, ""));
    }
    // The historical fixture was recorded with the full CAM application open.
    // Simulate the standalone relay, with ASUS LightingService still running.
    captured.sensors = { ...captured.sensors, kraken_online:true, kraken_cam_active:false,
      cam_service_active:true, kraken_shared:true, liquid_temp:30.6, pump_rpm:2155, fan_rpm:1008 };
    captured["rgb.check"].devices = captured["rgb.check"].devices.map((d) =>
      d.id === "kraken" ? { ...d, ready: true, conflicts: [], message: "Kraken simulé" } : d,
    );
    const page = await browser.newPage({ viewport: { width: 1360, height: 856 } });
    const errors = [],
      sizes = [];
    page.on("pageerror", (err) => errors.push(err.message));
    page.setDefaultTimeout(4000);
    let camActive = false;
    const actions = [];
    const liveSince = (start) => actions.slice(start).filter((m) => m.action === "rgb.live");
    const allZones = ["board", "ring", "logo", "keyboard", "mouse", "dock"];
    async function expectLive(start, keys, color) {
      const deadline = Date.now() + 3000;
      const latest = () => Object.assign({}, ...liveSince(start).map((m) => m.colors));
      const matches = (rgb) => keys.every((k) => rgb[k] && (!color || rgb[k] === color));
      while (!matches(latest()) && Date.now() < deadline) await delay(10);
      assert(matches(latest()), JSON.stringify({ keys, color, received: latest() }));
      const controllers = [["board"], ["ring","logo"], ["monitor"], ["keyboard","mouse","dock"]];
      for (const msg of liveSince(start)) {
        assert.equal(msg.confirm, true);
        const sent = Object.keys(msg.colors);
        assert(sent.length && !sent.includes("monitor"));
        assert(controllers.some((group) => sent.every((key) => group.includes(key))));
      }
      return liveSince(start);
    }
    await page.exposeFunction("invokeNative", (msg) => {
      actions.push(msg);
      if (msg.action === "frameTheme") return null;
      if (msg.action === "aura_setup.status") return {eligible:false};
      if (msg.action === "access.session") {
        assert.equal(msg.confirm, true);
        return {lights:true, tower:true, cooling:{connected:true,elevated:true}};
      }
      if (msg.action === "rgb.live") {
        const results = Object.entries(msg.colors).map(([zone, color]) =>
          ({ zone, color, ok: true, status: "sent", message: "Simulation" }));
        return {ok: true, results};
      }
      if (msg.action === "front.read") return {ok:true,value:true,verified:true};
      if (msg.action === "front.set") {
        assert(msg.confirm && msg.expected === true && msg.value === false);
        return {ok:true,value:false,sent:true,verified:true};
      }
      if (msg.action === "front.osd") return {ok:true,message:"Touche simulée",sent:true,verified:false};
      if (passive.includes(msg.action)) return captured[msg.action];
      if (
        [
          "cooling.catalog",
          "cooling.preset",
          "cooling.validate",
          "cooling.preview",
          "cooling.simulate",
          "cooling.kraken_plan",
        ].includes(msg.action)
      )
        return native(msg);
      if (msg.action === "settings.get") return db;
      if (msg.action === "settings.save") {
        db = msg.value;
        return { ok: true };
      }
      if (msg.action === "status") return { startup: { enabled: false } };
      if (msg.action === "direct.status") return {active:false,ok:true};
      if (msg.action === "cam_direct.status") return {active:camActive,ok:true};
      if (msg.action === "cam_direct.start" || msg.action === "cam_direct.stop") {
        assert.equal(msg.confirm,true);
        camActive = msg.action === "cam_direct.start";
        return {ok:true,active:camActive,message:"Simulation"};
      }
      if (msg.action === "kraken.watch" || msg.action === "kraken.unwatch")
        return {ok:true,kraken_watching:msg.action==="kraken.watch", kraken_watch_message:"Lecture simulée"};
      if (msg.action === "aura.status")
        return {
          active: false,
          available: true,
          message: "Contrôle de tous les éclairages ASUS via le service.",
        };
      if (msg.action === "rules.active") return [];
      throw Error("Appel non prévu dans le test " + msg.action);
    });
    await page.evaluate(
      () =>
        (window.ipc = {
          postMessage: (s) => {
            let m = JSON.parse(s);
            window.invokeNative(m).then(
              (data) => window.receive(m.n, null, data),
              (err) => window.receive(m.n, err.message),
            );
          },
        }),
    );
    await page.setContent(src);
    await page.waitForSelector('#dialog[open] [data-act="quit"]');
    await page.evaluate(() => document.querySelector("#dialog form").requestSubmit());
    await page.waitForSelector('[data-act="toggle"]');
    assert.equal(liveSince(0).length, 0);
    await page.evaluate((v) => window.onSample(v), captured.sensors);
    const click = (a) =>
      page
        .locator('[data-act="' + a + '"]')
        .first()
        .click();
    const screenshot = (name) => page.screenshot({ path: "evidence/" + name + ".png" });
    await screenshot("installation");
    assert.equal(await page.locator("[data-zone=monitor]").count(),0);
    await click("showFront");
    await click("frontRead");
    await click("frontToggle");
    await page.locator("dialog[open] [type=submit]").click();
    await page.waitForFunction(()=>document.querySelector("#frontPanel").textContent.includes("Voyant éteint"));
    await click("osdKey:open");
    await page.waitForFunction(()=>document.querySelector("#osdFeedback").textContent.includes("simulée"));
    assert.equal(actions.filter(r=>r.action==="front.osd"&&r.key==="open"&&r.confirm).length,1);
    assert(!(await page.isChecked("#rearOpt")));
    await page.locator("details:has(#rearOpt) summary").click();
    await page.locator("#rearOpt").check();
    await page.waitForFunction(()=>zones.includes("monitor"));
    await click("nav:home");
    assert.equal(liveSince(0).length, 0);
    for (const id of ["board","kraken"]) {
      await click("quickLight:"+id);
      await page.waitForSelector("#qhex");
      assert.equal(await page.locator("dialog[open] :is(.permissions, [type=submit])").count(), 0);
      if(id==="board"){
        await page.selectOption("#qmode","gen1");
        assert.deepEqual(await page.evaluate(()=>directOptions(true,$("#qmode").value)),{boardGen1:true,boardLeds:120});
        assert.deepEqual(await page.evaluate(()=>directOptions(true,"fixed")),{});
        assert.deepEqual(await page.evaluate(()=>directOptions(true,"static",60)),{boardStatic:true,boardLeds:60});
        assert.deepEqual(await page.evaluate(()=>directOptions(false,"static",60)),{});
      }
      const start = actions.length;
      await page.click('[data-quick="#00DB75"]');
      assert.equal(await page.inputValue("#qhex"),"#00DB75");
      const keys = id === "board" ? ["board"] : ["ring", "logo"];
      const sent = await expectLive(start, keys, "#00DB75");
      assert.deepEqual(sent.at(-1).colors, Object.fromEntries(keys.map((k) => [k, "#00DB75"])));
      if (id === "board") {
        assert.equal(sent.at(-1).boardGen1, true);
        await screenshot("tour");
      }
      await page.keyboard.press("Escape");
    }
    await click("nav:display");
    await page.locator("details:has(#rearOpt) summary").click();
    await page.locator("#rearOpt").uncheck();
    await page.waitForFunction(()=>!zones.includes("monitor"));
    await click("nav:home");
    await click("all");
    let start = actions.length;
    await click("resend");
    await expectLive(start, allZones);
    assert.equal(await page.locator("dialog[open]").count(), 0);
    start = actions.length;
    await page.evaluate(()=>{scene().master=0;return action("resend");});
    await expectLive(start, allZones, "#000000");
    assert.equal(await page.locator("dialog[open]").count(), 0);
    await page.evaluate(()=>{scene().master=100;render();});
    await click("nav:settings");
    start = actions.length;
    await click("syncTower");
    const violet = (await expectLive(start, ["board"], "#A900FF")).find((m) => m.colors.board);
    assert.equal(violet.boardGen1, true);
    assert.equal(violet.boardLeds, 120);
    assert.equal(await page.locator("dialog[open]").count(), 0);
    await click("camLease");
    await page.waitForSelector("dialog[open]");
    await page.keyboard.press("Escape");
    assert(!actions.some(r=>["rgb.apply","direct.start","cam_direct.start","kraken.watch"].includes(r.action)));
    const submit = async () => {
      await page.click("dialog[open] [type=submit]");
      await page.waitForSelector("dialog[open]",{state:"hidden"});
    };
    for (const action of ["kraken.watch","kraken.unwatch","cam_direct.start","cam_direct.stop"]) {
      if (!(await page.locator("#krakenAdvanced").evaluate(el=>el.open)))
        await page.locator("#krakenAdvanced summary").click();
      await click(action.startsWith("kraken.")?"watchKraken":"camLease");
      await submit();
      assert.equal(actions.filter(r=>r.action===action && r.confirm===true).length,1);
      if (action==="cam_direct.start") {
        await page.evaluate(()=>window.onSample({liquid_temp:30.6,pump_rpm:2155,fan_rpm:1008,kraken_watching:true,cam_session:{active:true,phase:"active",message:"Session simulée"}}));
        assert.match(await page.innerText("#krakenReading"),/2155.+1008/);
        assert.equal(await page.locator('[data-act="watchKraken"]').count(),0);
      }
    }
    await page.evaluate((v) => window.onSample(v), captured.sensors);
    await click("nav:home");
    const savedRgb = captured["rgb.check"];
    const available = {devices:[
      {id:"kraken",zones:["ring","logo"],ready:true,conflicts:[]},
      {id:"board",zones:["board"],ready:true,conflicts:[]},
      {id:"monitor",zones:["monitor"],ready:true,conflicts:[]}
    ]};
    captured["rgb.check"] = available;
    await click("syncTower:custom");
    await page.waitForSelector("#syncHex");
    assert.equal(await page.locator("#syncScreen").count(),0);
    assert(await page.isChecked("#syncKraken"));
    start = actions.length;
    await page.click('[data-common="#00C2FF"]');
    assert.equal(await page.inputValue("#syncHex"),"#00C2FF");
    assert(await page.isChecked("#syncRazer"));
    const common = await expectLive(start, allZones, "#00C2FF");
    assert.equal(common.filter(m => !m.settled).length, 3);
    assert.deepEqual(common.find((m) => m.colors.ring).colors, {ring:"#00C2FF",logo:"#00C2FF"});
    assert.equal(await page.locator("dialog[open] :is(.permissions, [type=submit])").count(), 0);
    assert(!actions.slice(start).some(r=>["rgb.apply","direct.start","cam_direct.start"].includes(r.action)));
    await page.keyboard.press("Escape");
    captured["rgb.check"] = {...available,devices:available.devices.map(d =>
      d.id==="kraken"?d:{...d,ready:false,conflicts:["ASUS LightingService"]})};
    await page.evaluate(()=>refresh());
    await click("nav:settings");
    await page.evaluate(() => {
      updateAsusPanel({active:true,phase:"active"});
      $("#leds").value="72";
      window.onSample({asus_session:{active:false,phase:"error",message:"Session arrêtée"}});
    });
    await page.waitForSelector("#asusPanel [data-act=lease]");
    assert.match(await page.innerText("#asusPanel"),/Accès exclusif/);
    assert.equal(await page.inputValue("#leds"),"72");
    captured["rgb.check"] = savedRgb;
    await page.evaluate(() => {
      towerAccess = "idle";
      return refresh();
    });
    await click("nav:home");
    if (process.env.SHORT) return;
    for (const [w, h] of [
      [1360, 856],
      [1024, 740],
      [800, 580],
      [1920, 1080],
    ]) {
      await page.setViewportSize({ width: w, height: h });
      for (const name of [
        "home",
        "studio",
        "cooling",
        "display",
        "profiles",
        "monitor",
        "diagnostic",
        "migration",
        "settings",
      ]) {
        await page.evaluate((k) => go(k), name);
        if (name === "display") {
          await click("ddc");
          await page.waitForSelector("#ddc-brightness");
        }
        await page.evaluate(() => ($("#toast").className = ""));
        const info = await page.evaluate(() => ({
          w: main.scrollWidth - main.clientWidth,
          h: main.scrollHeight - main.clientHeight,
          body: document.body.scrollWidth - innerWidth,
          txt: main.innerText.length,
          head: $("#head").scrollWidth - $("#head").clientWidth,
        }));
        sizes.push({ name, w, ...info, width: w });
        assert(
          info.w <= 2 && info.body <= 2 && info.head <= 2 && info.txt > 20,
          JSON.stringify({ name, w, info }),
        );
        if (
          (w === 1360 &&
            ["cooling", "monitor", "profiles", "studio", "display", "migration"].includes(name)) ||
          (w === 800 && name === "home")
        )
          await screenshot(name + w);
      }
    }
    await page.setViewportSize({ width: 1360, height: 856 });
    await click("nav:home");
    await page.locator("[data-zone=keyboard]").first().click();
    start = actions.length;
    await click("color:#FFFFFF");
    assert.deepEqual((await expectLive(start, ["keyboard"], "#FFFFFF")).at(-1).colors, { keyboard: "#FFFFFF" });
    assert.equal(await page.inputValue("#hex"), "#FFFFFF");
    await click("lock");
    await click("all");
    start = actions.length;
    await click("color:#FF4452");
    const unlocked = await expectLive(start, allZones.filter((k) => k !== "keyboard"), "#FF4452");
    assert(!unlocked.some((m) => Object.hasOwn(m.colors, "keyboard")));
    assert.deepEqual(await page.evaluate(() => [raw("keyboard"), raw("board"), raw("monitor")]), ["#FFFFFF", "#FF4452", "#A900FF"]);
    await click("save");
    await page.fill("#name", "Test sans USB");
    await page.locator("#dialog button[type=submit]").click();
    await page.waitForSelector("#dialog", { state: "hidden" });
    assert.equal(db.profiles[0].name, "Test sans USB");
    await click("nav:migration");
    await click("cam");
    await page.locator("#dialog button[type=submit]").click();
    await page.waitForSelector("#dialog", { state: "hidden" });
    assert(
      db.profiles.find(
        (p) =>
          p.name === "CAM · razer" && p.scene.colors.logo === "#A900FF" && p.sourceColors.all === "#FFFFFF",
      ),
    );
    await click("cam");
    assert.equal(await page.locator("#dialog").isVisible(), false);
    await click("rollback");
    assert.equal(db.profiles.length, 1);
    await click("nav:home");
    await click("test");
    await page.locator("#dialog button[type=submit]").click();
    assert.equal(await page.isVisible("#dialog"), true);
    await page.keyboard.press("Escape");
    start = actions.length;
    await click("toggle");
    await expectLive(start, ["board", "ring", "logo"], "#000000");
    assert.equal(await page.isVisible("#dialog"), false);
    await click("nav:studio");
    await click("layer");
    assert.equal(await page.locator("#at0").count(), 1);
    await page.locator("[data-zone=ring]").first().click();
    await click("pixel");
    await click("fill");
    assert.equal(await page.locator("[data-pixel]").count(), 8);
    await click("reverse");
    await page.evaluate(async () => {
      S.rules = [{ name: "Nuit", exe: "", start: "00:00", end: "00:00" }];
      await rules();
    });
    assert.equal(await page.evaluate(() => S.active), "Nuit");
    await page.evaluate(async () => {
      S.rules = [];
      await rules();
    });
    assert.equal(await page.evaluate(() => S.active), "Test sans USB");
    await page.evaluate(() => {
      window.trayAction("mini");
    });
    assert(await page.isVisible("#mini"));
    await page.evaluate(() => window.trayAction("full"));
    await page.emulateMedia({ reducedMotion: "reduce" });
    await click("nav:settings");
    await page.selectOption("#theme", "light");
    await click("nav:home");
    await screenshot("light");
    fs.writeFileSync(
      "evidence/ui-report.json",
      JSON.stringify(
        {
          sizes,
          errors,
          profile: true,
          import: true,
          undoImport: true,
          liveLighting: true,
          mini: true,
          schedule: true,
          pixels: true,
        },
        null,
        2,
      ),
    );
    console.log("layouts", sizes.length, "errors", errors);
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
})().catch((err) => {
  console.error(err);
  process.exitCode = 1;
});
