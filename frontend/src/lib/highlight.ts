import { commandMatchesFiles } from "./user-commands";
import { classHighlighter, highlightTree } from "@lezer/highlight";
import type { Parser } from "@lezer/common";
import {
  LanguageDescription,
  type LanguageSupport,
} from "@codemirror/language";
import { languages } from "@codemirror/language-data";

export interface Token {
  start: number;
  end: number;
  cls: string;
}

export const MAX_HIGHLIGHT_LINES = 5000;

const grammarName = (name: string) => name === "svelte" ? "html" : name;

const EXTRA_EXTENSIONS: Record<string, string> = {
  pyi: "python",
  zsh: "shell",
  dockerfile: "dockerfile",
  sc: "scala",
  gvy: "groovy",
  svelte: "svelte",
  mdx: "markdown",
  jsonc: "json",
  csproj: "xml",
  xaml: "xml",
  plist: "xml",
  env: "properties files",
  m: "objective-c",
};

/** The grammar name for a path, as `@codemirror/language-data` knows it. */
export function languageOf(path: string): string | null {
  const file = path.slice(
    Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\")) + 1,
  );
  const name = /^.+\.in$/i.test(file) ? file.slice(0, -3) : file;
  const dot = name.lastIndexOf(".");
  const ext = dot >= 0 ? name.slice(dot + 1).toLowerCase() : "";
  const extra = Object.hasOwn(EXTRA_EXTENSIONS, ext) ? EXTRA_EXTENSIONS[ext] : undefined;
  if (extra) return extra;
  const found = LanguageDescription.matchFilename(
    languages,
    dot >= 0 ? `${name.slice(0, dot)}.${ext}` : name,
  );
  return found ? found.name.toLowerCase() : null;
}

export function mappedLanguage(path: string, rules: string): string | null {
  for (const entry of rules.split(",")) {
    const at = entry.lastIndexOf("=");
    const patterns = entry.slice(0, at).trim();
    if (at < 1 || !patterns || !commandMatchesFiles({ patterns }, [path])) continue;
    const name = entry.slice(at + 1).trim().toLowerCase();
    if (name && LanguageDescription.matchLanguageName(languages, grammarName(name), false)) return name;
  }
  return null;
}

export function followGrammar<T>(pending: Promise<T>, apply: (grammar: T) => void): () => void {
  let active = true;
  void pending.then(grammar => {
    if (active) apply(grammar);
  });
  return () => { active = false; };
}

const parsers = new Map<string, Parser>();

/** The grammar, for the highlighter here and for an editor alike: the editable side of a
    diff colours as the other one. */
export function languageSupport(
  language: string | null,
): Promise<LanguageSupport | null> {
  const description = language
    ? LanguageDescription.matchLanguageName(
        languages,
        grammarName(language),
        false,
      )
    : null;
  return description
    ? description.load().catch(() => null)
    : Promise.resolve(null);
}

/** Fetches the grammar's chunk; `highlightLines` colours nothing for a language until it resolves. */
export async function loadLanguage(language: string | null): Promise<boolean> {
  if (!language) return false;
  if (parsers.has(language)) return true;
  const support = await languageSupport(language);
  if (support) parsers.set(language, support.language.parser);
  return support !== null;
}

const EMPTY_TOKENS: Token[] = [];
Object.freeze(EMPTY_TOKENS);

/** Parsed as one document so a comment spanning lines survives onto the next one. */
export function highlightLines(
  lines: readonly string[],
  language: string | null,
): Token[][] {
  const parser = language ? parsers.get(language) : undefined;
  if (!parser || lines.length === 0 || lines.length > MAX_HIGHLIGHT_LINES)
    return new Array<Token[]>(lines.length).fill(EMPTY_TOKENS);

  const empty = lines.map(() => [] as Token[]);
  const starts: number[] = [];
  let at = 0;
  for (const line of lines) {
    starts.push(at);
    at += line.length + 1;
  }

  try {
    const tree = parser.parse(lines.join("\n"));
    highlightTree(tree, classHighlighter, (from, to, cls) => {
      let line = upperBound(starts, from) - 1;
      while (line < lines.length && from < to) {
        const lineStart = starts[line] ?? 0;
        const lineEnd = lineStart + (lines[line]?.length ?? 0);
        const start = Math.max(from, lineStart);
        const end = Math.min(to, lineEnd);
        if (end > start)
          empty[line]?.push({
            start: start - lineStart,
            end: end - lineStart,
            cls,
          });
        from = lineEnd + 1;
        line += 1;
      }
    });
  } catch {
    return lines.map(() => [] as Token[]);
  }
  return empty;
}

