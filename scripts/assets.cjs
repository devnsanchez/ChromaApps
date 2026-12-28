const sharp = require("sharp"),
  fs = require("fs"),
  lucide = require("lucide");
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
fs.writeFileSync("ui/icons.js", "const paths=" + JSON.stringify(paths) + ";");
fs.copyFileSync(require.resolve("lucide").split("dist")[0] + "LICENSE", "docs/LICENSE-Lucide.txt");
(async () => {
  let raw = fs.readFileSync("assets/brand.svg"),
    sizes = [16, 24, 32, 48, 64, 128, 256],
    header = Buffer.alloc(6 + 16 * sizes.length),
    bufs = [],
    pos = header.length;
  header.writeUInt16LE(1, 2);
  header.writeUInt16LE(sizes.length, 4);
  for (const [i, s] of sizes.entries()) {
    let im = sharp(raw, { density: 400 }).resize(s, s).ensureAlpha(),
      png = await im.png().toBuffer(),
      j = 6 + 16 * i;
    if (s === 64) fs.writeFileSync("assets/icon.rgba", await im.raw().toBuffer());
    header[j] = header[j + 1] = s % 256;
    header.writeUInt16LE(1, j + 4);
    header.writeUInt16LE(32, j + 6);
    header.writeUInt32LE(png.length, j + 8);
    header.writeUInt32LE(pos, j + 12);
    pos += png.length;
    bufs.push(png);
  }
  fs.writeFileSync("assets/Chroma.ico", Buffer.concat([header, ...bufs]));
})();
