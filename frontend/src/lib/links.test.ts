import { describe, expect, it } from "vitest";
import { splitLinks } from "./links";

describe("splitLinks", () => {
  it("returns plain text as one piece", () => {
    expect(splitLinks("nothing here")).toEqual([{ text: "nothing here", href: null }]);
  });

  it("finds a bare https url", () => {
    expect(splitLinks("see https://example.com/x now")).toEqual([
      { text: "see ", href: null },
      { text: "https://example.com/x", href: "https://example.com/x" },
      { text: " now", href: null },
    ]);
  });

  it("finds the pull request link git prints on push", () => {
    const line = "remote: Create a pull request at https://github.com/o/r/pull/new/topic";
    const parts = splitLinks(line);
    expect(parts.at(-1)?.href).toBe("https://github.com/o/r/pull/new/topic");
  });

  it("finds several urls in one line", () => {
    expect(splitLinks("a https://one.test b http://two.test").filter((p) => p.href)).toHaveLength(
      2,
    );
  });

  it("does not swallow the trailing punctuation of a sentence", () => {
    const parts = splitLinks("open https://example.com.");
    expect(parts.find((p) => p.href)?.href).toBe("https://example.com");
    expect(parts.at(-1)?.text).toBe(".");
  });

  it("does not treat a bare word as a link", () => {
    expect(splitLinks("httpsomething").every((p) => p.href === null)).toBe(true);
  });

  it("keeps an empty string empty", () => {
    expect(splitLinks("")).toEqual([]);
  });
})

// Every link goes through `open_url` (doc/12-risks.md, R-719). One left to the webview opened
// through a click handler of the opener plugin, with the environment of a portable build.
it("has a handler on every link of the interface", () => {
  const sources = import.meta.glob<string>("/src/**/*.svelte", { query: "?raw", import: "default", eager: true });
  const links = Object.entries(sources).flatMap(([file, text]) => [...text.matchAll(/<a\s[^]*?<\/a>/g)].map(([link]) => ({ file, link })));
  expect(links.length).toBeGreaterThan(3);
  expect(links.filter(({ link }) => !link.includes("onclick=") || link.includes("target="))).toEqual([]);
});
