<script lang="ts">
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import TooltipLayer from "$components/common/TooltipLayer.svelte";
  import Notifications from "$components/layout/Notifications.svelte";
  import { installChildWindow } from "$lib/child-window";
  import type { EditSurface } from "$lib/mac-edit-context";
  import { followSettings } from "$lib/settings-sync";
  import { settings } from "$stores/settings.svelte";

  /** What every child window has: the closing keys and no browser menu (R-127), the
      settings as Preferences changes them (F-335), tooltips, and the notification queue. */
  interface Props {
    /** The page's and the native title bar's; absent, the window keeps the one it opened with. */
    title?: string;
    surface?: EditSurface;
    /** Off in the Errors window, which is itself where errors are read. */
    notifications?: boolean;
    /** The settings were read, on opening or after a change in another window. */
    onsettings?: () => void;
  }

  let { title, surface = null, notifications = true, onsettings }: Props = $props();

  $effect(() => installChildWindow(window, surface));
  $effect(() => {
    void settings.ready().then(() => onsettings?.());
    return followSettings(() => void settings.reload().then(() => onsettings?.()));
  });
  $effect(() => {
    if (title === undefined) return;
    document.title = title;
    void getCurrentWindow().setTitle(title).catch(() => {});
  });
</script>

<TooltipLayer />
{#if notifications}<Notifications />{/if}
