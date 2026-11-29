//! Word lists grouped by difficulty.
//!
//! The built-in list is embedded at compile time. A frontend may read an
//! override file and hand its contents to [`WordBank::parse`]; the core itself
//! never touches the filesystem.

use std::collections::HashMap;

use crate::error::{InvalidWord, WordListError};

/// Shortest word accepted in a word list.
pub const MIN_WORD_LEN: usize = 2;
/// Longest word accepted in a word list.
pub const MAX_WORD_LEN: usize = 24;

const BUILTIN_WORDS: &str = include_str!("../data/words.txt");

/// A word difficulty tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Difficulty {
    Easy,
    Medium,
    Hard,
}

impl Difficulty {
    /// Every tier, easiest first.
    pub const ALL: [Difficulty; 3] = [Difficulty::Easy, Difficulty::Medium, Difficulty::Hard];

    /// The name used in word-list headers.
    pub fn name(self) -> &'static str {
        match self {
            Difficulty::Easy => "easy",
            Difficulty::Medium => "medium",
            Difficulty::Hard => "hard",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        Difficulty::ALL
            .into_iter()
            .find(|tier| tier.name().eq_ignore_ascii_case(name))
    }
}

/// A section of a word list: one of the enemy tiers, or the medical words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Tier(Difficulty),
    Medical,
}

/// Name of the header that starts the medical words.
const MEDICAL: &str = "medical";

/// A validated set of words, with at least one word in every tier and at
/// least one medical word.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WordBank {
    easy: Vec<String>,
    medium: Vec<String>,
    hard: Vec<String>,
    medical: Vec<String>,
}

impl WordBank {
    /// The word list that ships with the game.
    ///
    /// Returns an error only if the embedded file is itself malformed, which
    /// the test suite rules out.
    pub fn builtin() -> Result<Self, WordListError> {
        Self::parse(BUILTIN_WORDS)
    }

    /// Parses a word list.
    ///
    /// Format: a `[easy]`, `[medium]`, `[hard]` or `[medical]` header starts
    /// a section, words are separated by whitespace, and `#` starts a comment
    /// that runs to the end of the line. Words are lower-cased; only a-z is
    /// allowed. Every enemy tier must end up with at least one word and no
    /// word may repeat anywhere in the file.
    ///
    /// `[medical]` is optional: a list without it gets the built-in medical
    /// words, minus any it already uses for enemies.
    pub fn parse(text: &str) -> Result<Self, WordListError> {
        let mut bank = Self::parse_sections(text)?;
        if bank.medical.is_empty() {
            let defaults = Self::parse_sections(BUILTIN_WORDS)?.medical;
            bank.medical = defaults
                .into_iter()
                .filter(|word| {
                    !Difficulty::ALL
                        .iter()
                        .any(|tier| bank.words(*tier).contains(word))
                })
                .collect();
        }
        if bank.medical.is_empty() {
            return Err(WordListError::NoMedicalWords);
        }
        Ok(bank)
    }

    fn parse_sections(text: &str) -> Result<Self, WordListError> {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let mut bank = WordBank {
            easy: Vec::new(),
            medium: Vec::new(),
            hard: Vec::new(),
            medical: Vec::new(),
        };
        let mut seen: HashMap<String, usize> = HashMap::new();
        let mut current: Option<Section> = None;

        for (index, raw) in text.lines().enumerate() {
            let line = index + 1;
            let content = raw.split('#').next().unwrap_or("").trim();
            if content.is_empty() {
                continue;
            }

            if content.starts_with('[') {
                current = Some(parse_header(content, line)?);
                continue;
            }

            for token in content.split_whitespace() {
                let word = validate_word(token, line)?;
                let Some(section) = current else {
                    return Err(WordListError::WordOutsideSection { line, word });
                };
                if let Some(&first_line) = seen.get(&word) {
                    return Err(WordListError::DuplicateWord {
                        line,
                        first_line,
                        word,
                    });
                }
                seen.insert(word.clone(), line);
                match section {
                    Section::Tier(tier) => bank.tier_mut(tier).push(word),
                    Section::Medical => bank.medical.push(word),
                }
            }
        }

        for tier in Difficulty::ALL {
            if bank.words(tier).is_empty() {
                return Err(WordListError::EmptyTier { tier });
            }
        }
        Ok(bank)
    }

