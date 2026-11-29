//! Error types for the core crate.

use std::fmt;

use crate::words::Difficulty;

/// Why a single word in a word list was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvalidWord {
    /// The word contains something other than the letters a-z.
    NonAlphabetic,
    /// The word is shorter than [`crate::words::MIN_WORD_LEN`].
    TooShort,
    /// The word is longer than [`crate::words::MAX_WORD_LEN`].
    TooLong,
}

impl fmt::Display for InvalidWord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            InvalidWord::NonAlphabetic => "only the letters a-z are allowed",
            InvalidWord::TooShort => "word is too short",
            InvalidWord::TooLong => "word is too long",
        };
        f.write_str(text)
    }
}

/// A problem found while parsing a word list.
///
/// Line numbers are 1-based and refer to the text handed to
/// [`crate::words::WordBank::parse`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WordListError {
    /// A word appeared before any `[tier]` header.
    WordOutsideSection { line: usize, word: String },
    /// A line started with `[` but was not a well-formed `[name]` header.
    MalformedHeader { line: usize, text: String },
    /// A header named a tier that does not exist.
    UnknownSection { line: usize, name: String },
    /// A word failed validation.
    InvalidWord {
        line: usize,
        word: String,
        reason: InvalidWord,
    },
    /// The same word was listed twice (in any tier).
    DuplicateWord {
        line: usize,
        first_line: usize,
        word: String,
    },
    /// A tier ended up with no words at all.
    EmptyTier { tier: Difficulty },
    /// No medical words were given and every built-in one is already used as
    /// an enemy word.
    NoMedicalWords,
}

impl WordListError {
    /// The 1-based line the error points at, when it points at one.
    pub fn line(&self) -> Option<usize> {
        match self {
            WordListError::WordOutsideSection { line, .. }
            | WordListError::MalformedHeader { line, .. }
            | WordListError::UnknownSection { line, .. }
            | WordListError::InvalidWord { line, .. }
            | WordListError::DuplicateWord { line, .. } => Some(*line),
            WordListError::EmptyTier { .. } | WordListError::NoMedicalWords => None,
        }
    }
}

impl fmt::Display for WordListError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WordListError::WordOutsideSection { line, word } => write!(
                f,
                "line {line}: word \"{word}\" appears before any [easy], [medium], [hard] or [medical] header"
            ),
            WordListError::MalformedHeader { line, text } => write!(
                f,
                "line {line}: malformed header \"{text}\" (expected e.g. [easy])"
            ),
            WordListError::UnknownSection { line, name } => write!(
                f,
                "line {line}: unknown section \"{name}\" (expected easy, medium, hard or medical)"
            ),
            WordListError::InvalidWord { line, word, reason } => {
                write!(f, "line {line}: invalid word \"{word}\": {reason}")
            }
            WordListError::DuplicateWord {
                line,
                first_line,
                word,
            } => write!(
                f,
                "line {line}: duplicate word \"{word}\" (first seen on line {first_line})"
            ),
            WordListError::EmptyTier { tier } => {
                write!(f, "the [{}] tier has no words", tier.name())
            }
            WordListError::NoMedicalWords => {
                write!(f, "no [medical] words are left: add a [medical] section")
            }
        }
    }
}

impl std::error::Error for WordListError {}
