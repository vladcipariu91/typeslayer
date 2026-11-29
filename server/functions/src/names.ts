// Player names: what is allowed, and how two names are compared.

export const MIN_NAME_LENGTH = 3;
export const MAX_NAME_LENGTH = 16;

/** Names nobody may take: they would mislead other players. */
const RESERVED = new Set([
  "admin",
  "administrator",
  "anonymous",
  "moderator",
  "mod",
  "official",
  "owner",
  "root",
  "server",
  "support",
  "system",
  "typeslayer",
  "you",
]);

/**
 * Substrings that make a name unacceptable. Deliberately short: this stops
 * casual abuse, not a determined one; the owner can remove a name by hand in
 * the Firebase console.
 */
const BLOCKED_FRAGMENTS = ["fuck", "shit", "cunt", "nigg", "fagg", "rape", "nazi", "hitler", "bitch", "whore"];

export type NameCheck = { ok: true; name: string; id: string } | { ok: false; reason: string };

/**
 * Validates a name as typed. `name` keeps the player's capitalisation for
 * display; `id` is the lower-case form used as the unique key, so "Vlad" and
 * "vlad" are the same player.
 */
export function checkName(raw: unknown): NameCheck {
  if (typeof raw !== "string") {
    return { ok: false, reason: "a name is required" };
  }
  const name = raw.trim();
  if (name.length < MIN_NAME_LENGTH || name.length > MAX_NAME_LENGTH) {
    return { ok: false, reason: `names are ${MIN_NAME_LENGTH} to ${MAX_NAME_LENGTH} characters` };
  }
  if (!/^[A-Za-z][A-Za-z0-9_]*$/.test(name)) {
    return { ok: false, reason: "use letters, digits and underscores, starting with a letter" };
  }
  const id = name.toLowerCase();
  // Compare without digits and underscores so "f_u_c_k" and "sh1t" variants
  // that simply pad the word do not slip through.
  const squashed = id.replace(/[0-9_]/g, "");
  if (RESERVED.has(id) || RESERVED.has(squashed)) {
    return { ok: false, reason: "that name is reserved" };
  }
  if (BLOCKED_FRAGMENTS.some((fragment) => id.includes(fragment) || squashed.includes(fragment))) {
    return { ok: false, reason: "that name is not allowed" };
  }
  return { ok: true, name, id };
}
