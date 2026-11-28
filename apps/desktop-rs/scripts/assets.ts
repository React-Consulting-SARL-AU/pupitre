// Writes the SVGs the Rust app draws: Lucide icons from the lucide-react the Electron app renders, and the brand mark.
// bun apps/desktop-rs/scripts/assets.ts <path to node_modules/lucide-react>
import { copyFileSync, mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { MARK } from "../../../packages/design/src/brand/index.ts";

const ICONS = [
  "arrow-down",
  "check",
  "chevron-right",
  "chevrons-up-down",
  "circle-check",
  "copy",
  "download",
  "eraser",
  "external-link",
  "git-branch",
  "info",
  "layout-grid",
  "lock",
  "lock-open",
  "octagon-alert",
  "package",
  "play",
  "refresh-cw",
  "rotate-ccw",
  "rotate-cw",
  "scroll-text",
  "settings",
  "square",
  "square-terminal",
  "triangle-alert",
  "x",
];

const STROKE_WIDTH = 1.5;

type IconNode = [string, Record<string, string>][];

function attributes(values: Record<string, string>): string {
  return Object.entries(values)
    .filter(([name]) => name !== "key")
    .map(([name, value]) => `${name}="${value}"`)
    .join(" ");
}

const lucide = process.argv[2];

if (!lucide) {
  throw new Error("usage: bun scripts/assets.ts <path to lucide-react>");
}

const assets = join(import.meta.dir, "../crates/ui/assets");
const icons = join(assets, "icons");
const brand = join(assets, "brand");

mkdirSync(icons, { recursive: true });
mkdirSync(brand, { recursive: true });
copyFileSync(join(lucide, "LICENSE"), join(icons, "LICENSE"));

for (const name of ICONS) {
  const module = (await import(
    join(lucide, "dist/esm/icons", `${name}.mjs`)
  )) as { __iconNode: IconNode };
  const children = module.__iconNode
    .map(([tag, values]) => `<${tag} ${attributes(values)}/>`)
    .join("");

  writeFileSync(
    join(icons, `${name}.svg`),
    `<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#000" stroke-width="${STROKE_WIDTH}" stroke-linecap="round" stroke-linejoin="round">${children}</svg>\n`
  );
}

// Two layers, because the app tints each one with its own token: the square in `inverse`, the glyph in `inverse-ink`.
const frame = `xmlns="http://www.w3.org/2000/svg" width="${MARK.grid}" height="${MARK.grid}" viewBox="0 0 ${MARK.grid} ${MARK.grid}"`;

writeFileSync(
  join(brand, "square.svg"),
  `<svg ${frame}><rect width="${MARK.grid}" height="${MARK.grid}" rx="${MARK.radius}" ry="${MARK.radius}" fill="#000"/></svg>\n`
);
writeFileSync(
  join(brand, "glyph.svg"),
  `<svg ${frame} fill="none" stroke="#000" stroke-width="${MARK.stroke}" stroke-linecap="round" stroke-linejoin="round"><path d="${MARK.chevron}"/><path d="${MARK.underscore}"/></svg>\n`
);