    /// The words in one tier. Never empty.
    pub fn words(&self, tier: Difficulty) -> &[String] {
        match tier {
            Difficulty::Easy => &self.easy,
            Difficulty::Medium => &self.medium,
            Difficulty::Hard => &self.hard,
        }
    }

    /// The words Medics carry. Never empty.
    pub fn medical(&self) -> &[String] {
        &self.medical
    }

    /// Total number of words, enemy tiers and medical together.
    pub fn len(&self) -> usize {
        self.easy.len() + self.medium.len() + self.hard.len() + self.medical.len()
    }

    /// Always `false`: a bank cannot be built without words.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn tier_mut(&mut self, tier: Difficulty) -> &mut Vec<String> {
        match tier {
            Difficulty::Easy => &mut self.easy,
            Difficulty::Medium => &mut self.medium,
            Difficulty::Hard => &mut self.hard,
        }
    }
}

fn parse_header(content: &str, line: usize) -> Result<Section, WordListError> {
    let malformed = || WordListError::MalformedHeader {
        line,
        text: content.to_string(),
    };
    let inner = content
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .ok_or_else(malformed)?
        .trim();
    if inner.is_empty() || inner.contains(['[', ']']) || inner.contains(char::is_whitespace) {
        return Err(malformed());
    }
    if inner.eq_ignore_ascii_case(MEDICAL) {
        return Ok(Section::Medical);
    }
    Difficulty::from_name(inner)
        .map(Section::Tier)
        .ok_or_else(|| WordListError::UnknownSection {
            line,
            name: inner.to_string(),
        })
}

