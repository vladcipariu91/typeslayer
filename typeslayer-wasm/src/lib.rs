//! The replay verifier, packaged so a JavaScript host can call it.
//!
//! The leaderboard server runs on Node, not Rust. Rather than rewrite the game
//! rules in a second language (and watch the two drift apart), this crate
//! compiles the real `typeslayer-core` to WebAssembly and exposes one
//! operation: take a replay as text, give back what the run really scored.
//!
//! There are no imports and no dependencies beyond the core, so the host only
//! needs `WebAssembly.instantiate`. Strings cross the boundary as UTF-8 in
//! the module's linear memory:
//!
//! 1. `ts_alloc(len)` returns a pointer; the host writes the replay there.
//! 2. `ts_verify(ptr, len)` returns a packed `(pointer << 32) | length` of a
//!    JSON result, which the host reads.
//! 3. The host frees both buffers with `ts_free(ptr, len)`.

use std::fmt::Write;

use typeslayer_core::balance::RULES_VERSION;
use typeslayer_core::{Replay, WordBank, replay};

/// Verifies a replay and describes the outcome as JSON.
///
/// On success: `{"ok":true,"seed":"<decimal>","score":N,"level":N,"wpm":N,
/// "accuracy":N,"kills":N,"bosses":N,"maxCombo":N,"ticks":N}`. The seed is a
/// string because it does not fit a JavaScript number. On failure:
/// `{"ok":false,"error":"<why>"}`.
pub fn verify_json(replay_text: &str) -> String {
    match verify(replay_text) {
        Ok(json) => json,
        Err(reason) => format!("{{\"ok\":false,\"error\":\"{}\"}}", escape(&reason)),
    }
}

fn verify(replay_text: &str) -> Result<String, String> {
    let bank = WordBank::builtin().map_err(|error| format!("word list: {error}"))?;
    let replay = Replay::decode(replay_text.trim()).map_err(|error| error.to_string())?;
    let verified = replay::verify(&bank, &replay).map_err(|error| error.to_string())?;
    let stats = verified.stats;

    let mut json = String::from("{\"ok\":true");
    // Writing to a String cannot fail.
    let _ = write!(
        json,
        ",\"seed\":\"{}\",\"score\":{},\"level\":{},\"wpm\":{},\"accuracy\":{},\"kills\":{},\"bosses\":{},\"maxCombo\":{},\"ticks\":{}}}",
        replay.seed,
        stats.score,
        verified.level,
        stats.wpm().round().clamp(0.0, 9999.0) as u32,
        (stats.accuracy() * 100.0).round().clamp(0.0, 100.0) as u32,
        stats.kills,
        stats.bosses_killed,
        stats.max_combo,
        replay.ticks,
    );
    Ok(json)
}

/// Escapes a string for use inside JSON double quotes.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if u32::from(c) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out
}

/// The rules version this module verifies. The server reports it to clients
/// so an out-of-date game can say "please update" instead of failing oddly.
#[unsafe(no_mangle)]
pub extern "C" fn ts_rules_version() -> u32 {
    RULES_VERSION
}

/// Allocates `len` bytes for the host to write into. Returns null for a zero
/// or absurd length.
#[unsafe(no_mangle)]
pub extern "C" fn ts_alloc(len: usize) -> *mut u8 {
    if len == 0 || len > MAX_BUFFER {
        return std::ptr::null_mut();
    }
    let mut buffer = vec![0u8; len].into_boxed_slice();
    let pointer = buffer.as_mut_ptr();
    std::mem::forget(buffer);
    pointer
}

/// Frees a buffer obtained from [`ts_alloc`] or returned by [`ts_verify`].
///
/// # Safety
///
/// `ptr` and `len` must be exactly a pointer and length this module handed
/// out, and the buffer must not have been freed already.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ts_free(ptr: *mut u8, len: usize) {
    if ptr.is_null() || len == 0 {
        return;
    }
    // SAFETY: per the contract above this is a live boxed slice of `len`
    // bytes created by this module.
    drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(ptr, len)) });
}

