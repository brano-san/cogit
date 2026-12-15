export type LineKind = "error" | "warning" | "omitted" | "label" | "plain";

export interface HighlightedLine {
  text: string;
  kind: LineKind;
}

/** `remote:` may be repeated, so the prefix is stripped until nothing is left to strip. */
function body(line: string): string {
  let rest = line.trimStart();
  while (rest.toLowerCase().startsWith("remote:")) {
    rest = rest.slice("remote:".length).trimStart();
  }
  return rest;
}

const ERROR_PREFIXES = ["error:", "fatal:", "conflict", "failed", "panicked at"];

/** Only a leading marker counts. A line that merely contains "error" is prose. */
export function classifyLine(line: string): LineKind {
  const rest = body(line).toLowerCase();
  if (rest.startsWith("…") && rest.endsWith("omitted, see log …")) return "omitted";
  if (ERROR_PREFIXES.some((prefix) => rest.startsWith(prefix))) return "error";
  // A panic line starts with the thread that raised it, and it is the line the reader
  // came for; nothing else in a test log matches this shape.
  if (rest.startsWith("thread ") && rest.includes("panicked at")) return "error";
  if (rest.startsWith("warning:") || rest.startsWith("hint:")) return "warning";
  return "plain";
}

function normalized(text: string): string {
  return text.replace(/\r\n/g, "\n").replace(/\n$/, "");
}

export function highlightStream(text: string): HighlightedLine[] {
  const stream = normalized(text);
  return stream ? stream.split("\n").map((line) => ({ text: line, kind: classifyLine(line) })) : [];
}

export function logContent(stdout: string, stderr: string) {
  const out = stdout.trim() ? normalized(stdout) : "";
  const err = stderr.trim() ? normalized(stderr) : "";
  if (!out || !err) return { text: err || out, stdoutLabel: -1 };
  const first = `stderr\n${err}\n`;
  return { text: `${first}stdout\n${out}`, stdoutLabel: first.length };
}

export function indexOutput(stdout: string, stderr: string) {
  const { text, stdoutLabel } = logContent(stdout, stderr);
  const starts: number[] = text ? [0] : [];
  for (let i = text.indexOf("\n"); i !== -1; i = text.indexOf("\n", i + 1)) starts.push(i + 1);
  const textAt = (at: number) => text.slice(starts[at], (starts[at + 1] ?? text.length + 1) - 1);
  const lineAt = (at: number): HighlightedLine => {
    const line = textAt(at);
    const label = stdoutLabel !== -1 && (at === 0 || starts[at] === stdoutLabel);
    return { text: line, kind: label ? "label" : classifyLine(line) };
  };
  return { starts, textAt, lineAt };
}

/** One flat list, because it is read, searched and selected as one block of text. */
export function logLines(stdout: string, stderr: string): HighlightedLine[] {
  const { starts, lineAt } = indexOutput(stdout, stderr);
  return starts.map((_, at) => lineAt(at));
}

/** Plain text, not a pattern: a log is full of brackets and dots nobody means as syntax. */
export function findMatches(lines: readonly HighlightedLine[] | ReturnType<typeof indexOutput>, needle: string): number[] {
  const wanted = needle.toLowerCase();
  if (wanted === "") return [];
  const hits: number[] = [];
  const count = "starts" in lines ? lines.starts.length : lines.length;
  for (let index = 0; index < count; index++) {
    const text = "starts" in lines ? lines.textAt(index) : lines[index]!.text;
    if (text.toLowerCase().includes(wanted)) hits.push(index);
  }
  return hits;
}
