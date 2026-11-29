// Tests for the whole leaderboard below HTTP, using the in-memory store and
// the real WebAssembly verifier. Replays come from the real game: a small Rust
// tool plays a bot run for a given seed and prints its replay.

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { before, describe, it } from "node:test";

import { dailySeed, hash, normalizeRecoveryCode } from "./codes.ts";
import { handle } from "./http.ts";
import { checkName } from "./names.ts";
import { ApiError, MAX_KEYS_PER_PLAYER, RECOVER_LIMIT, REGISTER_LIMIT, Service } from "./service.ts";
import { MemoryStore } from "./store.ts";
import { Verifier } from "./verifier.ts";

const REPO = new URL("../../../", import.meta.url).pathname;
const SECRET = "a-test-secret-of-decent-length";
const TODAY = "2026-11-29";

let verifier: Verifier;
const replayCache = new Map<string, string>();

/** A finished bot run on `seed`, as the game would submit it. */
function replayFor(seed: string, wpm: number): string {
  const cacheKey = `${seed}/${wpm}`;
  let replay = replayCache.get(cacheKey);
  if (!replay) {
    replay = execFileSync(`${REPO}target/release/examples/bot_replay`, [seed, String(wpm)], {
      encoding: "utf8",
    }).trim();
    replayCache.set(cacheKey, replay);
  }
  return replay;
}

function todaysReplay(wpm: number): string {
  return replayFor(dailySeed(SECRET, TODAY), wpm);
}

function makeService(now: () => Date = () => new Date(`${TODAY}T12:00:00Z`)) {
  const store = new MemoryStore();
  return { store, service: new Service(store, verifier, { secret: SECRET, now }) };
}

async function rejects(promise: Promise<unknown>, status: number, code: string): Promise<ApiError> {
  try {
    await promise;
  } catch (error) {
    assert.ok(error instanceof ApiError, `expected an ApiError, got ${String(error)}`);
    assert.equal(error.code, code);
    assert.equal(error.status, status);
    return error;
  }
  assert.fail(`expected ${code}, but the call succeeded`);
}

before(() => {
  execFileSync("cargo", ["build", "--release", "-q", "-p", "typeslayer-wasm", "--example", "bot_replay"], {
    cwd: REPO,
    stdio: "inherit",
  });
  verifier = Verifier.load();
});

describe("verifier", () => {
  it("scores a real run and reports its seed", () => {
    const result = verifier.verify(replayFor("12345", 70));
    assert.ok(result.ok, JSON.stringify(result));
    assert.equal(result.run.seed, "12345");
    assert.ok(result.run.score > 1000);
    assert.ok(result.run.level >= 5);
    assert.ok(result.run.accuracy > 80 && result.run.accuracy <= 100);
  });

  it("keeps a u64 seed exact", () => {
    const seed = "18446744073709551557";
    const result = verifier.verify(replayFor(seed, 30));
    assert.ok(result.ok);
    assert.equal(result.run.seed, seed);
  });

  it("rejects rubbish, tampering and inhuman speed without throwing", () => {
    for (const junk of ["", "hello", "TSR1:2:1:100:", "\u0000\u0001", "x".repeat(100_000)]) {
      assert.equal(verifier.verify(junk).ok, false, JSON.stringify(junk.slice(0, 20)));
    }
    const honest = replayFor("777", 60);
    // Claim the run lasted longer than it did.
    const parts = honest.split(":");
    parts[3] = String(Number(parts[3]) + 600);
    assert.equal(verifier.verify(parts.join(":")).ok, false);
    // A different rules version.
    const otherRules = honest.replace(/^TSR1:\d+:/, "TSR1:999:");
    const rejected = verifier.verify(otherRules);
    assert.ok(!rejected.ok && rejected.error.startsWith("replay is from rules version"));

    const machine = verifier.verify(replayFor("777", 900));
    assert.ok(!machine.ok && machine.error.includes("WPM"), JSON.stringify(machine));
  });

  it("can be called many times", () => {
    const replay = replayFor("777", 60);
    const first = verifier.verify(replay);
    for (let i = 0; i < 50; i++) {
      assert.deepEqual(verifier.verify(replay), first);
    }
  });

  it("was built from the rules version the game has", () => {
    assert.match(replayFor("1", 30), new RegExp(`^TSR1:${verifier.rulesVersion()}:1:`));
  });
});

