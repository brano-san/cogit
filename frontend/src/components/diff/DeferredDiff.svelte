<script module lang="ts">
  import type { ComponentProps } from "svelte";

  type View = typeof import("./DiffView.svelte").default;
  let view: View | Promise<View> | undefined;
  let failedStyle: HTMLLinkElement | undefined;

  async function loadView() {
    const previous = failedStyle;
    if (previous) {
      const link = previous.cloneNode() as HTMLLinkElement;
      await new Promise<void>((resolve, reject) => {
        link.onload = () => resolve();
        link.onerror = () => reject(new Error(`Could not load stylesheet ${link.href}`));
        previous.replaceWith(link);
      });
      failedStyle = undefined;
    }
    const module = await import("./DiffView.svelte");
    return view = module.default;
  }

  export function requestDiffView(): View | Promise<View> {
    return view ??= loadView().catch(error => {
      view = undefined;
      failedStyle = Array.from(document.querySelectorAll<HTMLLinkElement>('link[rel="stylesheet"]'))
        .find(link => String(error).endsWith(link.href));
      throw error;
    });
  }
</script>

<script lang="ts">
  import Button from "$components/common/Button.svelte";

  let props: ComponentProps<View> = $props();
  let requested = $derived.by(() => {
    void props.path;
    return requestDiffView();
  });
</script>

{#await requested then DiffView}
  <DiffView {...props} />
{:catch error}
  <p role="alert">{String(error)} <Button onclick={() => requested = requestDiffView()}>Retry</Button></p>
{/await}
