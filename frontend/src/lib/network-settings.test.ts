import { describe, expect, it } from "vitest";
import { NETWORK_FIELDS, changes, ticked, toWrite } from "./network-settings";

function field(key: string) {
  const found = NETWORK_FIELDS.find((entry) => entry.key === key);
  if (!found) throw new Error(`${key} is not a field`);
  return found;
}

describe("network settings", () => {
  it("offers proxy, TLS checking and the CA file, in that order", () => {
    expect(NETWORK_FIELDS.map((entry) => entry.key)).toEqual(["http.proxy", "http.sslVerify", "http.sslCAInfo", "http.sslCert", "http.sslKey"]);
    expect(field("http.sslCAInfo").control.kind).toBe("path");
  });

  it("removes a key cleared to nothing and keeps text as typed, trimmed", () => {
    expect(toWrite(field("http.proxy"), "  ")).toBeNull();
    expect(toWrite(field("http.proxy"), " http://proxy.corp:3128 ")).toBe("http://proxy.corp:3128");
    expect(toWrite(field("http.sslCAInfo"), "C:/certs/corp.pem")).toBe("C:/certs/corp.pem");
  });

  it("writes false for an unticked TLS check and removes the key for a tick, git's default", () => {
    expect(toWrite(field("http.sslVerify"), false)).toBe("false");
    expect(toWrite(field("http.sslVerify"), true)).toBeNull();
  });

  it("shows TLS checking on unless git is told otherwise", () => {
    const verify = field("http.sslVerify");
    expect(ticked(verify, null)).toBe(true);
    expect(ticked(verify, "false")).toBe(false);
    expect(ticked(verify, "no")).toBe(false);
    expect(ticked(verify, "true")).toBe(true);
  });

  it("writes only what differs from what was read", () => {
    const read = new Map<string, string | null>([["http.proxy", "http://a:1"], ["http.sslVerify", null]]);
    expect(changes(read, "http.proxy", "http://a:1")).toBe(false);
    expect(changes(read, "http.proxy", null)).toBe(true);
    expect(changes(read, "http.sslVerify", null)).toBe(false);
    expect(changes(read, "http.sslCAInfo", null)).toBe(false);
  });
});

it("shares global Git fields and keeps explicit non-default switches", async () => {
  const { GIT_FIELDS } = await import("./repo-settings");
  expect(GIT_FIELDS.map(f => f.key).sort()).toEqual(["user.name","user.email","pull.rebase","fetch.prune","fetch.recurseSubmodules","submodule.recurse","cogit.initNewSubmodules","commit.gpgSign","tag.gpgSign","user.signingKey","gpg.format","gpg.program","push.recurseSubmodules"].sort());
  const prune = GIT_FIELDS.find(f => f.key === "fetch.prune")!;
  expect(toWrite(prune, true)).toBe("true");
  expect(toWrite(prune, false)).toBeNull();
});

it("rejects bare addresses and inline passwords in Cogit settings", async () => {
  const { validProxy } = await import("./network-settings");
  expect(validProxy("http://proxy.example:8123")).toBe(true);
  expect(validProxy("proxy.example")).toBe(false);
  expect(validProxy("http://user:pw@proxy")).toBe(false);
});

it("rejects proxy URLs before URL normalization can hide invalid components", async () => {
  const { validProxy } = await import("./network-settings");
  for (const text of ["http://proxy/path/..", "http://proxy?", "http://proxy#", "http:///proxy", "http://pro\nxy", "http://proxy:0", "http://proxy:"]) {
    expect(validProxy(text), text).toBe(false);
  }
  expect(validProxy("https://[::1]:8080/")).toBe(true);
});

it("serializes global Git writes and the next page read, recovering after failure", async () => {
  const { globalConfigTask } = await import("./network-settings");
  const events: string[] = [];
  let release!: () => void;
  const gate = new Promise<void>(resolve => release = resolve);
  const first = globalConfigTask(async () => {
    await gate;
    events.push("save");
  });
  const second = globalConfigTask(async () => {
    events.push("undo");
    throw new Error("locked");
  });
  const read = globalConfigTask(async () => events.push("read"));
  release();
  await expect(second).rejects.toThrow("locked");
  await Promise.all([first, read]);
  expect(events).toEqual(["save", "undo", "read"]);
});
