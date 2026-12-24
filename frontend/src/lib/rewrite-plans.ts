import type { TodoEntry } from "./ipc";

export const ROOT_BASE = "--root";

export function baseBefore(oid: string, parents: readonly string[]): string {
  return parents.length === 0 ? ROOT_BASE : `${oid}^`;
}

function retarget(
  plan: readonly TodoEntry[],
  oid: string,
  change: Partial<TodoEntry>,
): TodoEntry[] | null {
  if (!plan.some((entry) => entry.oid === oid)) return null;
  return plan.map((entry) => (entry.oid === oid ? { ...entry, ...change } : entry));
}

/** Modify: the rebase stops at the commit, so it can be amended, then continued. */
export function modifyPlan(plan: readonly TodoEntry[], oid: string): TodoEntry[] | null {
  return retarget(plan, oid, { action: "edit" });
}

/** The whole new message: the line break says so, or the backend would keep the old body. */
export function rewordPlan(
  plan: readonly TodoEntry[],
  oid: string,
  message: string,
): TodoEntry[] | null {
  const whole = message.includes("\n") ? message : `${message}\n`;
  return retarget(plan, oid, { action: "reword", message: whole });
}

/** Squash into the parent, which has to open the plan. No message: Git joins both. */
export function squashPlan(plan: readonly TodoEntry[], oid: string): TodoEntry[] | null {
  const at = plan.findIndex((entry) => entry.oid === oid);
  if (at < 1) return null;
  return retarget(plan, oid, { action: "squash", message: null });
}

export function authorProblem(name: string, email: string): string | null {
  if (name.trim() === "") return "Enter a name.";
  if (email.trim() === "") return "Enter an email.";
  if (/[<>\r\n]/.test(name) || /[<>\r\n]/.test(email)) return "Angle brackets are not allowed.";
  return null;
}

export function fullMessage(details: { summary: string; body: string }): string {
  return details.body === "" ? details.summary : `${details.summary}\n\n${details.body}`;
}

export async function selectedMessages(
  ids: readonly string[],
  batch: (oids: string[]) => Promise<string[] | null>,
  legacy: (oid: string) => Promise<{ summary: string; body: string }>,
): Promise<string> {
  const messages: string[] = [];
  while (messages.length < ids.length) {
    const next = ids.slice(messages.length, messages.length + 100);
    const group = await batch(next);
    if (group === null) {
      for (const oid of next) messages.push(fullMessage(await legacy(oid)));
    } else if (group.length === 0) {
      messages.push(fullMessage(await legacy(next[0]!)));
    } else {
      if (group.length > next.length) throw new Error("Invalid commit message batch.");
      messages.push(...group);
    }
  }
  return messages.join("\n\n");
}
