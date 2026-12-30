// Optional export. Lucide 1.10.0 preserves the checked-in controls and licence.
// npm install --prefix target/icon-tools --no-save --no-package-lock --ignore-scripts @resvg/resvg-js@2.6.2 lucide@1.10.0
// node scripts/assets.cjs
const fs = require("node:fs");
const { join, dirname } = require("node:path");
const { createRequire } = require("node:module");
const root = join(__dirname, "..");
const tools = createRequire(join(root, "target/icon-tools/package.json"));
const { Resvg } = tools("@resvg/resvg-js");
const lucide = tools("lucide");
const keys =
  "LayoutDashboard Lightbulb Fan Monitor PanelsTopLeft Activity Settings SlidersHorizontal ScanLine SquareMousePointer Mouse Keyboard Dock PcCase Cpu MemoryStick Heater Waves Plug Zap CircleHelp ChevronDown ChevronRight ChevronLeft RefreshCw Sun Moon Power PowerOff Palette List Box Crosshair CircleCheck CircleAlert CircleDot Lock LockOpen Link Link2 Unlink Eye Play Pause Save Plus Check X Undo2 RotateCcw Trash2 Copy Import Download Upload Pencil ArrowLeft ArrowRight ScreenShare Maximize2 Minimize2 MonitorCog ChartNoAxesCombined Gauge Thermometer Droplets Wind Settings2 Layers LampDesk Star Clock3 Info Minus Grip Move Ellipsis MoreHorizontal Filter Camera Battery Headphones HardDrive Microchip CirclePower MonitorSpeaker FolderOpen ClipboardList SquareArrowOutUpRight Sparkles Wand2 TriangleAlert MonitorDot AudioLines Timer Bolt Bell HeartPulse Shapes GalleryHorizontalEnd PanelRight LayoutGrid BrainCircuit MonitorPlay AppWindow Cross Magnet MousePointer2".split(
    " ",
  );
const paths = {};
for (const key of keys)
  if (lucide[key])
    paths[key] = lucide[key]
      .map(
        ([tag, attr]) =>
          "<" +
          tag +
          " " +
          Object.entries(attr)
            .map(([k, v]) => k + '="' + v + '"')
            .join(" ") +
          "/>",
      )
      .join("");
fs.writeFileSync(join(root, "ui/icons.js"), "const paths=" + JSON.stringify(paths) + ";");
fs.copyFileSync(
  join(dirname(tools.resolve("lucide/package.json")), "LICENSE"),
  join(root, "docs/LICENSE-Lucide.txt"),
);

const source = fs.readFileSync(join(root, "assets/brand.svg"));
const sizes = [16, 24, 32, 48, 64, 128, 256];
const header = Buffer.alloc(6 + 16 * sizes.length);
header.writeUInt16LE(1, 2);
header.writeUInt16LE(sizes.length, 4);
let offset = header.length;
const frames = sizes.map((size, index) => {
  const img = new Resvg(source, {
    fitTo: { mode: "width", value: size },
    font: { loadSystemFonts: false },
  }).render();
  if (size === 64) fs.writeFileSync(join(root, "assets/icon.rgba"), img.pixels);
  const png = img.asPng();
  const entry = 6 + 16 * index;
  header[entry] = header[entry + 1] = size % 256;
  header.writeUInt16LE(1, entry + 4);
  header.writeUInt16LE(32, entry + 6);
  header.writeUInt32LE(png.length, entry + 8);
  header.writeUInt32LE(offset, entry + 12);
  offset += png.length;
  return png;
});
fs.writeFileSync(join(root, "assets/Chroma.ico"), Buffer.concat([header, ...frames]));
