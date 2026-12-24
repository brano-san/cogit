import { describe, expect, it } from "vitest";
import { displayDate } from "./format";
import {
  authorShown,
  avatarShown,
  GRAPH_COLUMNS,
  graphTime,
  rightCells,
  timeWidth,
} from "./graph-row";
import { measuredTimeWidth, timeSamples } from "./graph-row";

describe("the right columns", () => {
  it("are in the order they always were until Preferences say otherwise", () => {
    expect(GRAPH_COLUMNS).toEqual(["author", "avatar", "time", "hash"]);
    expect(rightCells(GRAPH_COLUMNS, true)).toEqual(["author", "avatar", "time", "overlap", "hash"]);
  });

  it("keep the overlap cell when the time is hidden", () => {
    expect(rightCells(["hash", "author"], true)).toEqual(["overlap", "hash", "author"]);
  });

  it("make room for a longer time format", () => {
    expect(timeWidth("date")).toBeLessThan(timeWidth("dateTime"));
  });
});

describe("graphTime", () => {
  const noon = Date.UTC(2026, 8, 24, 12, 5) / 1000;
  const now = noon + 3 * 86_400;

  it("writes the formats the graph offers", () => {
    expect(graphTime(noon, 0, now, "relative")).toBe("3 days ago");
    expect(graphTime(noon, 0, now, "date")).toBe("Thursday");
    expect(graphTime(noon, 180, now, "dateTime")).toBe("Thursday 15:05");
  });

  it("writes for date what the list always showed", () => {
    expect(graphTime(noon, 0, now, "date")).toBe(displayDate(noon, 0, now, "smart"));
  });
});

describe("avatarShown", () => {
  const authors = ["a@x", "a@x", "B@x", "b@x", "a@x"];
  const shown = (changedOnly: boolean) =>
    authors.map((email, row) => avatarShown(changedOnly, email, authors[row - 1]));

  it("keeps only the topmost face of a run by one author", () => {
    expect(shown(true)).toEqual([true, false, true, false, true]);
  });

  it("shows every face while off", () => {
    expect(shown(false)).toEqual([true, true, true, true, true]);
  });
});

describe("authorShown", () => {
  const who = (authorName: string, authorEmail: string) => ({ authorName, authorEmail });
  const rows = [who("A", "a@x"), who("A2", "A@x"), who("B", "b@x"), who("N", ""), who("N", ""), who("A", "a@x")];
  const shown = (lastOnly: boolean, loaded = 0) =>
    rows.map((author, row) => authorShown(lastOnly, author, row > loaded ? rows[row - 1] : undefined));

  it("keeps the author only on the top (newest) row of a run, by address, else by name", () => {
    expect(shown(true)).toEqual([true, false, true, true, false, true]);
  });

  it("keeps the author while the row above is not loaded, and on every row while off", () => {
    expect(shown(true, rows.length)).toEqual([true, true, true, true, true, true]);
    expect(shown(false)).toEqual([true, true, true, true, true, true]);
  });
});

describe("measuredTimeWidth", () => {
  const now = Date.UTC(2026, 9, 5, 12, 0) / 1000;

  it("is the widest value the format writes, whole pixels", () => {
    const samples = timeSamples("dateTime", now);
    const longest = Math.max(...samples.map((text) => text.length));
    expect(measuredTimeWidth("dateTime", now, (text) => text.length * 6.5)).toBe(Math.ceil(longest * 6.5));
  });

  it("samples an old date with two-digit day, month and hour", () => {
    expect(timeSamples("date", now).some((text) => /28/.test(text))).toBe(true);
  });
});
