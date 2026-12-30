// Render the shipped markup only, with a synthetic inventory. No native IPC,
// network, input events, desktop capture, or profile. Requires playwright-core.
const fs = require("node:fs");
const assert = require("node:assert/strict");
const {chromium} = require("playwright-core");
const read = file => fs.readFileSync(file, "utf8");
const output = "target/validation-v1";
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
      S = normalize({theme:"dark", version:1, scene:{colors:{
        board:"#FF783B", ring:"#F6C453", logo:"#F6C453", keyboard:"#65C8F6", mouse:"#65C8F6", dock:"#65C8F6"
      }}});
      ready = lightAccess = true;
      sample = {cpu_temp:45, gpu_temp:52, liquid_temp:31, pump_rpm:1985};
      drawMeters();
      render();
      document.documentElement.style.setProperty("print-color-adjust", "exact");
      document.documentElement.style.setProperty("-webkit-print-color-adjust", "exact");
    });
    fs.mkdirSync(output, {recursive:true});
    const overflow = [];
    for (const [width,height] of [[1360,856],[1080,680],[920,640],[800,580]]) {
      await page.setViewportSize({width,height});
      for (const theme of ["dark","light"]) {
        const failures = await page.evaluate(async light => {
          document.documentElement.classList.toggle("light", light);
          await document.fonts.ready;
          return [...document.querySelectorAll("#head,#main,.home,.plot,.plotbar,.zone-row,.inspector,#meters")]
            .filter(el => el.scrollWidth > el.clientWidth + 1)
            .map(el => [el.id || el.className, el.scrollWidth - el.clientWidth]);
        }, theme === "light");
        if (failures.length) overflow.push({width, theme, failures});
        if (width === 1360 || width === 800) {
          await page.pdf({path:output + "/home-" + width + "-" + theme + ".pdf",
            width:width+"px",height:height+"px",printBackground:true});
        }
      }
    }
    assert.deepEqual(errors, []);
    assert.deepEqual(overflow, []);
    console.log("8 layouts verified, 4 offscreen prints");
  } finally { await browser.close(); }
})().catch(err => {console.error(err); process.exitCode = 1;});
