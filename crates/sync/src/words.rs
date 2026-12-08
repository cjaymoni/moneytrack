//! The words of a passphrase the app makes up for a sealed invitation.
//!
//! A sealed invitation can be copied and guessed at offline, and it holds the key to the whole
//! shared ledger, so the person never picks its passphrase: the app draws six words at random
//! from EFF's large word list (7,776 words, about 77.5 bits in all), shows them, and the person
//! types them on the other device. The list is EFF's, published under CC BY 3.0 US
//! (<https://www.eff.org/dice>), kept here with the dice numbers removed and the words
//! unchanged; both apps ship the notice. Every word is lowercase ASCII letters or a hyphen,
//! and no word begins another.
//!
//! Typing is forgiving where it cannot cost strength: capitals, the spaces between words, and a
//! full stop or comma after a word do not matter, so a keyboard's autocapitalisation, or its
//! habit of turning a double space into ". ", still opens it; no word on the list holds either.
//! A word not on the list is caught before any stretching, and named, so a typo costs no wait.
//! Autocorrect, which swaps whole words, cannot be undone here: the field the words are typed
//! into turns it off, with suggestions and smart punctuation.

use std::sync::LazyLock;

use zeroize::Zeroizing;

/// How many words a passphrase has.
pub const WORDS: usize = 6;

/// The longest word on the list, in bytes.
const LONGEST_WORD: usize = 9;

/// The list, one word a line, in sorted order.
const LIST_TEXT: &str = include_str!("words/eff_large.txt");

/// How many words the list has: 6^5, five dice rolled.
const LIST_LEN: usize = 7_776;

/// The most typed text looked at: far past six words with any spacing, short of anything
/// abusive.
const MAX_TYPED_BYTES: usize = 1_024;

/// Lines in `text`, counted at compile time.
const fn lines_in(text: &str) -> usize {
    let mut bytes = text.as_bytes();
    let mut lines = 0;
    while let [first, rest @ ..] = bytes {
        if *first == b'\n' {
            lines += 1;
        }
        bytes = rest;
    }
    lines
}

// A list shorter than its stated length would make every passphrase weaker without a sound.
const _: () = assert!(lines_in(LIST_TEXT) == LIST_LEN);

static LIST: LazyLock<Vec<&'static str>> = LazyLock::new(|| LIST_TEXT.lines().collect());

/// Why typed words are not a passphrase the app made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WordsProblem {
    /// Not [`WORDS`] words.
    Count {
        /// How many there were.
        words: usize,
    },
    /// The word at `position` (counted from 1) is not on the list.
    Unknown {
        /// Where it is.
        position: usize,
    },
    /// Longer than any passphrase, and not read.
    TooLong,
}

/// A passphrase the app made: [`WORDS`] words from the list, lowercase, single spaces between.
/// Wiped from memory when dropped, and never printed.
pub struct Passphrase(Zeroizing<String>);

impl Passphrase {
    /// The words, to show the person.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl core::fmt::Debug for Passphrase {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("Passphrase(..)")
    }
}

/// Six words drawn at random, uniformly, joined by single spaces.
///
/// # Errors
/// What the OS says when it gives no randomness.
pub(crate) fn generate() -> Result<Passphrase, getrandom::Error> {
    let mut passphrase = Zeroizing::new(String::with_capacity(WORDS * (LONGEST_WORD + 1)));
    for n in 0..WORDS {
        if n > 0 {
            passphrase.push(' ');
        }
        passphrase.push_str(word(random_index()?));
    }
    Ok(Passphrase(passphrase))
}

/// `typed` as the passphrase the app made: each word lowercased, single spaces between.
///
/// # Errors
/// [`WordsProblem::TooLong`] for text longer than any passphrase, [`WordsProblem::Unknown`]
/// for the first word not on the list, and [`WordsProblem::Count`] when there are not
/// [`WORDS`] words.
pub(crate) fn canonical(typed: &str) -> Result<Zeroizing<String>, WordsProblem> {
    if typed.len() > MAX_TYPED_BYTES {
        return Err(WordsProblem::TooLong);
    }
    let mut passphrase = Zeroizing::new(String::with_capacity(WORDS * (LONGEST_WORD + 1)));
    let mut words = 0;
    for (index, typed_word) in typed.split_whitespace().enumerate() {
        let typed_word = typed_word.trim_end_matches(['.', ',']);
        words = index + 1;
        if index >= WORDS {
            continue;
        }
        if typed_word.len() > LONGEST_WORD {
            return Err(WordsProblem::Unknown { position: words });
        }
        let start = passphrase.len();
        if index > 0 {
            passphrase.push(' ');
        }
        // Lowercased straight into the wiped string, so no other copy is left behind.
        passphrase.extend(typed_word.chars().map(|c| c.to_ascii_lowercase()));
        let lowered = passphrase.get(start..).unwrap_or_default().trim_start();
        if LIST.binary_search(&lowered).is_err() {
            return Err(WordsProblem::Unknown { position: words });
        }
    }
    if words != WORDS {
        return Err(WordsProblem::Count { words });
    }
    Ok(passphrase)
}

/// The word at `index`, which is below [`LIST_LEN`]: the list's length is checked when this
/// is compiled.
fn word(index: usize) -> &'static str {
    LIST.get(index).copied().unwrap_or_default()
}

/// An index into the list, every one equally likely: two random bytes, drawn again until
/// [`index_from`] takes them.
fn random_index() -> Result<usize, getrandom::Error> {
    loop {
        let mut bytes = [0_u8; 2];
        getrandom::fill(&mut bytes)?;
        if let Some(index) = index_from(u16::from_le_bytes(bytes)) {
            return Ok(index);
        }
    }
}

