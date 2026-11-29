// The leaderboard's rules, independent of HTTP and of the database.

import { dailySeed, hash, ipTag, isDateString, newKey, newRecoveryCode, normalizeRecoveryCode, utcDate } from "./codes.ts";
import { checkName } from "./names.ts";
import type { Board, ScoreRecord, Store } from "./store.ts";
import type { Verifier } from "./verifier.ts";
import { MAX_REPLAY_BYTES } from "./verifier.ts";

/** Game ticks per second; must match TICKS_PER_SECOND in typeslayer-core. */
const TICKS_PER_SECOND = 60;

/** How many computers can be signed in to one name. The oldest is dropped. */
export const MAX_KEYS_PER_PLAYER = 10;
/** New names per address per day: enough for a household, not for squatting. */
export const REGISTER_LIMIT = 5;
/** Recovery attempts per address per day. */
export const RECOVER_LIMIT = 10;
/** Submissions per player per day. A run takes minutes, so this is generous. */
export const SUBMIT_LIMIT = 300;
export const DEFAULT_TOP = 10;
export const MAX_TOP = 50;

/** An error the client caused or needs to hear about. */
export class ApiError extends Error {
  readonly status: number;
  readonly code: string;

  constructor(status: number, code: string, message: string) {
    super(message);
    this.status = status;
    this.code = code;
  }
}

export interface ServiceConfig {
  /** Keys the daily seed and the address tags. Never sent to clients. */
  secret: string;
  now: () => Date;
}

export interface TopEntry {
  rank: number;
  name: string;
  score: number;
  level: number;
  seconds: number;
  wpm: number;
  accuracy: number;
  date: string;
}

function publicEntry(rank: number, score: ScoreRecord): TopEntry {
  const { name, level, seconds, wpm, accuracy, date } = score;
  return { rank, name, score: score.score, level, seconds, wpm, accuracy, date };
}

export class Service {
  private readonly store: Store;
  private readonly verifier: Verifier;
  private readonly config: ServiceConfig;

  constructor(store: Store, verifier: Verifier, config: ServiceConfig) {
    if (config.secret.length < 16) {
      throw new Error("the server secret must be at least 16 characters");
    }
    this.store = store;
    this.verifier = verifier;
    this.config = config;
  }

  private today(): string {
    return utcDate(this.config.now());
  }

  private yesterday(): string {
    return utcDate(new Date(this.config.now().getTime() - 24 * 60 * 60 * 1000));
  }

  private async limit(what: string, who: string, max: number): Promise<void> {
    if (!(await this.store.hit(`${what}_${this.today()}_${who}`, max))) {
      throw new ApiError(429, "rate_limited", "too many requests today; try again tomorrow");
    }
  }

  /** Today's shared run. */
  daily() {
    const date = this.today();
    return { date, seed: dailySeed(this.config.secret, date), rulesVersion: this.verifier.rulesVersion() };
  }

  /** Claims a name. Returns the key the game keeps and a code for the player. */
  async register(rawName: unknown, ip: string) {
    const checked = checkName(rawName);
    if (!checked.ok) {
      throw new ApiError(400, "invalid_name", checked.reason);
    }
    await this.limit("register", ipTag(this.config.secret, ip), REGISTER_LIMIT);

    const key = newKey();
    const recoveryCode = newRecoveryCode();
    const created = await this.store.createPlayer(
      checked.id,
      {
        name: checked.name,
        // Hash the normalised form, so the dashes are only for reading.
        recoveryHash: hash(normalizeRecoveryCode(recoveryCode) ?? recoveryCode),
        keyHashes: [hash(key)],
        createdAt: this.config.now().getTime(),
      },
      hash(key),
    );
    if (!created) {
      throw new ApiError(409, "name_taken", "that name is already taken");
    }
    return { name: checked.name, key, recoveryCode };
  }

  /** Signs another computer in to an existing name with its recovery code. */
  async recover(rawName: unknown, rawCode: unknown, ip: string) {
    await this.limit("recover", ipTag(this.config.secret, ip), RECOVER_LIMIT);
    const checked = checkName(rawName);
    const code = normalizeRecoveryCode(rawCode);
    const player = checked.ok ? await this.store.getPlayer(checked.id) : null;
    // One answer for every kind of failure: do not reveal which names exist.
    if (!checked.ok || !code || !player || player.recoveryHash !== hash(code)) {
      throw new ApiError(403, "bad_recovery", "that name and recovery code do not match");
    }
    const key = newKey();
    const keyHashes = [...player.keyHashes, hash(key)].slice(-MAX_KEYS_PER_PLAYER);
    await this.store.updatePlayerSecrets(checked.id, player.recoveryHash, keyHashes);
    return { name: player.name, key };
  }

  private async authenticate(rawKey: unknown): Promise<{ id: string; keyHash: string }> {
    if (typeof rawKey !== "string" || rawKey.length < 16 || rawKey.length > 128) {
      throw new ApiError(401, "unknown_key", "this computer is not signed in to a name");
    }
    const keyHash = hash(rawKey);
    const id = await this.store.findPlayerByKey(keyHash);
    if (!id) {
      throw new ApiError(401, "unknown_key", "this computer is not signed in to a name");
    }
    return { id, keyHash };
  }

