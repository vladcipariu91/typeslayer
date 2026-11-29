// The Store backed by Cloud Firestore.
//
// Layout:
//   players/{id}                 name, recoveryHash, keyHashes, createdAt
//   keys/{keyHash}               player (id)
//   days/{date}/scores/{id}      one best score per player per day
//   alltime/{id}                 one best score per player ever
//   limits/{counter}             count, expiresAt

import { type CollectionReference, type DocumentReference, type Firestore, Timestamp } from "firebase-admin/firestore";

import type { Board, PlayerRecord, ScoreRecord, Store } from "./store.ts";

/** Counters are per day; this lets a Firestore TTL policy clear them out. */
const COUNTER_LIFETIME_MS = 3 * 24 * 60 * 60 * 1000;

export class FirestoreStore implements Store {
  private readonly db: Firestore;

  constructor(db: Firestore) {
    this.db = db;
  }

  private scores(board: Board): CollectionReference {
    return board.kind === "daily"
      ? this.db.collection("days").doc(board.date).collection("scores")
      : this.db.collection("alltime");
  }

  private player(id: string): DocumentReference {
    return this.db.collection("players").doc(id);
  }

  private key(keyHash: string): DocumentReference {
    return this.db.collection("keys").doc(keyHash);
  }

  async createPlayer(id: string, player: PlayerRecord, keyHash: string): Promise<boolean> {
    return this.db.runTransaction(async (tx) => {
      if ((await tx.get(this.player(id))).exists) {
        return false;
      }
      tx.create(this.player(id), player);
      tx.set(this.key(keyHash), { player: id });
      return true;
    });
  }

  async getPlayer(id: string): Promise<PlayerRecord | null> {
    const snapshot = await this.player(id).get();
    return snapshot.exists ? (snapshot.data() as PlayerRecord) : null;
  }

  async findPlayerByKey(keyHash: string): Promise<string | null> {
    const snapshot = await this.key(keyHash).get();
    const player = snapshot.get("player") as unknown;
    return typeof player === "string" ? player : null;
  }

  async updatePlayerSecrets(id: string, recoveryHash: string, keyHashes: string[]): Promise<void> {
    await this.db.runTransaction(async (tx) => {
      const snapshot = await tx.get(this.player(id));
      if (!snapshot.exists) {
        return;
      }
      const current = snapshot.data() as PlayerRecord;
      for (const old of current.keyHashes) {
        if (!keyHashes.includes(old)) {
          tx.delete(this.key(old));
        }
      }
      for (const keyHash of keyHashes) {
        tx.set(this.key(keyHash), { player: id });
      }
      tx.update(this.player(id), { recoveryHash, keyHashes });
    });
  }

  async putScoreIfBetter(board: Board, id: string, score: ScoreRecord) {
    const ref = this.scores(board).doc(id);
    return this.db.runTransaction(async (tx) => {
      const snapshot = await tx.get(ref);
      if (snapshot.exists) {
        const current = snapshot.data() as ScoreRecord;
        if (current.score >= score.score) {
          return { improved: false, best: current };
        }
      }
      tx.set(ref, score);
      return { improved: true, best: score };
    });
  }

  async getScore(board: Board, id: string): Promise<ScoreRecord | null> {
    const snapshot = await this.scores(board).doc(id).get();
    return snapshot.exists ? (snapshot.data() as ScoreRecord) : null;
  }

  async topScores(board: Board, limit: number): Promise<ScoreRecord[]> {
    const snapshot = await this.scores(board).orderBy("score", "desc").limit(limit).get();
    return snapshot.docs.map((doc) => doc.data() as ScoreRecord);
  }

  async countBetter(board: Board, score: number): Promise<number> {
    const snapshot = await this.scores(board).where("score", ">", score).count().get();
    return snapshot.data().count;
  }

  async hit(counter: string, limit: number): Promise<boolean> {
    const ref = this.db.collection("limits").doc(counter);
    return this.db.runTransaction(async (tx) => {
      const snapshot = await tx.get(ref);
      const count = ((snapshot.get("count") as number | undefined) ?? 0) + 1;
      tx.set(ref, { count, expiresAt: Timestamp.fromMillis(Date.now() + COUNTER_LIFETIME_MS) });
      return count <= limit;
    });
  }
}
