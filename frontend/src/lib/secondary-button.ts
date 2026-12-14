let held: number | null = null;
let waiting: (() => void)[] = [];

function release() {
  held = null;
  const settled = waiting;
  waiting = [];
  for (const settle of settled) settle();
}

if (typeof window !== "undefined") {
  window.addEventListener("pointerdown", (event) => {
    if (event.button === 2) held = event.pointerId;
  }, true);
  window.addEventListener("pointerup", (event) => event.button === 2 && release(), true);
  window.addEventListener("pointercancel", (event) => event.pointerId === held && release(), true);
  window.addEventListener("blur", release);
}

export function secondaryReleased(): Promise<void> {
  return held !== null ? new Promise((settle) => waiting.push(settle)) : Promise.resolve();
}
