import { readFileSync } from "node:fs";
import { defineConfig, type Plugin } from "vite";
import react from "@vitejs/plugin-react";

/**
 * Serves index.html with src/mobile/main.tsx as its entry script during Android
 * builds, so desktop views, secondary windows, and the mock backend are never
 * bundled into the Android APK.
 */
function androidMobileEntry(): Plugin {
  return {
      name: "rism-android-mobile-entry",
    enforce: "pre",
    load(id) {
      if (id.endsWith("/index.html") || id === "index.html") {
        const html = readFileSync(id, "utf8");
        return html.replace('src="/src/main.tsx"', 'src="/src/mobile/main.tsx"');
      }
      return null;
    },
  };
}

export default defineConfig({
  plugins: [androidMobileEntry(), react()],
  clearScreen: false,
  build: {
    target: "es2022",
    outDir: "dist-android",
    emptyOutDir: true,
    sourcemap: false,
  },
});
