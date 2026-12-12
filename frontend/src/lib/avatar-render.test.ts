import { expect, it, vi } from "vitest";
import { avatarShown } from "./graph-row";
import { avatars } from "../stores/avatars.svelte";

const ipc = vi.hoisted(() => ({
  setAvatars: vi.fn().mockResolvedValue(null),
  avatarWindow: vi.fn(),
  avatarsFor: vi.fn(),
}));
vi.mock("$lib/ipc", () => ipc);

it("provides graph row initials while the visible avatar window IPC is in flight", async () => {
  vi.useFakeTimers();
  const started = Promise.withResolvers<void>();
  const pending = Promise.withResolvers<void>();
  ipc.avatarWindow.mockImplementation(() => {
    started.resolve();
    return pending.promise;
  });
  ipc.avatarsFor.mockResolvedValue([]);
  try {
    await avatars.apply(true);
    const visible = [
      { authorName: "Ada Lovelace", authorEmail: "ada@example.test" },
      { authorName: "Grace Hopper", authorEmail: "grace@example.test" },
    ];
    void avatars.load(visible);
    vi.advanceTimersByTime(150);
    await started.promise;
    expect(ipc.avatarWindow).toHaveBeenCalledWith(visible.map(row => row.authorEmail));
    const cells = visible
      .filter((row, i) => avatarShown(true, row.authorEmail, visible[i - 1]?.authorEmail))
      .map(row => avatars.face(row.authorName, row.authorEmail));
    expect(cells.map(cell => cell.initials)).toEqual(["AL", "GH"]);
    expect(cells.every(cell => !cell.image)).toBe(true);
    expect(ipc.avatarsFor).not.toHaveBeenCalled();
    pending.resolve();
    await Promise.resolve();
    expect(ipc.avatarsFor).toHaveBeenCalledWith(visible.map(row => ({ name: row.authorName, email: row.authorEmail })));
  } finally {
    pending.resolve();
    await avatars.apply(false);
    vi.useRealTimers();
  }
});

it("ignores an avatar read started before the cache was cleared", async () => {
  const email = "author@example.test";
  const picture = { email, initials: "A", color: "", image: "old" };
  const pending = Promise.withResolvers<typeof picture[]>();
  ipc.avatarsFor.mockReturnValueOnce(pending.promise);
  try {
    await avatars.apply(true);
    await avatars.load([{ authorName: "Author", authorEmail: email }]);
    const reading = avatars.refresh(email);
    avatars.clear();
    pending.resolve([picture]);
    await reading;
    expect(avatars.look(email)).toBeUndefined();
  } finally {
    await avatars.apply(false);
  }
});
