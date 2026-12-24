import { PANELS, type PanelId } from "./perspectives";

/**
 * Which panel the keyboard is talking to. Exactly one, and only ever a visible one:
 * cycling onto a hidden panel would look like the key did nothing (issue 15).
 */

/** The next visible panel after `from`, wrapping round. `from` itself if it is alone. */
export function step(
  from: PanelId,
  visible: (panel: PanelId) => boolean,
  delta: 1 | -1,
): PanelId {
  const shown = PANELS.filter(visible);
  if (shown.length === 0) return from;

  const at = shown.indexOf(from);
  if (at === -1) return shown[0] as PanelId;

  const next = (at + delta + shown.length) % shown.length;
  return shown[next] as PanelId;
}

/** Where focus lands when the current panel disappears, or nothing has it yet. */
export function settle(current: PanelId, visible: (panel: PanelId) => boolean): PanelId {
  if (visible(current)) return current;
  return PANELS.find(visible) ?? current;
}

/** The panel an element is in; a dialog opened from one is not part of it. */
export function panelOf(target: EventTarget | null): PanelId | null {
  const near = (target as Partial<Element> | null)?.closest?.("[data-panel], [role=dialog], dialog") as HTMLElement | null | undefined;
  const name = near?.dataset.panel;
  return PANELS.find((panel) => panel === name) ?? null;
}

/** What takes the keys of a panel, best first: a list that keeps the focus itself, the
    selected row, the first row Tab reaches, any row, the text field. A toolbar button of the
    panel comes last. Rows of Files are buttons, the others carry a `tabindex`. */
const TAKES_KEYS = [
  '.key-list[tabindex="0"]',
  '.key-list :is([aria-selected="true"], .selected):is(button, [tabindex])',
  '.key-list :is(button.row, [tabindex="0"])',
  '.key-list [tabindex]',
  'textarea:not(:disabled), [contenteditable="true"]',
  '.panel-body :is(button, input, select):not(:disabled), .panel-body [tabindex="0"]',
];

/** Moves the keyboard into a panel. One with nothing to focus takes it itself, so the arrows
    no longer drive the list left behind and Tab goes on from here. */
export function focusPanel(region: HTMLElement) {
  for (const selector of TAKES_KEYS) {
    const found = [...region.querySelectorAll<HTMLElement>(selector)].find((element) => element.checkVisibility());
    if (found) {
      found.focus();
      return;
    }
  }
  region.tabIndex = -1;
  region.focus();
}
