import { describe, expect, it, vi } from "vitest";
import { probeRoots, retryHost, rowAvailability, sshHost, trackDisconnected, WSL_RETRY_MS } from "./ssh-repositories";

describe("SSH repositories", () => {
  it("uses the backend label as the source of the SSH destination", () => {
    expect(sshHost("SSH: me@[::1]:2222")).toBe("me@[::1]:2222");
    expect(sshHost("WSL: Ubuntu")).toBeNull();
    expect(sshHost(undefined)).toBeNull();
  });

  it("never probes restored SSH roots or roots awaiting classification", () => {
    const labels = new Map([["a", "local"], ["b", "SSH: server"], ["c", "SSH: build"]]);
    expect(probeRoots(["a", "b", "c", "d"], labels, ["c"], new Set())).toEqual(["a", "c"]);
    expect(probeRoots(["a", "b", "c", "d"], labels, ["c"], new Set(["SSH: build"]))).toEqual(["a"]);
  });

  it("probes closed WSL rows unless their host is disconnected and keeps local rows eligible", () => {
    const labels = new Map([["near", "local"], ["far", "WSL: Ubuntu"]]);
    const roots = ["far", "near"];
    expect(probeRoots(roots, labels, [], new Set())).toEqual(roots);
    expect(probeRoots(roots, labels, roots, new Set(["WSL: Ubuntu"]))).toEqual(["near"]);
    expect(probeRoots(roots, labels, roots, new Set())).toEqual(roots);
  });

  it("backs off between attempts and stops after recovery", async () => {
    const waits: number[] = [];
    const attempt = vi.fn().mockRejectedValueOnce(Error("down")).mockRejectedValueOnce(Error("down")).mockResolvedValue(undefined);
    await retryHost(attempt, 1000, async (ms) => { waits.push(ms); });
    expect(waits).toEqual([1000, 2000, 4000]);
    expect(attempt).toHaveBeenCalledTimes(3);
  });

  it("bounds automatic retries and preserves the last error", async () => {
    const waits: number[] = [];
    const attempt = vi.fn().mockRejectedValue(Error("connection lost"));
    await expect(retryHost(attempt, 1000, async (ms) => { waits.push(ms); })).rejects.toThrow("connection lost");
    expect(waits).toEqual([1000, 2000, 4000, 8000, 16000]);
  });

  it("shows failed WSL rows as not connected until the host starts", () => {
    const host = "WSL: Ubuntu";
    const online = new Set(["SSH: other"]);
    const failed = trackDisconnected(online, { host, state: { state: "failed" } });
    expect([...failed]).toEqual(["SSH: other", host]);
    expect(trackDisconnected(failed, { host, state: { state: "starting" } })).toBe(failed);
    for (const open of [false, true]) {
      expect(rowAvailability(host, open, failed, false)).toBe("not connected");
      expect(rowAvailability(host, open, failed, true)).toBe("not connected");
    }
    const ready = trackDisconnected(failed, { host, state: { state: "started" } });
    expect([...ready]).toEqual([...online]);
    expect(rowAvailability(host, false, ready, false)).toBeNull();
    expect(rowAvailability(host, false, ready, true)).toBe("missing");
    expect(probeRoots(["repo"], new Map([["repo", host]]), [], ready)).toEqual(["repo"]);
  });

  it("retries WSL after the remembered failure expires and backs off on failure", async () => {
    const waits: number[] = [];
    const attempt = vi.fn().mockRejectedValueOnce(Error("down")).mockResolvedValue(undefined);
    await retryHost(attempt, WSL_RETRY_MS, async (ms) => { waits.push(ms); });
    expect(waits).toEqual([60_000, 120_000]);
    expect(attempt).toHaveBeenCalledTimes(2);
  });
});

it("shares WSL disconnection across distribution spellings", () => {
  const failed = new Set(["WSL: Ubuntu"]);
  expect(rowAvailability("WSL: ubuntu", true, failed, false)).toBe("not connected");
  expect(trackDisconnected(failed, { host: "WSL: ubuntu", state: { state: "started" } }).size).toBe(0);
});
