// Runs the real game rules (typeslayer-core compiled to WebAssembly) to work
// out what a submitted replay actually scored.

import { readFileSync } from "node:fs";

export interface VerifiedRun {
  /** Decimal string: a u64 does not fit a JavaScript number. */
  seed: string;
  score: number;
  level: number;
  wpm: number;
  accuracy: number;
  kills: number;
  bosses: number;
  maxCombo: number;
  ticks: number;
}

export type VerifyResult = { ok: true; run: VerifiedRun } | { ok: false; error: string };

interface Exports {
  memory: WebAssembly.Memory;
  ts_rules_version(): number;
  ts_alloc(len: number): number;
  ts_free(ptr: number, len: number): void;
  ts_verify(ptr: number, len: number): bigint;
}

/** Replays longer than this are refused before the module is even called. */
export const MAX_REPLAY_BYTES = 64 * 1024;

export class Verifier {
  private readonly exports: Exports;

  constructor(wasm: Uint8Array) {
    const module = new WebAssembly.Module(wasm as BufferSource);
    // The module has no imports: it cannot touch files, network or clock.
    const instance = new WebAssembly.Instance(module, {});
    this.exports = instance.exports as unknown as Exports;
  }

  /** Loads the module that `server/build-wasm.sh` puts next to the code. */
  static load(): Verifier {
    return new Verifier(readFileSync(new URL("../wasm/verifier.wasm", import.meta.url)));
  }

  /** The RULES_VERSION of the game this module was built from. */
  rulesVersion(): number {
    return this.exports.ts_rules_version();
  }

  verify(replay: string): VerifyResult {
    const input = new TextEncoder().encode(replay);
    if (input.length === 0 || input.length > MAX_REPLAY_BYTES) {
      return { ok: false, error: "replay is empty or too large" };
    }
    const { ts_alloc, ts_free, ts_verify, memory } = this.exports;
    const inputPtr = ts_alloc(input.length);
    if (inputPtr === 0) {
      return { ok: false, error: "verifier could not allocate memory" };
    }
    let json: string;
    try {
      new Uint8Array(memory.buffer, inputPtr, input.length).set(input);
      const packed = ts_verify(inputPtr, input.length);
      const outputPtr = Number(packed >> 32n);
      const outputLen = Number(packed & 0xffff_ffffn);
      if (outputPtr === 0 || outputLen === 0) {
        return { ok: false, error: "verifier returned nothing" };
      }
      // Re-read memory.buffer: it is replaced if the module grew its memory.
      json = new TextDecoder().decode(new Uint8Array(memory.buffer, outputPtr, outputLen));
      ts_free(outputPtr, outputLen);
    } finally {
      ts_free(inputPtr, input.length);
    }

    const parsed = JSON.parse(json) as { ok: boolean; error?: string } & Partial<VerifiedRun>;
    if (!parsed.ok) {
      return { ok: false, error: parsed.error ?? "replay rejected" };
    }
    const { seed, score, level, wpm, accuracy, kills, bosses, maxCombo, ticks } = parsed;
    const numbers = [score, level, wpm, accuracy, kills, bosses, maxCombo, ticks];
    if (typeof seed !== "string" || !numbers.every((n) => Number.isSafeInteger(n) && (n as number) >= 0)) {
      return { ok: false, error: "verifier returned a malformed result" };
    }
    return {
      ok: true,
      run: {
        seed,
        score: score!,
        level: level!,
        wpm: wpm!,
        accuracy: accuracy!,
        kills: kills!,
        bosses: bosses!,
        maxCombo: maxCombo!,
        ticks: ticks!,
      },
    };
  }
}
