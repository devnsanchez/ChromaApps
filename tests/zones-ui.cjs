// Depuis la racine du dépôt, node tests/zones-ui.cjs. Données fictives en mémoire.
const { strict: assert } = require("node:assert");
const { readFileSync } = require("node:fs");
const { chromium } = require(process.env.CHROMA_CHROME ? "playwright-core" : "playwright");
const read = (file) => readFileSync(file, "utf8");
const doc = read("ui/index.html")
  .replace("<!--LOGO-->", () => read("assets/brand.svg"))
  .replace(/\/\*([A-Z]+)\*\//g, (_, key) => {
    const files = { STYLE: "style.css", COOLSTYLE: "cooling.css", COOL: "cooling.js" };
    return read("ui/" + (files[key] || key.toLowerCase() + ".js"));
  });

(async () => {
  const browser = await chromium.launch({ executablePath: process.env.CHROMA_CHROME || undefined });
  try {
    const page = await browser.newPage({ reducedMotion: "reduce" });
    const errors = [];
    page.on("pageerror", (e) => errors.push(e.message));
    await page.evaluate(() => {
      const zones = ["board", "ring", "logo", "keyboard", "mouse", "dock", "monitor"];
      const replies = {
        "settings.get": {
          theme: "dark",
          favorites: ["#214365"],
          labels: { mouse: "Souris de jeu sur le bureau principal" },
          scene: { colors: { board: "#FF6600", ring: "#FFFFEE" }, locked: ["logo"] },
        },
        status: { version: "test" },
        frameTheme: null,
        "aura_setup.status": { eligible: false },
        "access.session": { lights: true, tower: true, cooling: { connected: true, elevated: true } },
        inventory: { devices: zones.map((zone) => ({ id: zone, name: "Appareil de test", zones: [zone] })) },
        "rgb.check": { devices: [
          { id: "board", zones: ["board"], detected: true, ready: true, conflicts: [] },
          { id: "kraken", zones: ["ring","logo"], detected: true, ready: true, conflicts: [] },
        ] },
        "razer.check": { ready: true },
        "direct.status": { active: false },
        "cam_direct.status": { active: false },
        "aura.status": { active: false },
        "rules.active": [],
      };
      window.unexpected = [];
      window.mockLighting = [];
      window.mockSaves = [];
      window.ipc = { postMessage(message) {
        const { n, action, colors, confirm, value } = JSON.parse(message);
        if (action === "settings.save") {
          window.mockSaves.push(value);
          return window.receive(n, null, { ok: true });
        }
        if (action === "rgb.live") {
          window.mockLighting.push({ colors, confirm });
          const results = Object.entries(colors).map(([zone, color]) =>
            ({ zone, color, ok: true, status: "sent", message: "Simulation" }));
          return window.receive(n, null, { ok: true, results });
        }
        if (!Object.hasOwn(replies, action)) window.unexpected.push(action);
        window.receive(n, null, replies[action]);
      }};
    });
    await page.setContent(doc);
    await page.waitForSelector('#dialog[open] [data-act="quit"]');
    await page.evaluate(() => document.querySelector("#dialog form").requestSubmit());
    await page.waitForSelector('[data-act="resend"]');
    const click = (key) => page.locator(`[data-act="${key}"]`).first().click();
    const lock = (key) => page.locator(`[data-act="lockZone:${key}"]`);
    const zone = (key) => page.locator(`[data-zone="${key}"]`);
    assert.equal(await page.locator(".zone-lock").count(), 6);
    assert.equal(await page.locator("[data-zone=monitor]").count(), 0);
    assert.equal(await lock("logo").getAttribute("aria-pressed"), "true");
    await zone("board").press("Enter");
    assert.equal(await page.locator("#hex").inputValue(), "#FF6600");
    await lock("ring").press("Enter");
    assert.equal(await page.evaluate(() => document.activeElement?.dataset.act), "lockZone:ring");
    assert.equal(await zone("board").getAttribute("aria-pressed"), "true");
    assert.equal(await zone("ring").getAttribute("aria-pressed"), "false");
    await zone("ring").click({ modifiers: ["Control"] });
    assert.deepEqual(await page.evaluate(() => window.mockLighting), []);
    await click("color:#214365");
    await page.waitForFunction(() => window.mockLighting.length && window.mockSaves.at(-1)?.scene.colors.board === "#214365");
    const boardOnly = { colors: { board: "#214365" }, confirm: true };
    assert.deepEqual(await page.evaluate(() => window.mockLighting), [boardOnly]);
    assert.equal(await page.evaluate(() => window.mockSaves.at(-1).scene.colors.ring), "#FFFFEE");
    await click("mode:list");
    assert.equal(await page.locator("[data-hex=board]").textContent(), "#214365");
    assert.equal(await page.locator("[data-hex=ring]").textContent(), "#FFFFEE");
    assert.equal(await page.locator('[data-act="apply"]').count(), 0);
    await click("resend");
    await page.waitForFunction(() => window.mockLighting.length >= 2);
    assert.deepEqual(await page.evaluate(() => window.mockLighting), [boardOnly, boardOnly]);
    assert.equal(await page.locator("dialog[open]").count(), 0);
    for (const [width, height] of [[1360,856],[1181,720],[1080,680],[931,690],[920,640],[800,580]]) {
      await page.setViewportSize({ width, height });
      for (const mode of ["desk", "tower", "list"]) {
        await click("mode:" + mode);
        for (const light of [false, true]) {
          const overflow = await page.evaluate((light) => {
            document.documentElement.classList.toggle("light", light);
            return [...document.querySelectorAll("#head,#main,.home,.plot,.plotbar,.zone-row,.inspector,#meters")]
              .filter((node) => node.scrollWidth > node.clientWidth + 1)
              .map((node) => node.id || node.className);
          }, light);
          assert.deepEqual(overflow, [], `Débordement ${width} px · ${mode} · ${overflow.join(", ")}`);
        }
      }
    }
    await click("nav:studio");
    assert.equal(await lock("ring").getAttribute("aria-pressed"), "true");
    await click("lock");
    assert.equal(await lock("board").getAttribute("aria-pressed"), "true");
    await click("lock");
    assert.equal(await lock("board").getAttribute("aria-pressed"), "false");
    assert.equal(await lock("logo").getAttribute("aria-pressed"), "true");
    assert.deepEqual(await page.evaluate(() => window.unexpected), []);
    assert.deepEqual(errors, []);
    console.log("Bureau, tour, liste, studio, cadenas, couleurs immédiates et sauvegarde · 6 formats, 2 thèmes · OK");
  } finally {
    await browser.close();
  }
})();
