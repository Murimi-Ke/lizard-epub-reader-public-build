import { defineConfig } from "vite";
import { cpSync, createReadStream, existsSync, statSync } from "node:fs";
import { extname, join, normalize } from "node:path";
import { fileURLToPath } from "node:url";

// pdf.js needs its font, character-map, colour-profile and decoder data at runtime. Ship them
// with the app (offline) under /pdfjs/: served in dev, copied into the build.
const PDFJS_DIRS = ["cmaps", "standard_fonts", "wasm", "iccs"];
// fileURLToPath, not URL.pathname: on Windows .pathname gives "/D:/…", which isn't a valid path
const PDFJS_ROOT = fileURLToPath(new URL("./node_modules/pdfjs-dist/", import.meta.url));
function pdfjsAssets() {
  return {
    name: "lizard-pdfjs-assets",
    configureServer(server) {
      server.middlewares.use("/pdfjs", (req, res, next) => {
        const rel = normalize(decodeURIComponent((req.url || "").split("?")[0])).replace(/^([/\\]|\.\.)+/, "");
        const dir = rel.split(/[/\\]/)[0];
        const file = join(PDFJS_ROOT, rel);
        if (!PDFJS_DIRS.includes(dir) || !file.startsWith(PDFJS_ROOT) || !existsSync(file) || !statSync(file).isFile()) return next();
        if (extname(file) === ".wasm") res.setHeader("Content-Type", "application/wasm");
        createReadStream(file).pipe(res);
      });
    },
    writeBundle(options) {
      for (const dir of PDFJS_DIRS) {
        cpSync(join(PDFJS_ROOT, dir), join(options.dir, "pdfjs", dir), { recursive: true });
      }
    },
  };
}

const host = process.env.TAURI_DEV_HOST;

export default defineConfig({
  plugins: [pdfjsAssets()],
  // Keep root pointed to src since index.html lives in src/
  root: "src",
  publicDir: "assets",

  clearScreen: false,

  server: {
    port: 5173,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 5173,
        }
      : undefined,
    watch: {
      ignored: ["**/src-tauri/**"],
    },
  },

  build: {
    outDir: "../dist",
    emptyOutDir: true,
    target: process.env.TAURI_ENV_PLATFORM === "windows" ? "chrome105" : "safari13",
    minify: !process.env.TAURI_ENV_DEBUG ? "esbuild" : false,
    sourcemap: !!process.env.TAURI_ENV_DEBUG,
  },
});