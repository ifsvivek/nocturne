import adapter from "@sveltejs/adapter-static";
import { sveltekit } from "@sveltejs/kit/vite";
import tailwindcss from "@tailwindcss/vite";
import { defineConfig } from "vite";

const out = process.env.SITE_OUT || "build";

export default defineConfig({
  plugins: [
    tailwindcss(),
    sveltekit({
      // Every page is prerendered with csr=false: no framework JavaScript ships. The one script is static/look.js (mode, accent, glass).
      adapter: adapter({ pages: out, assets: out, strict: true }),
      paths: { relative: false },
    }),
  ],
  // cssTarget: browsers that know light-dark(), so it is not lowered to variables on :root and a dark section inside a light page works.
  build: { assetsInlineLimit: 0, cssTarget: ["chrome123", "firefox120", "safari17.5"] },
});
