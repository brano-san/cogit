import { readdirSync, readFileSync } from "node:fs";
import { expect, it } from "vitest";

// A slow `submoduleOp` or `compareFiles` never wrote its "answered the page" line, which read
// as "the page was not slow": the modules beside `index.ts` called the untimed commands.
it("only call.ts takes the untimed commands", () => {
  const untimed = readdirSync(__dirname)
    .filter((file) => file.endsWith(".ts") && !file.endsWith(".test.ts") && file !== "bindings.ts")
    .filter((file) =>
      [...readFileSync(`${__dirname}/${file}`, "utf8").matchAll(/import \{([^}]*)\} from "\.\/bindings"/g)].some((found) =>
        /\bcommands\b/.test(found[1]!),
      ),
    );
  expect(untimed).toEqual(["call.ts"]);
});