/// Verifies the replay stored at `ptr..ptr + len` and returns the JSON result
/// as `(pointer << 32) | length`. Returns 0 if the input cannot be read.
///
/// # Safety
///
/// `ptr` must point to `len` readable bytes, normally a buffer from
/// [`ts_alloc`] that the host has filled.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ts_verify(ptr: *const u8, len: usize) -> u64 {
    if ptr.is_null() || len == 0 || len > MAX_BUFFER {
        return 0;
    }
    // SAFETY: per the contract above these bytes are readable for `len`.
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
    let json = match std::str::from_utf8(bytes) {
        Ok(text) => verify_json(text),
        Err(_) => String::from("{\"ok\":false,\"error\":\"replay is not UTF-8 text\"}"),
    };
    let result = json.into_bytes().into_boxed_slice();
    let length = result.len() as u64;
    let pointer = Box::into_raw(result) as *mut u8 as usize as u64;
    (pointer << 32) | length
}

/// Largest buffer the module will allocate or read: far above any replay.
const MAX_BUFFER: usize = 1 << 20;

#[cfg(test)]
mod tests {
    use typeslayer_core::balance::TICK_SECONDS;
    use typeslayer_core::sim::{Bot, BotProfile};
    use typeslayer_core::{Game, Phase};

    use super::*;

    fn finished_run(seed: u64, wpm: f32) -> Game {
        let bank = WordBank::builtin().expect("built-in word list");
        let mut game = Game::new(bank, seed);
        let mut bot = Bot::new(BotProfile::new(wpm, 0.96), seed + 1);
        while game.phase() == Phase::Playing {
            bot.act(&mut game, TICK_SECONDS);
            game.tick();
        }
        game
    }

    #[test]
    fn a_real_run_verifies_to_its_own_score() {
        let game = finished_run(18_446_744_073_709_551_000, 100.0);
        let text = game.replay().expect("complete record").encode();
        let json = verify_json(&text);
        assert!(json.starts_with("{\"ok\":true,"), "{json}");
        assert!(json.contains("\"seed\":\"18446744073709551000\""), "{json}");
        assert!(
            json.contains(&format!("\"score\":{},", game.stats().score)),
            "{json}"
        );
        assert!(
            json.contains(&format!("\"level\":{},", game.level())),
            "{json}"
        );
        assert!(
            json.contains(&format!("\"ticks\":{}}}", game.ticks())),
            "{json}"
        );
        // Surrounding whitespace from a transport layer is tolerated.
        assert_eq!(verify_json(&format!("  {text}\n")), json);
    }

    #[test]
    fn rejections_are_json_too() {
        assert_eq!(
            verify_json("garbage"),
            "{\"ok\":false,\"error\":\"not a valid replay (byte 0: unknown format)\"}"
        );
        let unfinished = verify_json(&format!("TSR1:{RULES_VERSION}:5:100:"));
        assert!(
            unfinished.contains("ends before the run does"),
            "{unfinished}"
        );
    }

    #[test]
    fn escaping_covers_quotes_backslashes_and_control_characters() {
        assert_eq!(escape("a\"b\\c\nd\u{1}"), "a\\\"b\\\\c\\u000ad\\u0001");
        assert_eq!(escape("plain \u{e9}"), "plain \u{e9}");
    }

    #[test]
    fn the_c_interface_round_trips_through_raw_memory() {
        let text = finished_run(11, 30.0)
            .replay()
            .expect("complete record")
            .encode();
        let input = ts_alloc(text.len());
        assert!(!input.is_null());
        // SAFETY: `input` is a fresh buffer of exactly `text.len()` bytes.
        unsafe { std::ptr::copy_nonoverlapping(text.as_ptr(), input, text.len()) };
        // SAFETY: `input` holds `text.len()` initialised bytes.
        let packed = unsafe { ts_verify(input, text.len()) };
        assert_ne!(packed, 0);

        // The packing assumes 32-bit pointers, as on wasm32. On a 64-bit test
        // host the high half is truncated, so only the length is checked here;
        // the Node tests exercise the real thing.
        let length = (packed & 0xffff_ffff) as usize;
        assert_eq!(length, verify_json(&text).len());
        // SAFETY: `input` came from `ts_alloc` with this length.
        unsafe { ts_free(input, text.len()) };

        assert!(ts_alloc(0).is_null());
        assert!(ts_alloc(MAX_BUFFER + 1).is_null());
        // SAFETY: null and zero-length are explicitly allowed.
        unsafe {
            assert_eq!(ts_verify(std::ptr::null(), 10), 0);
            ts_free(std::ptr::null_mut(), 10);
        }
        assert_eq!(ts_rules_version(), RULES_VERSION);
    }
}
