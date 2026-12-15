import type { Branch, RepoSummary, Tag } from "./ipc";

type GraphRefs = Pick<RepoSummary, "head" | "branches" | "tags" | "state">;

export function sameGraphRefs(before: GraphRefs, now: GraphRefs): boolean {
  return sameData(before.head, now.head) && sameData(before.branches, now.branches)
    && sameData(before.tags, now.tags) && sameData(before.state, now.state);
}

export function keepRows<T>(before: T[], next: T[], equal: (a: T, b: T) => boolean): T[] {
  if (before === next || before.length !== next.length) return next;
  for (let i = 0; i < next.length; i++) {
    if (!equal(before[i]!, next[i]!)) return next;
  }
  return before;
}

export function keepTags(before: Tag[], next: Tag[]): Tag[] {
  return keepRows(before, next, (a, b) => a.oid === b.oid && a.name === b.name && a.fullName === b.fullName
    && a.isAnnotated === b.isAnnotated && a.pointsToCommit === b.pointsToCommit && a.group === b.group);
}

export function keepBranches(before: Branch[], next: Branch[]): Branch[] {
  return keepRows(before, next, (a, b) => a.oid === b.oid && a.name === b.name && a.fullName === b.fullName
    && a.kind === b.kind && a.isHead === b.isHead && a.upstream === b.upstream
    && a.ahead === b.ahead && a.behind === b.behind && a.pushRemote === b.pushRemote
    && a.pushTarget === b.pushTarget && a.pushAhead === b.pushAhead && a.pushBehind === b.pushBehind);
}

export function sameData(a: unknown, b: unknown): boolean {
  if (a === b) return true;
  if (typeof a !== "object" || typeof b !== "object" || a === null || b === null) return false;
  if (Array.isArray(a)) {
    if (!Array.isArray(b) || a.length !== b.length) return false;
    for (let index = 0; index < a.length; index += 1) {
      if (!sameData(a[index], b[index])) return false;
    }
    return true;
  }
  if (Array.isArray(b) || !plain(a) || !plain(b)) return false;
  const left = a as Record<string, unknown>;
  const right = b as Record<string, unknown>;
  let keys = 0;
  for (const key in left) {
    if (!Object.hasOwn(left, key)) continue;
    keys += 1;
    if (!Object.hasOwn(right, key) || !sameData(left[key], right[key])) return false;
  }
  for (const key in right) {
    if (Object.hasOwn(right, key)) keys -= 1;
  }
  return keys === 0;
}

export function keptIfSame<T>(before: T, next: T): T {
  return sameData(before, next) ? before : next;
}

export function keptIfSameFields<T extends object>(before: T | null, next: T): T {
  if (before === null) return next;
  const left = before as Record<string, unknown>;
  const right = next as Record<string, unknown>;
  const keys = Object.keys(right);
  if (keys.length !== Object.keys(left).length) return next;
  for (const key of keys) {
    if (!Object.hasOwn(left, key)) return next;
    if (left[key] !== right[key] && !sameData(left[key], right[key])) return next;
  }
  return before;
}

function plain(value: object): boolean {
  const prototype: unknown = Object.getPrototypeOf(value);
  return prototype === Object.prototype || prototype === null;
}