fn validate_word(token: &str, line: usize) -> Result<String, WordListError> {
    let invalid = |reason| WordListError::InvalidWord {
        line,
        word: token.to_string(),
        reason,
    };
    if !token.chars().all(|c| c.is_ascii_alphabetic()) {
        return Err(invalid(InvalidWord::NonAlphabetic));
    }
    if token.len() < MIN_WORD_LEN {
        return Err(invalid(InvalidWord::TooShort));
    }
    if token.len() > MAX_WORD_LEN {
        return Err(invalid(InvalidWord::TooLong));
    }
    Ok(token.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_list_parses_and_is_large() {
        let bank = WordBank::builtin().expect("built-in word list must parse");
        assert!(bank.len() >= 500, "only {} words", bank.len());
        assert!(!bank.is_empty());
        for tier in Difficulty::ALL {
            assert!(bank.words(tier).len() >= 100, "{tier:?} tier is too small");
        }
    }

    #[test]
    fn builtin_tiers_are_grouped_by_length() {
        let bank = WordBank::builtin().expect("built-in word list must parse");
        assert!(
            bank.words(Difficulty::Easy)
                .iter()
                .all(|w| (3..=4).contains(&w.len()))
        );
        assert!(
            bank.words(Difficulty::Medium)
                .iter()
                .all(|w| (5..=7).contains(&w.len()))
        );
        assert!(bank.words(Difficulty::Hard).iter().all(|w| w.len() >= 8));
    }

    #[test]
    fn parses_headers_comments_case_and_blank_lines() {
        let text = "\u{feff}# my list\n[Easy]\ncat DOG  # pets\n\n[medium]\nhouse\n[ hard ]\nlabyrinth\n[easy]\nowl\n";
        let bank = WordBank::parse(text).expect("valid list");
        assert_eq!(bank.words(Difficulty::Easy), ["cat", "dog", "owl"]);
        assert_eq!(bank.words(Difficulty::Medium), ["house"]);
        assert_eq!(bank.words(Difficulty::Hard), ["labyrinth"]);
        // No [medical] section: the built-in medical words are used.
        let builtin = WordBank::builtin().expect("built-in word list");
        assert_eq!(bank.medical(), builtin.medical());
        assert_eq!(bank.len(), 5 + builtin.medical().len());
    }

    #[test]
    fn builtin_medical_words_are_separate_from_enemy_words() {
        let bank = WordBank::builtin().expect("built-in word list");
        assert!(bank.medical().len() >= 40, "{}", bank.medical().len());
        for word in ["bandage", "medic", "doctor"] {
            assert!(bank.medical().iter().any(|w| w == word), "{word}");
            for tier in Difficulty::ALL {
                assert!(!bank.words(tier).iter().any(|w| w == word), "{word}");
            }
        }
    }

    #[test]
    fn a_custom_medical_section_replaces_the_built_in_one() {
        let text = "[easy]\ncat\n[medium]\nhouse\n[hard]\nlabyrinth\n[Medical]\nherb potion\n";
        let bank = WordBank::parse(text).expect("valid list");
        assert_eq!(bank.medical(), ["herb", "potion"]);
        assert_eq!(bank.len(), 5);

        let clash = "[easy]\ncat\n[medium]\nhouse\n[hard]\nlabyrinth\n[medical]\ncat\n";
        assert!(matches!(
            WordBank::parse(clash).unwrap_err(),
            WordListError::DuplicateWord {
                line: 8,
                first_line: 2,
                ..
            }
        ));
    }

    #[test]
    fn default_medical_words_never_duplicate_custom_enemy_words() {
        let text = "[easy]\nheal\n[medium]\ndoctor\n[hard]\nambulance\n";
        let bank = WordBank::parse(text).expect("valid list");
        for taken in ["heal", "doctor", "ambulance"] {
            assert!(!bank.medical().iter().any(|w| w == taken), "{taken}");
        }
        assert!(bank.medical().iter().any(|w| w == "bandage"));
    }

    #[test]
    fn word_before_header_reports_line() {
        let err = WordBank::parse("# header\n\ncat\n[easy]\n").unwrap_err();
        assert_eq!(
            err,
            WordListError::WordOutsideSection {
                line: 3,
                word: "cat".into()
            }
        );
        assert_eq!(err.line(), Some(3));
    }

    #[test]
    fn unknown_and_malformed_headers_report_line() {
        assert_eq!(
            WordBank::parse("[easy]\ncat\n[insane]\n").unwrap_err(),
            WordListError::UnknownSection {
                line: 3,
                name: "insane".into()
            }
        );
        assert_eq!(
            WordBank::parse("[easy\ncat\n").unwrap_err(),
            WordListError::MalformedHeader {
                line: 1,
                text: "[easy".into()
            }
        );
        assert!(matches!(
            WordBank::parse("[]\n").unwrap_err(),
            WordListError::MalformedHeader { line: 1, .. }
        ));
        assert!(matches!(
            WordBank::parse("[easy] cat\n").unwrap_err(),
            WordListError::MalformedHeader { line: 1, .. }
        ));
    }

    #[test]
    fn invalid_words_report_line_and_reason() {
        let cases = [
            ("[easy]\nca7\n", InvalidWord::NonAlphabetic),
            ("[easy]\nna\u{ef}ve\n", InvalidWord::NonAlphabetic),
            ("[easy]\nx\n", InvalidWord::TooShort),
            ("[easy]\nabcdefghijklmnopqrstuvwxyz\n", InvalidWord::TooLong),
        ];
        for (text, expected) in cases {
            match WordBank::parse(text).unwrap_err() {
                WordListError::InvalidWord { line, reason, .. } => {
                    assert_eq!(line, 2);
                    assert_eq!(reason, expected);
                }
                other => panic!("unexpected error {other:?}"),
            }
        }
    }

    #[test]
    fn duplicates_report_both_lines() {
        let err = WordBank::parse("[easy]\ncat\n[hard]\nCat\n").unwrap_err();
        assert_eq!(
            err,
            WordListError::DuplicateWord {
                line: 4,
                first_line: 2,
                word: "cat".into()
            }
        );
    }

    #[test]
    fn empty_tiers_are_rejected() {
        let err = WordBank::parse("[easy]\ncat\n[medium]\nhouse\n").unwrap_err();
        assert_eq!(
            err,
            WordListError::EmptyTier {
                tier: Difficulty::Hard
            }
        );
        assert_eq!(err.line(), None);
        assert_eq!(
            WordBank::parse("").unwrap_err(),
            WordListError::EmptyTier {
                tier: Difficulty::Easy
            }
        );
    }

    #[test]
    fn errors_render_with_line_numbers() {
        let err = WordBank::parse("[easy]\ncat\ncat\n").unwrap_err();
        let text = err.to_string();
        assert!(text.contains("line 3"), "{text}");
        assert!(text.contains("line 2"), "{text}");
    }
}
