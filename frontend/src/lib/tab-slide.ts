import type { TransitionConfig } from "svelte/transition";
import { cubicOut } from "svelte/easing";

export const TAB_SLIDE_MS = 140;

export function tabSlide(width: number, still: boolean) {
  return {
    duration: still ? 0 : TAB_SLIDE_MS,
    easing: cubicOut,
    css: (t: number) => `width: ${width * t}px; opacity: ${t};`,
  } satisfies TransitionConfig;
}

export function reducedMotion(): boolean {
  return matchMedia("(prefers-reduced-motion: reduce)").matches;
}

/** A repository tab opening or, run backwards, closing. */
export function slideTab(node: HTMLElement): TransitionConfig {
  return tabSlide(node.offsetWidth, reducedMotion());
}
