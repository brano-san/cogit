import { mount, type Component } from "svelte";
import "./app.css";
import { bootTheme } from "$stores/theme.svelte";

// At import, before any window mounts: the tokens are in place for its first frame.
bootTheme();

export function mountPage(page: Component): void {
  const target = document.getElementById("app");
  if (!target) throw new Error(`mount target #app is missing from ${location.pathname}`);
  mount(page, { target });
}
