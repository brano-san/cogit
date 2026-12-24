import { describe, expect, it } from "vitest";
import type { TodoEntry } from "./ipc";
import {
  ROOT_BASE,
  authorProblem,
  baseBefore,
  fullMessage,
  selectedMessages,
  modifyPlan,
  rewordPlan,
  squashPlan,
} from "./rewrite-plans";

const plan: TodoEntry[] = [
  { oid: "a", action: "pick", message: "first" },
  { oid: "b", action: "pick", message: "second" },
  { oid: "c", action: "pick", message: "third" },
];

describe("baseBefore", () => {
  it("starts at the parent, or at the root for the first commit", () => {
    expect(baseBefore("b", ["a"])).toBe("b^");
    expect(baseBefore("a", [])).toBe(ROOT_BASE);
  });
});

describe("modifyPlan", () => {
  it("stops at the commit and picks the rest", () => {
    expect(modifyPlan(plan, "b")?.map((entry) => entry.action)).toEqual(["pick", "edit", "pick"]);
  });

  it("refuses a commit the plan does not hold", () => {
    expect(modifyPlan(plan, "z")).toBeNull();
  });
});

describe("rewordPlan", () => {
  it("rewords only that commit, with the whole new message", () => {
    const next = rewordPlan(plan, "c", "Third\n\nbody");
    expect(next?.[2]).toEqual({ oid: "c", action: "reword", message: "Third\n\nbody" });
    expect(next?.[0]).toEqual(plan[0]);
  });

  it("marks a message of one line as whole, so the old body goes", () => {
    expect(rewordPlan(plan, "c", "third")?.[2]?.message).toBe("third\n");
  });
});

describe("squashPlan", () => {
  it("squashes the commit into the one before it and lets Git join the messages", () => {
    const next = squashPlan(plan, "b");
    expect(next?.map((entry) => entry.action)).toEqual(["pick", "squash", "pick"]);
    expect(next?.[1]?.message).toBeNull();
  });

  it("cannot squash the first entry, which has nothing before it in the plan", () => {
    expect(squashPlan(plan, "a")).toBeNull();
  });
});

describe("authorProblem", () => {
  it("needs a name and an email without angle brackets", () => {
    expect(authorProblem(" ", "a@b")).toMatch(/name/);
    expect(authorProblem("A", "")).toMatch(/email/);
    expect(authorProblem("A <x>", "a@b")).toMatch(/Angle/);
    expect(authorProblem("A", "a@b")).toBeNull();
  });
});

describe("fullMessage", () => {
  it("joins the subject and the body with a blank line", () => {
    expect(fullMessage({ summary: "Subject", body: "Body" })).toBe("Subject\n\nBody");
    expect(fullMessage({ summary: "Subject", body: "" })).toBe("Subject");
  });
});

it("bounds message requests and keeps clipboard order", async () => {
  const ids = Array.from({ length: 1000 }, (_, i) => String(i));
  let active = 0;
  let peak = 0;
  const details = async (summary: string) => {
    peak = Math.max(peak, ++active);
    await Promise.resolve();
    active--;
    return { summary, body: "" };
  };
  const messages = await selectedMessages(ids, async () => null, details);
  expect(messages).toBe(ids.join("\n\n"));
  expect(peak).toBe(1);
  let calls = 0;
  expect(await selectedMessages(ids, async (group) => {
    calls++;
    expect(group.length).toBeLessThanOrEqual(100);
    return group.slice(0, 50);
  }, details)).toBe(messages);
  expect(calls).toBe(20);
});

it("resumes projections after one oversized message", async () => {
  const ids = Array.from({ length: 100 }, (_, i) => String(i));
  const large = "x".repeat(1024 * 1024 + 1);
  const reads: string[] = [];
  const text = await selectedMessages(ids, async (group) => group[0] === "0" ? [] : group, async (id) => {
    reads.push(id);
    return { summary: large, body: "" };
  });
  expect(reads).toEqual(["0"]);
  expect(text).toBe([large, ...ids.slice(1)].join("\n\n"));
});
