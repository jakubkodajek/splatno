import { mount } from "svelte";
import App from "./App.svelte";
import "./styles/tokens.css";
import "./styles/base.css";
import { theme } from "./lib/theme.svelte";

theme.init();

const target = document.getElementById("app");
if (!target) throw new Error("missing #app element");

export default mount(App, { target });
