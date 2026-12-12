import type { Author, AvatarRow, Trailer } from "$lib/ipc";

/** The same normalisation Rust hashes with, so both sides agree on who is who. */
export function keyOf(email: string): string {
  return email.trim().toLowerCase();
}

export interface Commitish {
  authorName: string;
  authorEmail: string;
}

export function avatarTooltip(
  name: string,
  email: string,
  committer?: string | null,
  trailers?: readonly Trailer[],
): string {
  const author = name && email ? `${name} <${email}>` : name || email;
  if (!committer && !trailers?.length) return author;
  const lines = author ? [author] : [];
  if (committer) lines.push(`Committed by ${committer}`);
  if (trailers?.length) {
    const seen = new Set([author.toLowerCase(), committer?.toLowerCase()]);
    for (const trailer of trailers) {
      if (trailer.key.toLowerCase() !== "co-authored-by") continue;
      const identity = trailer.value.trim();
      const key = identity.toLowerCase();
      if (!identity || seen.has(key)) continue;
      seen.add(key);
      lines.push(`Co-authored by ${identity}`);
    }
  }
  return lines.join("\n");
}

/** One entry per author, in the order the rows appear: the top of the window first. */
export function authorsOf(rows: readonly Commitish[]): Author[] {
  const seen = new Set<string>();
  const authors: Author[] = [];
  for (const row of rows) {
    const key = keyOf(row.authorEmail);
    if (key === "" || seen.has(key)) continue;
    seen.add(key);
    authors.push({ name: row.authorName, email: row.authorEmail });
  }
  return authors;
}

/** A row that arrives without a picture never overwrites one that has it: the queue
    answers later than the window does, and the avatar would flicker back to initials.
    Merged in place: a copy of the whole table per answer made every avatar on screen
    update, where a reactive map updates only the authors that came. */
export function mergeRows(rows: Map<string, AvatarRow>, incoming: readonly AvatarRow[]): void {
  for (const row of incoming) {
    const key = keyOf(row.email);
    const held = rows.get(key);
    const image = held?.image && !row.image ? held.image : row.image;
    if (held && held.email === row.email && held.image === image && held.color === row.color && held.initials === row.initials) continue;
    rows.set(key, image === row.image ? row : { ...row, image });
  }
}

/** The same letters `avatars::fallback` draws, so a row that has not been answered yet
    looks like the one that has. Colour is not mirrored: it needs an MD5 the frontend has
    no other use for, and a neutral square until the answer lands reads as "loading". */
export function initialsOf(name: string, email: string): string {
  const trimmed = name.trim();
  const source = trimmed || email.trim();
  if (!source) return "?";
  let letters = String.fromCodePoint(source.codePointAt(0)!);
  if (trimmed) {
    let last = source.length - 1;
    while (last > 0 && !/\s/.test(source[last - 1]!)) last--;
    if (last > 0) letters += String.fromCodePoint(source.codePointAt(last)!);
  }
  return letters.toUpperCase();
}
