// What the service needs from a database, and an in-memory version of it for
// tests and local development. The Firestore version is in firestore-store.ts.

export interface PlayerRecord {
  /** Name as the player typed it. */
  name: string;
  recoveryHash: string;
  /** Hashes of the keys that may post as this player, oldest first. */
  keyHashes: string[];
  createdAt: number;
}

export interface ScoreRecord {
  /** Display name. */
  name: string;
  score: number;
  level: number;
  /** Run length in seconds. */
  seconds: number;
  wpm: number;
  accuracy: number;
  kills: number;
  bosses: number;
  /** For the all-time board: the day the run was played. */
  date: string;
  submittedAt: number;
}

/** Which board a score lives on: one per day, plus one of personal bests. */
export type Board = { kind: "daily"; date: string } | { kind: "alltime" };

export interface Store {
  /** Creates a player. False (and nothing written) if the id is taken. */
  createPlayer(id: string, player: PlayerRecord, keyHash: string): Promise<boolean>;
  getPlayer(id: string): Promise<PlayerRecord | null>;
  /** The id of the player a key belongs to, if any. */
  findPlayerByKey(keyHash: string): Promise<string | null>;
  /**
   * Replaces a player's recovery hash and key list, creating and deleting
   * key lookups to match. All in one atomic step.
   */
  updatePlayerSecrets(id: string, recoveryHash: string, keyHashes: string[]): Promise<void>;
  /** Stores the score if the player has none on that board or a lower one. */
  putScoreIfBetter(board: Board, id: string, score: ScoreRecord): Promise<{ improved: boolean; best: ScoreRecord }>;
  getScore(board: Board, id: string): Promise<ScoreRecord | null>;
  /** Highest first. */
  topScores(board: Board, limit: number): Promise<ScoreRecord[]>;
  /** How many entries on the board beat this score. Rank is this plus one. */
  countBetter(board: Board, score: number): Promise<number>;
  /**
   * Adds one to a counter and reports whether it is still within `limit`.
   * Counters are named per day by the caller, so they need no reset.
   */
  hit(counter: string, limit: number): Promise<boolean>;
}

function boardKey(board: Board): string {
  return board.kind === "daily" ? `daily:${board.date}` : "alltime";
}

export class MemoryStore implements Store {
  private readonly players = new Map<string, PlayerRecord>();
  private readonly keys = new Map<string, string>();
  private readonly boards = new Map<string, Map<string, ScoreRecord>>();
  private readonly counters = new Map<string, number>();

  async createPlayer(id: string, player: PlayerRecord, keyHash: string): Promise<boolean> {
    if (this.players.has(id)) {
      return false;
    }
    this.players.set(id, structuredClone(player));
    this.keys.set(keyHash, id);
    return true;
  }

  async getPlayer(id: string): Promise<PlayerRecord | null> {
    const player = this.players.get(id);
    return player ? structuredClone(player) : null;
  }

  async findPlayerByKey(keyHash: string): Promise<string | null> {
    return this.keys.get(keyHash) ?? null;
  }

  async updatePlayerSecrets(id: string, recoveryHash: string, keyHashes: string[]): Promise<void> {
    const player = this.players.get(id);
    if (!player) {
      return;
    }
    for (const old of player.keyHashes) {
      if (!keyHashes.includes(old)) {
        this.keys.delete(old);
      }
    }
    for (const keyHash of keyHashes) {
      this.keys.set(keyHash, id);
    }
    player.recoveryHash = recoveryHash;
    player.keyHashes = [...keyHashes];
  }

  private board(board: Board): Map<string, ScoreRecord> {
    const key = boardKey(board);
    let scores = this.boards.get(key);
    if (!scores) {
      scores = new Map();
      this.boards.set(key, scores);
    }
    return scores;
  }

  async putScoreIfBetter(board: Board, id: string, score: ScoreRecord) {
    const scores = this.board(board);
    const current = scores.get(id);
    if (current && current.score >= score.score) {
      return { improved: false, best: structuredClone(current) };
    }
    scores.set(id, structuredClone(score));
    return { improved: true, best: structuredClone(score) };
  }

  async getScore(board: Board, id: string): Promise<ScoreRecord | null> {
    const score = this.board(board).get(id);
    return score ? structuredClone(score) : null;
  }

  async topScores(board: Board, limit: number): Promise<ScoreRecord[]> {
    return [...this.board(board).values()]
      .sort((a, b) => b.score - a.score || a.submittedAt - b.submittedAt)
      .slice(0, limit)
      .map((score) => structuredClone(score));
  }

  async countBetter(board: Board, score: number): Promise<number> {
    let better = 0;
    for (const entry of this.board(board).values()) {
      if (entry.score > score) {
        better++;
      }
    }
    return better;
  }

  async hit(counter: string, limit: number): Promise<boolean> {
    const count = (this.counters.get(counter) ?? 0) + 1;
    this.counters.set(counter, count);
    return count <= limit;
  }
}
