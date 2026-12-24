import { expect, it } from "vitest";
import { isChange } from "./stage-all";

// Named, an ignored file makes `git add` fail.
it("is not a row only a view switch shows", () => {
  for (const status of ["ignored", "skipped", "unchanged", "assumeUnchanged"]) {
    expect(isChange({ status }), status).toBe(false);
  }
});

it("takes conflicts and renames as changes", () => {
  for (const status of ["conflicted", "renamed", "untracked"]) {
    expect(isChange({ status }), status).toBe(true);
  }
});
