// What every Store must do. Run against the in-memory store in the normal
// tests and against real Firestore in the emulator, so the two cannot drift.

import assert from "node:assert/strict";
import { describe, it } from "node:test";

import type { PlayerRecord, ScoreRecord, Store } from "./store.ts";

function player(name: string, keyHash: string): PlayerRecord {
  return { name, recoveryHash: `recovery-of-${name}`, keyHashes: [keyHash], createdAt: 1 };
}

function score(name: string, points: number, submittedAt = points): ScoreRecord {
  return { name, score: points, level: 3, seconds: 90, wpm: 50, accuracy: 96, kills: 20, bosses: 0, date: "2026-11-29", submittedAt };
}

/** `fresh` must return a store with nothing in it. */
export function storeContract(label: string, fresh: () => Promise<Store>): void {
  describe(`${label}: players and keys`, () => {
    it("creates a player once and finds them by key", async () => {
      const store = await fresh();
      assert.equal(await store.createPlayer("vlad", player("Vlad", "k1"), "k1"), true);
      assert.equal(await store.createPlayer("vlad", player("VLAD", "k2"), "k2"), false);
      assert.deepEqual(await store.getPlayer("vlad"), player("Vlad", "k1"));
      assert.equal(await store.findPlayerByKey("k1"), "vlad");
      assert.equal(await store.findPlayerByKey("k2"), null, "a refused registration leaves no key behind");
      assert.equal(await store.getPlayer("nobody"), null);
    });

    it("gives a name to exactly one of many simultaneous claims", async () => {
      const store = await fresh();
      const claims = await Promise.all(
        Array.from({ length: 8 }, (_, i) => store.createPlayer("popular", player(`Popular${i}`, `key${i}`), `key${i}`)),
      );
      assert.equal(claims.filter(Boolean).length, 1);
      const winner = claims.indexOf(true);
      assert.equal((await store.getPlayer("popular"))?.name, `Popular${winner}`);
      for (let i = 0; i < 8; i++) {
        assert.equal(await store.findPlayerByKey(`key${i}`), i === winner ? "popular" : null);
      }
    });

    it("replaces secrets, adding and removing key lookups", async () => {
      const store = await fresh();
      await store.createPlayer("vlad", player("Vlad", "k1"), "k1");
      await store.updatePlayerSecrets("vlad", "new-recovery", ["k1", "k2"]);
      assert.equal(await store.findPlayerByKey("k2"), "vlad");
      await store.updatePlayerSecrets("vlad", "new-recovery", ["k2", "k3"]);
      assert.equal(await store.findPlayerByKey("k1"), null);
      assert.equal(await store.findPlayerByKey("k3"), "vlad");
      const updated = await store.getPlayer("vlad");
      assert.deepEqual([updated?.recoveryHash, updated?.keyHashes, updated?.name], ["new-recovery", ["k2", "k3"], "Vlad"]);
      // Updating someone who does not exist is a no-op, not a crash.
      await store.updatePlayerSecrets("ghost", "x", ["k9"]);
      assert.equal(await store.getPlayer("ghost"), null);
    });
  });

  describe(`${label}: scores`, () => {
    const today = { kind: "daily", date: "2026-11-29" } as const;
    const tomorrow = { kind: "daily", date: "2026-11-30" } as const;
    const allTime = { kind: "alltime" } as const;

    it("keeps only a player's best score on a board", async () => {
      const store = await fresh();
      assert.deepEqual(await store.putScoreIfBetter(today, "vlad", score("Vlad", 500)), { improved: true, best: score("Vlad", 500) });
      assert.deepEqual(await store.putScoreIfBetter(today, "vlad", score("Vlad", 300)), { improved: false, best: score("Vlad", 500) });
      // An equal score does not displace the earlier one.
      assert.equal((await store.putScoreIfBetter(today, "vlad", score("Vlad", 500, 999))).improved, false);
      assert.equal((await store.putScoreIfBetter(today, "vlad", score("Vlad", 800))).improved, true);
      assert.deepEqual(await store.getScore(today, "vlad"), score("Vlad", 800));
      assert.equal(await store.getScore(today, "nobody"), null);
    });

    it("keeps boards apart", async () => {
      const store = await fresh();
      await store.putScoreIfBetter(today, "vlad", score("Vlad", 500));
      await store.putScoreIfBetter(allTime, "vlad", score("Vlad", 500));
      await store.putScoreIfBetter(tomorrow, "vlad", score("Vlad", 100));
      assert.equal((await store.getScore(today, "vlad"))?.score, 500);
      assert.equal((await store.getScore(tomorrow, "vlad"))?.score, 100);
      assert.equal((await store.topScores(allTime, 10)).length, 1);
      assert.equal(await store.countBetter(tomorrow, 50), 1);
      assert.equal(await store.countBetter(today, 500), 0);
    });

    it("lists the top in order and counts who is ahead", async () => {
      const store = await fresh();
      const points = [300, 900, 100, 700, 500];
      for (const [index, value] of points.entries()) {
        await store.putScoreIfBetter(today, `p${index}`, score(`P${index}`, value));
      }
      assert.deepEqual((await store.topScores(today, 3)).map((s) => s.score), [900, 700, 500]);
      assert.deepEqual((await store.topScores(today, 50)).map((s) => s.name), ["P1", "P3", "P4", "P0", "P2"]);
      assert.equal(await store.countBetter(today, 500), 2);
      assert.equal(await store.countBetter(today, 900), 0);
      assert.equal(await store.countBetter(today, 0), 5);
      assert.deepEqual(await store.topScores(tomorrow, 10), []);
    });

    it("settles simultaneous submissions on the highest", async () => {
      const store = await fresh();
      await Promise.all([400, 900, 200, 700].map((value) => store.putScoreIfBetter(today, "vlad", score("Vlad", value))));
      assert.equal((await store.getScore(today, "vlad"))?.score, 900);
    });
  });

  describe(`${label}: counters`, () => {
    it("allows up to the limit, per counter", async () => {
      const store = await fresh();
      assert.deepEqual([await store.hit("a", 2), await store.hit("a", 2), await store.hit("a", 2)], [true, true, false]);
      assert.equal(await store.hit("b", 2), true);
    });

    it("does not lose simultaneous hits", async () => {
      const store = await fresh();
      const results = await Promise.all(Array.from({ length: 10 }, () => store.hit("burst", 4)));
      assert.equal(results.filter(Boolean).length, 4);
    });
  });
}
