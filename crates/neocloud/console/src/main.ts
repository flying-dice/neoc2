import { mount } from "svelte";
import "./app.css";
import "./lib/data/settings.svelte"; // applies the saved theme before the first render
import { writeStorage } from "./lib/data/storage";
import App from "./App.svelte";

// The console before this one kept the token in the browser. This one never does.
writeStorage("neocloud:token", "");

export default mount(App, { target: document.getElementById("app")! });
