import { defineConfig } from "vite";
import solid from "@solidjs/vite-plugin";
import { kiesel } from "@kiesel-ui/kiesel/vite";

export default defineConfig({
  server: {
    host: "0.0.0.0",
  },
  plugins: [solid(), kiesel()],
  build: {
    target: "esnext",
  },
});