describe("names", () => {
  it("accepts ordinary names and keeps their capitalisation", () => {
    assert.deepEqual(checkName("  Vlad_91 "), { ok: true, name: "Vlad_91", id: "vlad_91" });
  });

  it("rejects bad shapes, reserved names and abuse", () => {
    const bad = [undefined, 7, "", "ab", "a".repeat(17), "9lives", "_x_", "two words", "naïve", "a-b", "<script>"];
    for (const name of [...bad, "admin", "Type_Slayer", "FuckFace", "sh_it_head", "xNAZIx"]) {
      assert.equal(checkName(name).ok, false, String(name));
    }
  });
});

describe("registering and recovering names", () => {
  it("gives a key and a recovery code, and a name can be taken only once", async () => {
    const { service, store } = makeService();
    const vlad = await service.register("Vlad", "1.1.1.1");
    assert.equal(vlad.name, "Vlad");
    assert.match(vlad.recoveryCode, /^[2-9A-Z]{5}(-[2-9A-Z]{5}){3}$/);
    assert.ok(vlad.key.length >= 40);

    // Different capitalisation is the same name, even from elsewhere.
    await rejects(service.register("vLAD", "2.2.2.2"), 409, "name_taken");
    await rejects(service.register("x", "2.2.2.2"), 400, "invalid_name");

    // Nothing secret is stored in the clear.
    const stored = JSON.stringify(await store.getPlayer("vlad"));
    assert.ok(!stored.includes(vlad.key) && !stored.includes(vlad.recoveryCode));
    assert.equal(await store.findPlayerByKey(hash(vlad.key)), "vlad");
  });

  it("limits how many names one address can claim in a day", async () => {
    const { service } = makeService();
    for (let i = 0; i < REGISTER_LIMIT; i++) {
      await service.register(`player${i}`, "9.9.9.9");
    }
    await rejects(service.register("onemore", "9.9.9.9"), 429, "rate_limited");
    await service.register("onemore", "8.8.8.8");
  });

  it("moves a name to another computer with the recovery code", async () => {
    const { service, store } = makeService();
    const first = await service.register("Vlad", "1.1.1.1");
    // Typed sloppily: lower case, spaces instead of dashes.
    const sloppy = first.recoveryCode.toLowerCase().replaceAll("-", " ");
    const second = await service.recover("VLAD", sloppy, "5.5.5.5");
    assert.equal(second.name, "Vlad");
    assert.notEqual(second.key, first.key);
    // Both computers stay signed in.
    assert.equal(await store.findPlayerByKey(hash(first.key)), "vlad");
    assert.equal(await store.findPlayerByKey(hash(second.key)), "vlad");
  });

  it("gives the same refusal for a wrong code and an unknown name", async () => {
    const { service } = makeService();
    const vlad = await service.register("Vlad", "1.1.1.1");
    const wrong = await rejects(service.recover("Vlad", "AAAAA-BBBBB-CCCCC-DDDDD", "5.5.5.5"), 403, "bad_recovery");
    const unknown = await rejects(service.recover("Nobody", vlad.recoveryCode, "5.5.5.5"), 403, "bad_recovery");
    assert.equal(wrong.message, unknown.message);
    await rejects(service.recover("Vlad", 12345, "5.5.5.5"), 403, "bad_recovery");
  });

  it("limits recovery attempts", async () => {
    const { service } = makeService();
    const vlad = await service.register("Vlad", "1.1.1.1");
    for (let i = 0; i < RECOVER_LIMIT; i++) {
      await rejects(service.recover("Vlad", "AAAAA-BBBBB-CCCCC-DDDDD", "6.6.6.6"), 403, "bad_recovery");
    }
    await rejects(service.recover("Vlad", vlad.recoveryCode, "6.6.6.6"), 429, "rate_limited");
  });

  it("drops the oldest computer when too many are signed in", async () => {
    const { service, store } = makeService();
    const first = await service.register("Vlad", "1.1.1.1");
    let latest = first.key;
    for (let i = 0; i < MAX_KEYS_PER_PLAYER; i++) {
      // A fresh address each time, to stay under the attempt limit.
      latest = (await service.recover("Vlad", first.recoveryCode, `7.7.7.${i}`)).key;
    }
    assert.equal(await store.findPlayerByKey(hash(first.key)), null);
    assert.equal(await store.findPlayerByKey(hash(latest)), "vlad");
    assert.equal((await store.getPlayer("vlad"))?.keyHashes.length, MAX_KEYS_PER_PLAYER);
  });

  it("issues a fresh recovery code that replaces the old one", async () => {
    const { service } = makeService();
    const vlad = await service.register("Vlad", "1.1.1.1");
    const renewed = await service.newRecoveryCode(vlad.key);
    assert.notEqual(renewed.recoveryCode, vlad.recoveryCode);
    await rejects(service.recover("Vlad", vlad.recoveryCode, "5.5.5.5"), 403, "bad_recovery");
    await service.recover("Vlad", renewed.recoveryCode, "5.5.5.5");
    await rejects(service.newRecoveryCode("not-a-real-key-at-all"), 401, "unknown_key");
  });

  it("normalises recovery codes strictly", () => {
    assert.equal(normalizeRecoveryCode("k7qmx 2hdpa-9rtwb-c4efg"), "K7QMX2HDPA9RTWBC4EFG");
    for (const bad of ["", "K7QMX", "K7QMX-2HDPA-9RTWB-C4EF0", "K7QMX-2HDPA-9RTWB-C4EFGG", null, 5]) {
      assert.equal(normalizeRecoveryCode(bad), null, String(bad));
    }
  });
});

