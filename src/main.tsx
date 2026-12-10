import "./devmock";
import { getCurrentWindow } from "@tauri-apps/api/window";
import React from "react";
import ReactDOM from "react-dom/client";
import Manager from "./Manager";
import Popup from "./Popup";
import "./styles.css";

// One bundle, two windows: the tray popup and the on-demand manager window.
const label = getCurrentWindow().label;

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>{label === "popup" ? <Popup /> : <Manager />}</React.StrictMode>,
);
