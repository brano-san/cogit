/** Whether a click on a field that copies itself was meant for it: not for a link inside, and
    not the end of a drag that selected part of its text. */
export function meantToCopy(target: EventTarget | null, selected: string): boolean {
  if (selected !== "") return false;
  return !(target as Element | null)?.closest?.("a, button");
}