  /** Replaces a player's recovery code. The old one stops working. */
  async newRecoveryCode(rawKey: unknown) {
    const { id } = await this.authenticate(rawKey);
    const player = await this.store.getPlayer(id);
    if (!player) {
      throw new ApiError(401, "unknown_key", "this computer is not signed in to a name");
    }
    const recoveryCode = newRecoveryCode();
    await this.store.updatePlayerSecrets(id, hash(normalizeRecoveryCode(recoveryCode) ?? recoveryCode), player.keyHashes);
    return { name: player.name, recoveryCode };
  }

  /** Checks a run by replaying it, and records it if it is the player's best. */
  async submit(rawKey: unknown, rawDate: unknown, rawReplay: unknown) {
    const { id } = await this.authenticate(rawKey);
    if (!isDateString(rawDate)) {
      throw new ApiError(400, "invalid_request", "date must look like 2026-11-29");
    }
    // Yesterday is allowed so a run that crosses midnight still counts.
    if (rawDate !== this.today() && rawDate !== this.yesterday()) {
      throw new ApiError(409, "wrong_day", "that daily run is over; start today's");
    }
    if (typeof rawReplay !== "string" || rawReplay.length === 0 || rawReplay.length > MAX_REPLAY_BYTES) {
      throw new ApiError(400, "invalid_request", "replay is missing or too large");
    }
    await this.limit("submit", id, SUBMIT_LIMIT);

    const verified = this.verifier.verify(rawReplay);
    if (!verified.ok) {
      // The wording of ReplayError::RulesMismatch in typeslayer-core.
      if (verified.error.startsWith("replay is from rules version")) {
        throw new ApiError(426, "update_required", "this version of the game is out of date; please update");
      }
      throw new ApiError(422, "rejected", verified.error);
    }
    const run = verified.run;
    if (run.seed !== dailySeed(this.config.secret, rawDate)) {
      throw new ApiError(422, "rejected", "that replay is not of the daily run");
    }

    const player = await this.store.getPlayer(id);
    if (!player) {
      throw new ApiError(401, "unknown_key", "this computer is not signed in to a name");
    }
    const record: ScoreRecord = {
      name: player.name,
      score: run.score,
      level: run.level,
      seconds: Math.round(run.ticks / TICKS_PER_SECOND),
      wpm: run.wpm,
      accuracy: run.accuracy,
      kills: run.kills,
      bosses: run.bosses,
      date: rawDate,
      submittedAt: this.config.now().getTime(),
    };
    const board: Board = { kind: "daily", date: rawDate };
    const daily = await this.store.putScoreIfBetter(board, id, record);
    const allTime = await this.store.putScoreIfBetter({ kind: "alltime" }, id, record);
    const rank = (await this.store.countBetter(board, daily.best.score)) + 1;
    return {
      name: player.name,
      date: rawDate,
      score: run.score,
      level: run.level,
      seconds: record.seconds,
      improved: daily.improved,
      best: daily.best.score,
      rank,
      allTimeBest: allTime.best.score,
    };
  }

  /** The top of a board, plus where one named player stands on it. */
  async top(rawBoard: unknown, rawDate: unknown, rawLimit: unknown, rawName: unknown) {
    let board: Board;
    if (rawBoard === "alltime") {
      board = { kind: "alltime" };
    } else if (rawBoard === undefined || rawBoard === "daily") {
      const date = rawDate === undefined ? this.today() : rawDate;
      if (!isDateString(date)) {
        throw new ApiError(400, "invalid_request", "date must look like 2026-11-29");
      }
      board = { kind: "daily", date };
    } else {
      throw new ApiError(400, "invalid_request", "board must be daily or alltime");
    }

    let limit = DEFAULT_TOP;
    if (rawLimit !== undefined) {
      limit = Number(rawLimit);
      if (!Number.isInteger(limit) || limit < 1 || limit > MAX_TOP) {
        throw new ApiError(400, "invalid_request", `limit must be 1 to ${MAX_TOP}`);
      }
    }

    const scores = await this.store.topScores(board, limit);
    // Equal scores share a rank.
    const entries: TopEntry[] = [];
    for (const [index, score] of scores.entries()) {
      const previous = entries[index - 1];
      const rank = previous && previous.score === score.score ? previous.rank : index + 1;
      entries.push(publicEntry(rank, score));
    }

    let me: TopEntry | null = null;
    if (rawName !== undefined) {
      const checked = checkName(rawName);
      const mine = checked.ok ? await this.store.getScore(board, checked.id) : null;
      if (mine) {
        me = publicEntry((await this.store.countBetter(board, mine.score)) + 1, mine);
      }
    }
    return { board: board.kind, date: board.kind === "daily" ? board.date : null, entries, me };
  }
}
