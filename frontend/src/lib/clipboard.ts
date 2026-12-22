import { errors } from "$stores/errors.svelte";

/** Puts `text` on the clipboard, or says why not: another program may be holding it, and
    what the user pastes then is the old content. */
export async function copyText(text: string, failure = "Could not copy"): Promise<void> {
  if (text === "") return;
  try {
    const { writeText } = await import("@tauri-apps/plugin-clipboard-manager");
    await writeText(text);
  } catch (err) {
    errors.report(err, failure);
  }
}