function upperBound(starts: readonly number[], offset: number): number {
  let low = 0;
  let high = starts.length;
  while (low < high) {
    const mid = (low + high) >> 1;
    if ((starts[mid] ?? 0) <= offset) low = mid + 1;
    else high = mid;
  }
  return low;
}

export interface Piece {
  text: string;
  cls: string;
  changed: boolean;
  /** Part of a search match, so the view can mark it without a fourth pass. */
  hit: boolean;
  /** Offset of this piece in the line, which is how the view tells one hit from another. */
  start: number;
}

/** Past this a line is minified code: its tens of thousands of token spans cost the
    renderer more than the colour tells anyone. Changed words and search hits still show. */
export const MAX_HIGHLIGHT_CHARS = 10_000;

/**
 * One segmentation for all three overlays, cut at every boundary any of them introduces.
 *
 * One sweep over the sorted cuts: looking up the covering range for every piece made a
 * minified line quadratic.
 */
export function mergePieces(
  text: string,
  tokens: readonly Token[],
  inline: readonly [number, number][],
  hits: readonly [number, number][] = [],
): Piece[] {
  const length = text.length;
  const spans = length > MAX_HIGHLIGHT_CHARS ? [] : byStart(tokens);
  if (!spans.length && !inline.length && !hits.length) {
    return length ? [{ text, cls: "", changed: false, hit: false, start: 0 }] : [];
  }
  const bounds = (inline.length === 0 && hits.length === 0 && tokenBounds(spans, length)) || sortedCuts(spans, inline, hits, length);
  const changed = coverage(bounds, inline, length);
  const hit = coverage(bounds, hits, length);
  const pieces: Piece[] = [];
  let next = 0;
  for (let i = 0; i < bounds.length - 1; i++) {
    const start = bounds[i] ?? 0;
    const end = bounds[i + 1] ?? 0;
    if (end <= start) continue;
    while (next < spans.length && Math.min(spans[next]!.end, length) <= start)
      next += 1;
    const span = spans[next];
    pieces.push({
      text: text.slice(start, end),
      cls: span && span.start <= start && span.end >= end ? span.cls : "",
      changed: changed[i] ?? false,
      hit: hit[i] ?? false,
      start,
    });
  }
  return pieces;
}

/** Most rows have no changed words and no search hit, and their tokens follow one another:
    then the cuts are the token edges in order, with no set to fill and sort. Null when two
    tokens overlap, which the sort has to settle. */
function tokenBounds(spans: readonly Token[], length: number): number[] | null {
  const bounds = [0];
  let last = 0;
  for (const token of spans) {
    const start = Math.min(token.start, length);
    const end = Math.min(token.end, length);
    if (start < last || end < start) return null;
    if (start > last) bounds.push(start);
    if (end > start) bounds.push(end);
    last = end;
  }
  if (length > last) bounds.push(length);
  return bounds;
}

function sortedCuts(
  spans: readonly Token[],
  inline: readonly [number, number][],
  hits: readonly [number, number][],
  length: number,
): number[] {
  const cuts = new Set<number>([0, length]);
  for (const token of spans) {
    cuts.add(Math.min(token.start, length));
    cuts.add(Math.min(token.end, length));
  }
  for (const [from, to] of [...inline, ...hits]) {
    cuts.add(Math.min(from, length));
    cuts.add(Math.min(to, length));
  }
  return [...cuts].sort((a, b) => a - b);
}

function byStart(tokens: readonly Token[]): readonly Token[] {
  for (let i = 1; i < tokens.length; i++) {
    if (tokens[i]!.start < tokens[i - 1]!.start)
      return [...tokens].sort((a, b) => a.start - b.start);
  }
  return tokens;
}

/** Per piece between `bounds`, whether any of `ranges` covers it. Every range edge is a
    cut, so a range that touches a piece covers all of it. */
function coverage(
  bounds: readonly number[],
  ranges: readonly [number, number][],
  length: number,
): boolean[] {
  const covered: boolean[] = [];
  if (ranges.length === 0) return covered;
  const at = new Map(bounds.map((bound, index) => [bound, index]));
  const delta = new Array<number>(bounds.length).fill(0);
  for (const [from, to] of ranges) {
    const start = at.get(Math.min(from, length));
    const end = at.get(Math.min(to, length));
    if (start === undefined || end === undefined || start >= end) continue;
    delta[start]! += 1;
    delta[end]! -= 1;
  }
  let open = 0;
  for (let i = 0; i < bounds.length - 1; i++) {
    open += delta[i]!;
    covered.push(open > 0);
  }
  return covered;
}
