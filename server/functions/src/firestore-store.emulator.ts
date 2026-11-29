// Runs the Store contract, and one whole leaderboard session, against the
// Firestore emulator. Not part of `npm test` because it needs Java and the
// emulator:
//
//   npm run test:firestore

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { describe, it } from "node:test";

import { initializeApp } from "firebase-admin/app";
import { getFirestore } from "firebase-admin/firestore";

import { dailySeed } from "./codes.ts";
import { FirestoreStore } from "./firestore-store.ts";
import { Service } from "./service.ts";
import { storeContract } from "./store-contract.ts";
import { Verifier } from "./verifier.ts";

assert.ok(process.env.FIRESTORE_EMULATOR_HOST, "run this through `npm run test:firestore`");

const PROJECT = "demo-typeslayer";
initializeApp({ projectId: PROJECT });
const db = getFirestore();

async function wipe(): Promise<void> {
  const response = await fetch(
    `http://${process.env.FIRESTORE_EMULATOR_HOST}/emulator/v1/projects/${PROJECT}/databases/(default)/documents`,
    { method: "DELETE" },
  );
  assert.equal(response.status, 200);
}

storeContract("firestore", async () => {
  await wipe();
  return new FirestoreStore(db);
});

describe("firestore: a whole session", () => {
  it("registers, submits real replays and ranks", async () => {
    await wipe();
    const repo = new URL("../../../", import.meta.url).pathname;
    const secret = "an-emulator-secret-of-decent-length";
    const today = "2026-11-29";
    const service = new Service(new FirestoreStore(db), Verifier.load(), {
      secret,
      now: () => new Date(`${today}T12:00:00Z`),
    });
    const replay = (wpm: number) =>
      execFileSync(`${repo}target/release/examples/bot_replay`, [dailySeed(secret, today), String(wpm)], {
        encoding: "utf8",
      }).trim();

    const slow = await service.register("Slowpoke", "1.1.1.1");
    const fast = await service.register("Speedy", "2.2.2.2");
    await assert.rejects(service.register("SPEEDY", "3.3.3.3"), /already taken/);

    const low = await service.submit(slow.key, today, replay(30));
    const high = await service.submit(fast.key, today, replay(90));
    assert.deepEqual([low.rank, high.rank], [1, 1]);
    assert.ok(high.score > low.score);

    const board = await service.top("daily", today, "10", "slowpoke");
    assert.deepEqual(
      board.entries.map((entry) => [entry.rank, entry.name, entry.score]),
      [
        [1, "Speedy", high.score],
        [2, "Slowpoke", low.score],
      ],
    );
    assert.equal(board.me?.rank, 2);
    assert.equal((await service.top("alltime", undefined, undefined, undefined)).entries.length, 2);

    const moved = await service.recover("speedy", fast.recoveryCode, "4.4.4.4");
    const again = await service.submit(moved.key, today, replay(30));
    assert.deepEqual([again.improved, again.best], [false, high.score]);
  });
});