describe("the daily run", () => {
  it("is the same for everyone on a day and differs between days and secrets", () => {
    const { service } = makeService();
    const daily = service.daily();
    assert.equal(daily.date, TODAY);
    assert.match(daily.seed, /^\d{1,20}$/);
    assert.equal(daily.rulesVersion, verifier.rulesVersion());
    assert.deepEqual(makeService().service.daily(), daily);
    assert.notEqual(dailySeed(SECRET, "2026-11-30"), daily.seed);
    assert.notEqual(dailySeed("another-secret-entirely", TODAY), daily.seed);
  });

  it("refuses to start with a weak secret", () => {
    assert.throws(() => new Service(new MemoryStore(), verifier, { secret: "short", now: () => new Date() }));
  });
});

describe("submitting runs", () => {
  it("records the score the replay earns, not one the client claims", async () => {
    const { service } = makeService();
    const vlad = await service.register("Vlad", "1.1.1.1");
    const replay = todaysReplay(60);
    const expected = verifier.verify(replay);
    assert.ok(expected.ok);

    const result = await service.submit(vlad.key, TODAY, replay);
    assert.equal(result.score, expected.run.score);
    assert.equal(result.level, expected.run.level);
    assert.equal(result.seconds, Math.round(expected.run.ticks / 60));
    assert.deepEqual(
      { improved: result.improved, best: result.best, rank: result.rank, name: result.name },
      { improved: true, best: expected.run.score, rank: 1, name: "Vlad" },
    );
  });

  it("keeps each player's best and ranks players against each other", async () => {
    const { service } = makeService();
    const slow = await service.register("Slowpoke", "1.1.1.1");
    const fast = await service.register("Speedy", "2.2.2.2");

    const low = await service.submit(slow.key, TODAY, todaysReplay(30));
    assert.equal(low.rank, 1);
    const high = await service.submit(fast.key, TODAY, todaysReplay(90));
    assert.ok(high.score > low.score);
    assert.equal(high.rank, 1);

    // A worse run later does not replace a better one.
    const worse = await service.submit(fast.key, TODAY, todaysReplay(30));
    assert.deepEqual({ improved: worse.improved, best: worse.best, rank: worse.rank }, { improved: false, best: high.score, rank: 1 });

    // A better run does, and can change places.
    const better = await service.submit(slow.key, TODAY, todaysReplay(120));
    assert.ok(better.improved && better.best > high.score);
    assert.equal(better.rank, 1);

    const board = await service.top("daily", undefined, undefined, "speedy");
    assert.deepEqual(
      board.entries.map((e) => [e.rank, e.name]),
      [
        [1, "Slowpoke"],
        [2, "Speedy"],
      ],
    );
    assert.deepEqual([board.me?.rank, board.me?.name, board.me?.score], [2, "Speedy", high.score]);
    assert.equal(board.date, TODAY);
  });

  it("refuses unknown keys, other days and other seeds", async () => {
    const { service } = makeService();
    const vlad = await service.register("Vlad", "1.1.1.1");
    await rejects(service.submit("x".repeat(43), TODAY, todaysReplay(60)), 401, "unknown_key");
    await rejects(service.submit(undefined, TODAY, todaysReplay(60)), 401, "unknown_key");
    await rejects(service.submit(vlad.key, "2026-11-01", todaysReplay(60)), 409, "wrong_day");
    await rejects(service.submit(vlad.key, "2026-12-25", todaysReplay(60)), 409, "wrong_day");
    await rejects(service.submit(vlad.key, "29/11/2026", todaysReplay(60)), 400, "invalid_request");
    await rejects(service.submit(vlad.key, "2026-02-30", todaysReplay(60)), 400, "invalid_request");
    // A perfectly valid run, but of a seed that is not today's.
    await rejects(service.submit(vlad.key, TODAY, replayFor("12345", 70)), 422, "rejected");
    await rejects(service.submit(vlad.key, TODAY, ""), 400, "invalid_request");
    await rejects(service.submit(vlad.key, TODAY, { not: "a string" }), 400, "invalid_request");
    await rejects(service.submit(vlad.key, TODAY, "TSR1:nonsense"), 422, "rejected");
    assert.deepEqual((await service.top("daily", undefined, undefined, undefined)).entries, []);
  });

  it("tells an out-of-date game to update and a bot it is not welcome", async () => {
    const { service } = makeService();
    const vlad = await service.register("Vlad", "1.1.1.1");
    const old = todaysReplay(60).replace(/^TSR1:\d+:/, "TSR1:1:");
    await rejects(service.submit(vlad.key, TODAY, old), 426, "update_required");
    const error = await rejects(service.submit(vlad.key, TODAY, todaysReplay(900)), 422, "rejected");
    assert.match(error.message, /not humanly possible/);
  });

  it("accepts yesterday's run just after midnight, and keeps days apart", async () => {
    let now = new Date(`${TODAY}T23:58:00Z`);
    const { service } = makeService(() => now);
    const vlad = await service.register("Vlad", "1.1.1.1");
    const replay = todaysReplay(60);

    now = new Date("2026-11-30T00:03:00Z");
    assert.equal(service.daily().date, "2026-11-30");
    const late = await service.submit(vlad.key, TODAY, replay);
    assert.equal(late.date, TODAY);
    // It went on the board for the day it was played.
    assert.equal((await service.top("daily", TODAY, undefined, undefined)).entries.length, 1);
    assert.equal((await service.top("daily", undefined, undefined, undefined)).entries.length, 0);
    // ...and the same replay cannot be passed off as the new day's run.
    await rejects(service.submit(vlad.key, "2026-11-30", replay), 422, "rejected");

    now = new Date("2026-12-01T00:03:00Z");
    await rejects(service.submit(vlad.key, TODAY, replay), 409, "wrong_day");
  });

  it("keeps an all-time board of personal bests across days", async () => {
    let now = new Date(`${TODAY}T12:00:00Z`);
    const { service } = makeService(() => now);
    const vlad = await service.register("Vlad", "1.1.1.1");
    const first = await service.submit(vlad.key, TODAY, todaysReplay(90));

    now = new Date("2026-11-30T12:00:00Z");
    const nextSeed = dailySeed(SECRET, "2026-11-30");
    const second = await service.submit(vlad.key, "2026-11-30", replayFor(nextSeed, 30));
    assert.ok(second.score < first.score);
    assert.equal(second.best, second.score, "best is per day");
    assert.equal(second.allTimeBest, first.score);

    const allTime = await service.top("alltime", undefined, undefined, "Vlad");
    assert.equal(allTime.entries.length, 1);
    assert.deepEqual([allTime.entries[0]?.score, allTime.entries[0]?.date, allTime.date], [first.score, TODAY, null]);
    assert.equal(allTime.me?.rank, 1);
  });
});

