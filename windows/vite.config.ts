import { defineConfig, type Plugin } from "vite";
import { existsSync, mkdirSync, readdirSync, readFileSync, copyFileSync, createReadStream } from "node:fs";
import { resolve, join, extname } from "node:path";

// ───────────────────────────────────────────────────────────────────────────────
// THE one and only place the sound folder is declared: the 22 WAVs in
// windows/assets/sounds/.
export const SOUNDS_DIR = resolve(__dirname, "assets/sounds");
// ───────────────────────────────────────────────────────────────────────────────

/**
 * Serves SOUNDS_DIR at /sounds/*.wav in dev, and copies it into dist/sounds on build.
 * The WAVs ship inside the installer from there.
 */
function sharedSounds(): Plugin {
  const prefix = "/sounds/";
  return {
    name: "lumo-shared-sounds",
    configureServer(server) {
      server.middlewares.use((req, res, next) => {
        if (!req.url?.startsWith(prefix)) return next();
        const name = decodeURIComponent(req.url.slice(prefix.length).split("?")[0]);
        if (name.includes("/") || name.includes("\\") || extname(name) !== ".wav") return next();
        const file = join(SOUNDS_DIR, name);
        if (!existsSync(file)) return next();
        res.setHeader("Content-Type", "audio/wav");
        createReadStream(file).pipe(res);
      });
    },
    closeBundle() {
      const out = resolve(__dirname, "dist/sounds");
      if (!existsSync(SOUNDS_DIR)) {
        this.warn(`sounds not found at ${SOUNDS_DIR} — the build will ship without audio`);
        return;
      }
      mkdirSync(out, { recursive: true });
      for (const f of readdirSync(SOUNDS_DIR)) {
        if (extname(f) === ".wav") copyFileSync(join(SOUNDS_DIR, f), join(out, f));
      }
    },
  };
}

/** The repository's CHANGELOG.md, the one every release adds its section to. */
export const CHANGELOG_FILE = resolve(__dirname, "../CHANGELOG.md");

/**
 * `virtual:lumo-changelog`: CHANGELOG.md as a string, built into the app so
 * Settings → Updates shows it with no network (src/settings/changelog.ts).
 */
function changelog(): Plugin {
  const id = "virtual:lumo-changelog";
  const resolved = `\0${id}`;
  return {
    name: "lumo-changelog",
    resolveId(source) {
      return source === id ? resolved : null;
    },
    load(source) {
      if (source !== resolved) return null;
      if (!existsSync(CHANGELOG_FILE)) {
        this.warn(`changelog not found at ${CHANGELOG_FILE} — Settings will show none`);
        return "export default \"\";";
      }
      this.addWatchFile(CHANGELOG_FILE);
      return `export default ${JSON.stringify(readFileSync(CHANGELOG_FILE, "utf8"))};`;
    },
  };
}

export default defineConfig({
  plugins: [sharedSounds(), changelog()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: "127.0.0.1",
    // Cargo writes and locks files under target/ while Vite starts; watching them
    // crashes Vite on Windows with EBUSY. Tauri watches src-tauri/ itself.
    watch: { ignored: ["**/target/**", "**/src-tauri/**"] },
  },
  envPrefix: ["VITE_", "TAURI_ENV_"],
  build: {
    // safari16.4: Lumo's page on other devices (remote.html), its notifications need no older one.
    target: ["chrome110", "safari16.4"],
    minify: "esbuild",
    sourcemap: false,
    emptyOutDir: true,
    rollupOptions: {
      input: {
        island: resolve(__dirname, "index.html"),
        settings: resolve(__dirname, "settings.html"),
        computer: resolve(__dirname, "computer.html"),
        remote: resolve(__dirname, "remote.html"),
      },
    },
  },
});
