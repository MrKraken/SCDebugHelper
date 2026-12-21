import React from "react";
import ReactDOM from "react-dom/client";
import { getCurrentWindow } from "@tauri-apps/api/window";
import App from "./App";
import MicroView from "./views/MicroView";
import "./globals.css";

const isMicro = getCurrentWindow().label === "micro";
if (isMicro) document.documentElement.classList.add("micro");

ReactDOM.createRoot(document.getElementById("root")!).render(
    <React.StrictMode>{isMicro ? <MicroView /> : <App />}</React.StrictMode>,
);
