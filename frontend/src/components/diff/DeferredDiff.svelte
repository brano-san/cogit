<script module lang="ts">
  import type { ComponentProps } from "svelte";

  type View = typeof import("./DiffView.svelte").default;
  let view: View | Promise<View> | undefined;

  export function requestDiffView() {
    return view ??= import("./DiffView.svelte").then(
      module => view = module.default,
      error => {
        view = undefined;
        throw error;
      },
    );
  }
</script>

<script lang="ts">
  let props: ComponentProps<View> = $props();
  const requested = requestDiffView();
</script>

{#await requested then DiffView}
  <DiffView {...props} />
{:catch error}
  <p role="alert">{String(error)}</p>
{/await}
