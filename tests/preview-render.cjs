// Render the shipped markup only, with a synthetic inventory. No native IPC,
// network, input events, desktop capture, or profile. Requires playwright-core.
const fs = require("node:fs");
const assert = require("node:assert/strict");
const {chromium} = require("playwright-core");
const read = file => fs.readFileSync(file, "utf8");
const output = process.env.CHROMA_PRINT_DIR || "target/validation-v1";
const html = read("ui/index.html")
  .replace("<!--LOGO-->", () => read("assets/brand.svg"))
  .replace(/\/\*([A-Z]+)\*\//g, (_, key) => {
    const files = {STYLE:"style.css", COOLSTYLE:"cooling.css", COOL:"cooling.js"};
    return read("ui/" + (files[key] || key.toLowerCase() + ".js"))
      .replace("\ninit().catch(", "\nif (false) init().catch(");
  });

(async () => {
  const browser = await chromium.launch({headless:true, executablePath:process.env.CHROMA_CHROME});
  try {
    const page = await browser.newPage({reducedMotion:"reduce", offline:true});
    const errors = [];
    page.on("pageerror", e => errors.push(e.message));
    await page.emulateMedia({media:"screen"});
    await page.setContent(html);
    const favicon = await page.evaluate(async () => {
      const link = document.querySelector('link[rel="icon"]');
      const image = new Image();
      image.src = link.href;
      await image.decode();
      const brand = document.querySelector(".brand svg");
      return image.naturalWidth > 0 && link.href ===
        "data:image/svg+xml," + encodeURIComponent(new XMLSerializer().serializeToString(brand));
    });
    assert.ok(favicon, "The favicon must use the current embedded symbol");
    await page.evaluate(() => {
      zones = ["board","ring","logo","keyboard","mouse","dock"];
      inv = {devices:zones.map(id => ({id, name:names[id], zones:[id]})), conflicts:[], displays:[]};
      selection = [...zones];
      S = normalize({theme:"dark", version:1, active:"Crépuscule", scene:{colors:{
        board:"#FF783B", ring:"#F6C453", logo:"#F6C453", keyboard:"#65C8F6", mouse:"#65C8F6", dock:"#65C8F6"
      }}});
      S.profiles.push({name:S.active, scene:structuredClone(S.scene)});
      ready = lightAccess = true;
      const start = Date.now() - 31 * 3000;
      history = Array.from({length:32}, (_, i) => ({
        timestamp:start + i * 3000,
        cpu_temp:45 + Math.round(3*Math.sin(i*.76) + 2*Math.sin(i*1.72)),
        gpu_temp:52 + Math.round(3*Math.cos(i*.51) + Math.sin(i*2.7)),
        liquid_temp:31 + Math.sin(i*.25),
        pump_rpm:1985 + Math.round(7*Math.sin(i*1.37) + 9*Math.sin(i*.36)),
      }));
      sample = history.at(-1);
      api.call = async name => {
        if (name === "cooling.catalog") return {channels:[]};
        throw Error(name);
      };
      drawMeters();
      render();
      document.documentElement.style.setProperty("print-color-adjust", "exact");
      document.documentElement.style.setProperty("-webkit-print-color-adjust", "exact");
    });
    fs.mkdirSync(output, {recursive:true});
    const overflow = [];
    let layouts = 0;
    for (const [width,height] of [[1360,856],[1181,720],[1080,680],[931,690],[920,640],[800,580]]) {
      await page.setViewportSize({width,height});
      for (const view of ["desk","tower","list","screen","preview","studio","profiles","monitor","settings","display","diagnostic","migration","cooling"]) {
        await page.evaluate(async view => {
          window.chromaSensorsReady = view === "preview";
          lightAccess = !window.chromaSensorsReady;
          inv.devices = zones.map(id => ({id, name:names[id], zones:[id]}));
          if (view === "screen") inv.devices.push({id:"monitor", name:"Écran", zones:["monitor"]});
          page = Object.hasOwn(pages, view) ? view : "home";
          mode = ["list", "tower"].includes(view) ? view : "desk";
          await render();
        }, view);
        for (const theme of ["dark","light"]) {
          ++layouts;
          const failures = await page.evaluate(async light => {
            document.documentElement.classList.toggle("light", light);
            await document.fonts.ready;
            const targets = "#head,#main,.home,.plot,.plotbar,.zone-row,.inspector,#meters,#meters button,.swatches,.profile,.quick-profile";
            const failed = [...document.querySelectorAll(targets)]
              .filter(el => el.scrollWidth > el.clientWidth + 1)
              .map(el => [el.id || el.className, el.scrollWidth - el.clientWidth]);
            if (page === "home" && mode === "desk" && innerWidth === 800 && !hasDisplay()) {
              const footer = document.querySelector("#meters").getBoundingClientRect().top;
              for (const el of document.querySelectorAll(".zones, .bottom")) {
                if (el.getBoundingClientRect().bottom > footer) failed.push([el.className, "footer"]);
              }
            }
            return failed;
          }, theme === "light");
          if (failures.length) overflow.push({view, width, theme, failures});
          if (view === "desk" && (width === 1360 || width === 800) ||
              width === 1360 && theme === "dark" && ["profiles","screen","monitor","preview"].includes(view)) {
            const name = view === "desk" ? "home" : view;
            await page.pdf({path:output + "/" + name + "-" + width + "-" + theme + ".pdf",
              width:width+"px",height:height+"px",printBackground:true});
          }
        }
      }
    }
    const checks = await page.evaluate(() => {
      page = "home";
      scene().colors.board = "#2200FE";
      render();
      const color = document.querySelector("[data-rig-hex=board]").textContent;
      const projection = () => [
        document.querySelector(".stage svg").getAttribute("viewBox"),
        document.querySelector("[data-place=pc] > g").getAttribute("transform"),
      ].join("/");
      moving = true;
      render();
      const before = projection();
      S.layout = {pc:[93,24]};
      moving = false;
      render();
      const stable = before === projection();
      const pose = document.querySelector("[data-place=pc]").getAttribute("transform");
      const guides = document.querySelectorAll(".guide").length;
      S.layout = {};
      zones = selection = [];
      render();
      return {color, pose, stable, guides, empty:!!document.querySelector('[data-act="refresh"]')};
    });
    assert.deepEqual(checks, {color:"#2200FE", pose:"translate(93 24)", stable:true, guides:0, empty:true});
    assert.deepEqual(errors, []);
    assert.deepEqual(overflow, []);
    console.log(layouts, "layouts verified, 8 offscreen prints");
  } finally { await browser.close(); }
})().catch(err => {console.error(err); process.exitCode = 1;});
