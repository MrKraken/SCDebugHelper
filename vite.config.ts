import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";

const host = process.env.TAURI_DEV_HOST;

export default defineConfig({
    plugins: [react(), tailwindcss()],
    clearScreen: false,
    server: {
        host: host || false,
        port: 5180,
        strictPort: true,
        hmr: host ? { protocol: "ws", host, port: 5180 } : undefined,
    },
    build: {
        target: ["es2021", "chrome100", "safari13"],
        minify: !process.env.TAURI_DEBUG,
        sourcemap: !!process.env.TAURI_DEBUG,
    },
});