/// The index two random bytes stand for, or `None` past the last whole multiple of the list's
/// length, where taking them would favour the first words.
fn index_from(drawn: u16) -> Option<usize> {
    /// How many values two bytes hold.
    const DRAWS: usize = 1 << 16;
    const LIMIT: usize = DRAWS / LIST_LEN * LIST_LEN;
    let drawn = usize::from(drawn);
    (drawn < LIMIT).then_some(drawn % LIST_LEN)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn the_list_is_effs_whole_sorted_and_plain() {
        assert_eq!(LIST.len(), LIST_LEN);
        assert!(LIST.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(
            LIST.iter()
                .all(|w| !w.is_empty() && w.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'))
        );
        assert_eq!(LIST.iter().map(|w| w.len()).max(), Some(LONGEST_WORD));
        assert_eq!(LIST.first(), Some(&"abacus"));
        assert_eq!(LIST.last(), Some(&"zoom"));
    }

    #[test]
    fn a_generated_passphrase_is_six_list_words_and_reads_back_unchanged() {
        let passphrase = generate().unwrap();

        assert_eq!(passphrase.as_str().split(' ').count(), WORDS);
        assert_eq!(
            canonical(passphrase.as_str()).unwrap().as_str(),
            passphrase.as_str()
        );
        assert_eq!(format!("{passphrase:?}"), "Passphrase(..)");
    }

    #[test]
    fn passphrases_differ_and_reach_across_the_list() {
        let mut seen = BTreeSet::new();
        let mut passphrases = BTreeSet::new();
        for _ in 0..200 {
            let passphrase = generate().unwrap();
            seen.extend(passphrase.as_str().split(' ').map(str::to_owned));
            passphrases.insert(passphrase.as_str().to_owned());
        }

        assert_eq!(passphrases.len(), 200);
        // 1,200 draws from 7,776 words touch about 1,100 distinct ones.
        assert!(seen.len() > 900, "{}", seen.len());
        assert!(seen.iter().any(|w| w.as_str() < "m") && seen.iter().any(|w| w.as_str() > "m"));
    }

    #[test]
    fn capitals_and_spacing_do_not_matter() {
        let typed = "  Abacus\tABDOMEN  abdominal\u{a0}abide abiding\n Ability ";

        assert_eq!(
            *canonical(typed).unwrap(),
            "abacus abdomen abdominal abide abiding ability"
        );
    }

    #[test]
    fn a_hyphenated_word_is_one_word() {
        assert!(canonical("t-shirt yo-yo felt-tip drop-down abacus zoom").is_ok());
    }

    #[test]
    fn a_word_off_the_list_is_named_by_where_it_is() {
        for (typed, position) in [
            ("abacus abdomen abdominl abide abiding ability", 3),
            ("abacus abdomen abdominal abide abiding abilityx", 6),
            ("abacusabdomen abdomen abdominal abide abiding ability", 1),
            ("abacus abdomen abdominal abide abidïng ability", 5),
            ("abacus abdomen abdominal abide t- ability", 5),
        ] {
            assert_eq!(
                canonical(typed).unwrap_err(),
                WordsProblem::Unknown { position },
                "{typed}"
            );
        }
    }

    #[test]
    fn too_few_or_too_many_words_are_counted() {
        for (typed, words) in [
            ("", 0),
            ("   ", 0),
            ("abacus abdomen abdominal abide abiding", 5),
            ("abacus abdomen abdominal abide abiding ability zoom", 7),
            (
                "abacus abdomen abdominal abide abiding ability anything at all",
                9,
            ),
        ] {
            assert_eq!(
                canonical(typed).unwrap_err(),
                WordsProblem::Count { words },
                "{typed}"
            );
        }
    }

    #[test]
    fn draws_past_the_last_whole_list_are_thrown_back() {
        assert_eq!(index_from(0), Some(0));
        assert_eq!(index_from(7_775), Some(7_775));
        assert_eq!(index_from(7_776), Some(0));
        assert_eq!(index_from(62_207), Some(7_775));
        assert_eq!(index_from(62_208), None);
        assert_eq!(index_from(u16::MAX), None);
        // Every index is reached by exactly as many draws as every other.
        let mut reached = vec![0_u32; LIST_LEN];
        for drawn in 0..=u16::MAX {
            if let Some(index) = index_from(drawn) {
                reached[index] += 1;
            }
        }
        assert!(reached.iter().all(|&n| n == 8));
    }

    #[test]
    fn a_full_stop_or_comma_a_keyboard_adds_after_a_word_does_not_matter() {
        assert_eq!(
            *canonical("Abacus. Abdomen, abdominal abide.. abiding ability.").unwrap(),
            "abacus abdomen abdominal abide abiding ability"
        );
        assert_eq!(
            canonical("abacus .abdomen abdominal abide abiding ability").unwrap_err(),
            WordsProblem::Unknown { position: 2 }
        );
    }

    #[test]
    fn text_longer_than_any_passphrase_is_refused_before_it_is_read() {
        let long = "abacus ".repeat(200);

        assert_eq!(canonical(&long).unwrap_err(), WordsProblem::TooLong);
        // Just inside the cap, it is read, and counted.
        let inside = "abacus ".repeat(MAX_TYPED_BYTES / 7);
        assert_eq!(
            canonical(&inside).unwrap_err(),
            WordsProblem::Count {
                words: MAX_TYPED_BYTES / 7
            }
        );
    }

    #[test]
    fn every_index_is_on_the_list() {
        for _ in 0..1_000 {
            assert!(random_index().unwrap() < LIST_LEN);
        }
    }
}
