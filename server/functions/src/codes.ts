// Secrets: player keys, recovery codes, and the daily seed.

import { createHash, createHmac, randomBytes, randomInt } from "node:crypto";

/** SHA-256 as hex. Keys and codes are stored only in this form. */
export function hash(value: string): string {
  return createHash("sha256").update(value).digest("hex");
}

/** A new player key: 32 random bytes. The game stores it; players never see it. */
export function newKey(): string {
  return randomBytes(32).toString("base64url");
}

// No 0/O, 1/I/L or U: a code is read off a screen and typed by hand.
const CODE_ALPHABET = "23456789ABCDEFGHJKMNPQRSTVWXYZ";
const CODE_GROUPS = 4;
const CODE_GROUP_LENGTH = 5;

/** A new recovery code such as `K7QMX-2HDPA-9RTWB-C4EFG` (about 98 bits). */
export function newRecoveryCode(): string {
  const groups: string[] = [];
  for (let g = 0; g < CODE_GROUPS; g++) {
    let group = "";
    for (let i = 0; i < CODE_GROUP_LENGTH; i++) {
      group += CODE_ALPHABET[randomInt(CODE_ALPHABET.length)];
    }
    groups.push(group);
  }
  return groups.join("-");
}

/**
 * Puts a typed recovery code into the form it was hashed in: upper case, no
 * dashes or spaces. Returns null if it cannot be a code at all.
 */
export function normalizeRecoveryCode(raw: unknown): string | null {
  if (typeof raw !== "string") {
    return null;
  }
  const code = raw.toUpperCase().replace(/[\s-]/g, "");
  if (code.length !== CODE_GROUPS * CODE_GROUP_LENGTH) {
    return null;
  }
  for (const char of code) {
    if (!CODE_ALPHABET.includes(char)) {
      return null;
    }
  }
  return code;
}

/** `2026-11-29` for a date, in UTC. */
export function utcDate(when: Date): string {
  return when.toISOString().slice(0, 10);
}

export function isDateString(value: unknown): value is string {
  if (typeof value !== "string" || !/^\d{4}-\d{2}-\d{2}$/.test(value)) {
    return false;
  }
  const parsed = new Date(`${value}T00:00:00Z`);
  return !Number.isNaN(parsed.getTime()) && utcDate(parsed) === value;
}

/**
 * The seed everyone plays on a given day, as a decimal u64. Derived from a
 * secret, so tomorrow's run cannot be worked out today.
 */
export function dailySeed(secret: string, date: string): string {
  const digest = createHmac("sha256", secret).update(`daily:${date}`).digest();
  return digest.readBigUInt64BE(0).toString();
}

/** A stable, non-reversible stand-in for an IP address, for rate limiting. */
export function ipTag(secret: string, ip: string): string {
  return createHmac("sha256", secret).update(`ip:${ip}`).digest("hex").slice(0, 24);
}