describe("the top of the board", () => {
  it("validates its arguments", async () => {
    const { service } = makeService();
    await rejects(service.top("weekly", undefined, undefined, undefined), 400, "invalid_request");
    await rejects(service.top("daily", "yesterday", undefined, undefined), 400, "invalid_request");
    for (const limit of ["0", "51", "ten", "2.5", "-1"]) {
      await rejects(service.top("daily", undefined, limit, undefined), 400, "invalid_request");
    }
    const empty = await service.top(undefined, undefined, "50", "nobody_here");
    assert.deepEqual([empty.board, empty.entries, empty.me], ["daily", [], null]);
  });
});

describe("http", () => {
  const request = (method: string, path: string, body?: unknown, query: Record<string, unknown> = {}) => ({
    method,
    path,
    body,
    query,
    ip: "3.3.3.3",
  });

  it("routes a whole session", async () => {
    const { service } = makeService();
    const daily = await handle(service, request("GET", "/v1/daily"));
    assert.equal(daily.status, 200);
    assert.equal(daily.body.date, TODAY);

    const registered = await handle(service, request("POST", "/v1/register", { name: "Vlad" }));
    assert.equal(registered.status, 201);
    const key = registered.body.key as string;

    const taken = await handle(service, request("POST", "/v1/register", { name: "vlad" }));
    assert.deepEqual([taken.status, taken.body.error], [409, "name_taken"]);

    const submitted = await handle(service, request("POST", "/v1/submit", { key, date: TODAY, replay: todaysReplay(60) }));
    assert.equal(submitted.status, 200, JSON.stringify(submitted.body));
    assert.equal(submitted.body.rank, 1);

    const top = await handle(service, request("GET", "/v1/top/", undefined, { limit: "5", name: "Vlad" }));
    assert.equal(top.status, 200);
    assert.equal((top.body.entries as unknown[]).length, 1);
    // Nothing secret leaks onto the public board.
    assert.ok(!JSON.stringify(top.body).includes(key));

    const code = await handle(service, request("POST", "/v1/recovery-code", { key }));
    const recovered = await handle(service, request("POST", "/v1/recover", { name: "Vlad", recoveryCode: code.body.recoveryCode }));
    assert.equal(recovered.status, 200);
  });

  it("answers junk politely", async () => {
    const { service } = makeService();
    for (const junk of [undefined, null, "a string", 42, [], { name: { nested: true } }]) {
      const response = await handle(service, request("POST", "/v1/register", junk));
      assert.deepEqual([response.status, response.body.error], [400, "invalid_name"], JSON.stringify(junk));
      assert.equal((await handle(service, request("POST", "/v1/submit", junk))).status, 401);
    }
    assert.equal((await handle(service, request("GET", "/v1/nope"))).status, 404);
    assert.equal((await handle(service, request("DELETE", "/v1/daily"))).status, 404);
    assert.equal((await handle(service, request("GET", "/v1/top", undefined, { limit: ["1", "2"] }))).status, 200);
  });
});
