// SPDX-License-Identifier: MIT

//! Telling which words of what is being written are not in the
//! dictionary, and what they may have been meant to be.
//!
//! The dictionary is the system's: the Hunspell one for the language the
//! system is set to, read from where distributions put them. None comes
//! with the app, and no other language is asked about. If there is none
//! for that language, nothing is checked, and Settings says so.
//!
//! - **The language** is what `LC_ALL`, `LC_MESSAGES` or `LANG` says, the
//!   first of them that says anything (see [`language`]): `pt_BR.UTF-8`
//!   is `pt_BR`.
//! - **The dictionary** is the pair of files of that name, `pt_BR.aff`
//!   and `pt_BR.dic`, in `hunspell` or `myspell` under one of the
//!   system's data folders (see [`folders`]). If there is none of that
//!   name, one of the same language for another place is taken: `pt_PT`
//!   for `pt_BR` (see [`found`]).
//! - **What is checked** is words: not links, addresses, hashtags, the
//!   names after an at sign, short codes of emoji, code, or anything with
//!   a digit, a dot or an underscore inside it. Nor names written all in
//!   capitals or with a capital inside, or words in letters the
//!   dictionary has no word in: another script is another language (see
//!   [`words`]). A few words of what the app is for are words to any
//!   dictionary: `Nostr`, `npub`, `zap`.
//!
//! ```mermaid
//! flowchart TD
//!     start["The app starts"] --> lang{"The system says a language?"}
//!     lang -->|"no"| off["Nothing is checked"]
//!     lang -->|"yes"| files{"A Hunspell dictionary for it is installed?"}
//!     files -->|"no"| off
//!     files -->|"yes"| read["It is read, away from the interface"]
//!     read --> edit["Something is written"]
//!     edit --> mark["The words it does not have are marked"]
//!     mark -->|"Ctrl+. or a right click on one"| offer["What it may have been meant to be is offered"]
//!     offer -->|"Enter, Tab, a click"| swap["The one taken stands in its place"]
//! ```

use std::collections::HashSet;
use std::ops::Range;
use std::path::{Path, PathBuf};

use spellbook::Dictionary;

/// How large a file of a dictionary may be to be read: the largest
/// there are, of languages that join words, are tens of megabytes.
const MAX_DICTIONARY_BYTES: u64 = 96 * 1024 * 1024;

/// How many words are offered for one that is not in the dictionary, at
/// most.
pub(crate) const SUGGESTED_MAX: usize = 6;

/// Where the words are that the dictionary does not have, in a text:
/// for each of its lines, from which byte of the line to which.
pub type Marks = std::sync::Arc<Vec<Vec<Range<usize>>>>;

/// The words of what the app is for, which no dictionary has yet and
/// which are written in it all the time: they are words to any of them.
/// In small letters, which has them as they start a sentence too.
const OWN_WORDS: [&str; 8] = ["nostr", "npub", "nsec", "sats", "zap", "zaps", "zapped", "zapping"];

/// Why nothing is checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Missing {
    /// The system does not say what language it is set to.
    Language,
    /// No dictionary for the language, which is this one, is installed.
    Dictionary(String),
    /// The dictionary found, of this name, could not be read: it is not
    /// in an encoding that is understood, or not a dictionary.
    Unreadable(String),
}

/// A dictionary that was read, and what it is asked.
pub struct Speller {
    /// The dictionary.
    dictionary: Dictionary,
    /// What it is called: the name of its files, as `en_US`.
    name: String,
    /// The letters its words are written in, in small.
    letters: HashSet<char>,
}

impl std::fmt::Debug for Speller {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Speller").field("name", &self.name).finish_non_exhaustive()
    }
}

/// The language `said` names, as the system's settings name one: what
/// comes before the encoding and the variant of `pt_BR.UTF-8@euro`.
/// Nothing for `C` and `POSIX`, which are no language.
fn named(said: &str) -> Option<String> {
    let name = said.split(['.', '@']).next().unwrap_or_default().trim();
    let is_one = !name.is_empty()
        && !name.eq_ignore_ascii_case("C")
        && !name.eq_ignore_ascii_case("POSIX")
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    is_one.then(|| name.replace('-', "_"))
}

/// The language the system is set to, as `variable` tells what its
/// settings say: the first of `LC_ALL`, `LC_MESSAGES` and `LANG` that
/// says anything, as they are read by everything else.
pub fn language(variable: impl Fn(&str) -> Option<String>) -> Option<String> {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .find_map(|name| variable(name).filter(|said| !said.trim().is_empty()))
        .as_deref()
        .and_then(named)
}

/// Where dictionaries are looked for: `hunspell` and `myspell` under
/// each of the system's data folders, the user's first.
pub fn folders() -> Vec<PathBuf> {
    let shared = std::env::var("XDG_DATA_DIRS").ok().filter(|dirs| !dirs.is_empty());
    let shared = shared.unwrap_or_else(|| "/usr/local/share:/usr/share".to_string());
    dirs::data_dir()
        .into_iter()
        .chain(shared.split(':').filter(|dir| !dir.is_empty()).map(PathBuf::from))
        .flat_map(|data| [data.join("hunspell"), data.join("myspell"), data.join("myspell").join("dicts")])
        .collect()
}

/// The dictionary for `language` in one of `folders`, the first that
/// has one: the name it has, and its two files. The one of that very
/// name, in any of them, before one of the same language for another
/// place, of which the first by name is taken.
pub fn found(language: &str, folders: &[PathBuf]) -> Option<(String, PathBuf, PathBuf)> {
    let pair = |folder: &Path, name: &str| {
        let (aff, dic) = (folder.join(format!("{name}.aff")), folder.join(format!("{name}.dic")));
        (aff.is_file() && dic.is_file()).then(|| (name.to_string(), aff, dic))
    };
    if let Some(exact) = folders.iter().find_map(|folder| pair(folder, language)) {
        return Some(exact);
    }
    let tongue = language.split('_').next().unwrap_or(language);
    folders.iter().find_map(|folder| {
        let mut names: Vec<String> = std::fs::read_dir(folder)
            .ok()?
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .filter_map(|file| file.strip_suffix(".dic").map(str::to_string))
            .filter(|name| name.split('_').next() == Some(tongue))
            .collect();
        names.sort();
        names.iter().find_map(|name| pair(folder, name))
    })
}

/// The text of the dictionary files `aff` and `dic`, as they were read:
/// in UTF-8 if they are, and otherwise from Latin-1 if that is what the
/// first says they are in (`SET ISO8859-1`). No other encoding is
/// understood.
fn decoded(aff: Vec<u8>, dic: Vec<u8>) -> Option<(String, String)> {
    match (String::from_utf8(aff), String::from_utf8(dic)) {
        (Ok(aff), Ok(dic)) => Some((aff, dic)),
        (aff, dic) => {
            let aff = aff.map_or_else(|not| not.into_bytes(), String::into_bytes);
            let dic = dic.map_or_else(|not| not.into_bytes(), String::into_bytes);
            let latin = |bytes: &[u8]| bytes.iter().map(|byte| char::from(*byte)).collect::<String>();
            let said = aff.split(|byte| *byte == b'\n').find_map(|line| line.strip_prefix(b"SET"))?;
            let said = latin(said).trim().to_ascii_uppercase().replace('-', "");
            matches!(said.as_str(), "ISO88591" | "LATIN1").then(|| (latin(&aff), latin(&dic)))
        }
    }
}

impl Speller {
    /// A dictionary called `name`, of the text of its two files.
    pub fn new(name: &str, aff: &str, dic: &str) -> Option<Self> {
        let mut dictionary = Dictionary::new(aff, dic).ok()?;
        for word in OWN_WORDS {
            // One that cannot be added is one less: nothing to stop for.
            let _ = dictionary.add(word);
        }
        // The first line of the words is how many there are; what follows
        // a slash on the others is not letters of the word.
        let letters = dic
            .lines()
            .skip(1)
            .flat_map(|line| line.split(['/', '\t']).next().unwrap_or_default().chars())
            .filter(|c| c.is_alphabetic())
            .flat_map(char::to_lowercase)
            .collect();
        Some(Self { dictionary, name: name.to_string(), letters })
    }

    /// The dictionary the system has for the language it is set to, read:
    /// or why there is none. This reads files, some of them large: not
    /// for the thread the interface is on.
    pub fn of_the_system() -> Result<Self, Missing> {
        let language = language(|name| std::env::var(name).ok()).ok_or(Missing::Language)?;
        let (name, aff, dic) = found(&language, &folders()).ok_or(Missing::Dictionary(language))?;
        let read = |path: &Path| {
            let small = std::fs::metadata(path).is_ok_and(|file| file.len() <= MAX_DICTIONARY_BYTES);
            small.then(|| std::fs::read(path).ok()).flatten()
        };
        let texts = read(&aff).zip(read(&dic)).and_then(|(aff, dic)| decoded(aff, dic));
        texts.and_then(|(aff, dic)| Self::new(&name, &aff, &dic)).ok_or(Missing::Unreadable(name))
    }

    /// What the dictionary is called: the name of its files, as `en_US`.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Whether `word` is one to ask the dictionary about: of two letters
    /// or more, all of them letters it has words in, with no capital
    /// after the first, which is how names of things are written and not
    /// words.
    fn is_asked(&self, word: &str) -> bool {
        let mut letters = word.chars().filter(|c| c.is_alphabetic());
        let Some(first) = letters.next() else {
            return false;
        };
        let known = |c: char| c.to_lowercase().all(|small| self.letters.contains(&small));
        let mut rest = letters.peekable();
        rest.peek().is_some() && known(first) && rest.all(|c| !c.is_uppercase() && known(c))
    }

    /// Whether `word` is in the dictionary.
    pub fn has(&self, word: &str) -> bool {
        self.dictionary.check(word)
    }

    /// Where in each line of `text` the words are that the dictionary
    /// does not have: for each line, in the order they are in, from which
    /// byte of the line to which.
    pub fn misspelt(&self, text: &str) -> Vec<Vec<Range<usize>>> {
        let mut fenced = false;
        text.split('\n')
            .map(|line| {
                words(line, &mut fenced)
                    .into_iter()
                    .filter(|word| line.get(word.clone()).is_some_and(|word| self.is_asked(word) && !self.has(word)))
                    .collect()
            })
            .collect()
    }

    /// What `word`, which the dictionary does not have, may have been
    /// meant to be: the likeliest first, [`SUGGESTED_MAX`] at most. This
    /// takes long enough not to be for the thread the interface is on.
    pub fn suggestions(&self, word: &str) -> Vec<String> {
        let mut found = Vec::new();
        self.dictionary.suggest(word, &mut found);
        found.truncate(SUGGESTED_MAX);
        found
    }
}

/// What is inside a word besides letters: the apostrophe of `don't`,
/// straight or curled.
fn is_inside(c: char) -> bool {
    matches!(c, '\'' | '\u{2019}')
}

/// What stands between two words written as one: the hyphen of
/// `well-known`, the dashes, and the stroke of `and/or`.
fn joins(c: char) -> bool {
    matches!(c, '-' | '/' | '\u{2010}'..='\u{2015}')
}

/// Whether what is `written` between two spaces is not words at all: an
/// address, a name after an at sign, a hashtag, or the short code of an
/// emoji.
fn is_not_words(written: &str) -> bool {
    let small = written.to_ascii_lowercase();
    let code = written.len() > 2 && written.starts_with(':') && written.ends_with(':');
    code || small.contains("://")
        || small.contains('@')
        || small.contains('#')
        || ["nostr:", "www.", "lnbc", "lnurl", "cashu"].iter().any(|start| small.starts_with(start))
}

/// Where in `line` the words are that can be asked of a dictionary: from
/// which byte to which, in the order they are in. `fenced` is whether
/// the line is inside a block of code, fenced as Markdown fences one,
/// and is kept for the line after: a fence opens or closes it.
///
/// Nothing between two backticks is words, nor what [`is_not_words`]
/// says is not. Of the rest, what is between two spaces is words only if
/// it is nothing but letters, apostrophes and what [`joins`] two words,
/// once what is around it is taken off: brackets, quotes, the stars of
/// Markdown, the stops of a sentence. `file.rs`, `snake_case` and `v2`
/// are not words.
pub fn words(line: &str, fenced: &mut bool) -> Vec<Range<usize>> {
    let fence = line.trim_start();
    if fence.starts_with("```") || fence.starts_with("~~~") {
        *fenced = !*fenced;
        return Vec::new();
    }
    if *fenced {
        return Vec::new();
    }
    let mut found = Vec::new();
    // What is between a backtick and the next is code.
    let mut code = false;
    let mut at = 0;
    for written in line.split_inclusive(char::is_whitespace) {
        let start = at;
        at += written.len();
        let ticks = written.matches('`').count();
        let in_code = code || ticks > 0;
        if ticks % 2 == 1 {
            code = !code;
        }
        let written = written.trim_end_matches(char::is_whitespace);
        if in_code || is_not_words(written) {
            continue;
        }
        // Without what is around it that is neither letter nor digit.
        let core = written.trim_start_matches(|c: char| !c.is_alphanumeric());
        let core_start = start + (written.len() - core.len());
        let core = core.trim_end_matches(|c: char| !c.is_alphanumeric());
        if !core.chars().all(|c| c.is_alphabetic() || is_inside(c) || joins(c)) {
            continue;
        }
        let mut word_start = core_start;
        for word in core.split(joins) {
            let trimmed = word.trim_matches(is_inside);
            if !trimmed.is_empty() {
                let lead = word.len() - word.trim_start_matches(is_inside).len();
                found.push(word_start + lead..word_start + lead + trimmed.len());
            }
            // What joined it to the next is one character, of some bytes.
            let joint = core.get(word_start - core_start + word.len()..).and_then(|rest| rest.chars().next());
            word_start += word.len() + joint.map_or(0, char::len_utf8);
        }
    }
    found
}

/// The word of `line` that the byte `column` of it is in, or at the end
/// of, among `marked`, which are the ones the dictionary does not have.
pub fn at_cursor(marked: &[Range<usize>], column: usize) -> Option<Range<usize>> {
    marked.iter().find(|word| word.start <= column && column <= word.end).cloned()
}

#[cfg(test)]
pub(crate) mod testing {
    use super::Speller;

    /// A dictionary of a few English words, with the endings `s` and
    /// `ing`, to check against.
    pub(crate) fn speller() -> Speller {
        let aff = "SET UTF-8\nTRY esianrtolcdugmphbyfvkwz\nWORDCHARS '\u{2019}\nICONV 1\nICONV \u{2019} '\n\
                   SFX S Y 1\nSFX S 0 s .\nSFX G Y 1\nSFX G 0 ing .\n";
        let dic = "13\nsee\nhello\nworld/S\nthe\nnote/S\nwrite\nread/SG\ndon't\nwell\nknown\nand\nor\ncaf\u{e9}\n";
        Speller::new("en_US", aff, dic).expect("a dictionary")
    }
}

#[cfg(test)]
mod tests {
    use super::testing::speller;
    use super::*;

    /// The words of `line` that are asked of a dictionary.
    fn asked(line: &str) -> Vec<&str> {
        words(line, &mut false).into_iter().map(|word| &line[word]).collect()
    }

    #[test]
    fn the_language_is_the_first_the_system_says() {
        let says = |pairs: &'static [(&'static str, &'static str)]| {
            language(move |name| pairs.iter().find(|(known, _)| *known == name).map(|(_, said)| (*said).to_string()))
        };
        assert_eq!(says(&[("LANG", "pt_BR.UTF-8")]).as_deref(), Some("pt_BR"));
        assert_eq!(says(&[("LANG", "pt_BR.UTF-8"), ("LC_MESSAGES", "en_GB.utf8@euro")]).as_deref(), Some("en_GB"));
        assert_eq!(says(&[("LANG", "de"), ("LC_ALL", ""), ("LC_MESSAGES", " ")]).as_deref(), Some("de"));
        assert_eq!(says(&[("LC_ALL", "sr-Latn"), ("LANG", "en_US")]).as_deref(), Some("sr_Latn"));
        // No language at all.
        assert_eq!(says(&[]), None);
        assert_eq!(says(&[("LANG", "C.UTF-8")]), None);
        assert_eq!(says(&[("LANG", "POSIX")]), None);
        assert_eq!(says(&[("LANG", "../../etc")]), None);
    }

    #[test]
    fn the_dictionary_of_the_very_name_is_taken_before_one_of_the_same_language() {
        let root = std::env::temp_dir().join(format!("avestruz-test-{}-spelling", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (first, second) = (root.join("a"), root.join("b"));
        for folder in [&first, &second] {
            std::fs::create_dir_all(folder).unwrap();
        }
        let put = |folder: &Path, name: &str| {
            std::fs::write(folder.join(format!("{name}.aff")), "").unwrap();
            std::fs::write(folder.join(format!("{name}.dic")), "").unwrap();
        };
        put(&first, "pt_PT");
        put(&first, "en_GB");
        put(&second, "pt_BR");
        // Words without what says how they end are no dictionary.
        std::fs::write(first.join("en_AU.dic"), "").unwrap();
        let folders = [first.clone(), second.clone(), root.join("none")];
        let name = |language: &str| found(language, &folders).map(|(name, _, _)| name);

        // The very one, though it is in the folder looked in last.
        assert_eq!(name("pt_BR").as_deref(), Some("pt_BR"));
        assert_eq!(found("pt_BR", &folders).unwrap().2, second.join("pt_BR.dic"));
        // Of the same language, for another place.
        assert_eq!(name("pt_AO").as_deref(), Some("pt_PT"));
        assert_eq!(name("pt").as_deref(), Some("pt_PT"));
        assert_eq!(name("en_US").as_deref(), Some("en_GB"));
        // Of no other language.
        assert_eq!(name("de_DE"), None);
        assert_eq!(name("p"), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_dictionary_in_latin_1_is_read_if_it_says_it_is() {
        let aff = b"SET ISO8859-1\nTRY abc\n".to_vec();
        let dic = b"1\ncaf\xe9\n".to_vec();
        let (_, words) = decoded(aff, dic.clone()).unwrap();
        assert_eq!(words, "1\ncaf\u{e9}\n");
        // One that says another encoding, or none, is not guessed at.
        assert_eq!(decoded(b"SET KOI8-R\n".to_vec(), dic.clone()), None);
        assert_eq!(decoded(b"TRY abc\n".to_vec(), dic), None);
        // And one in UTF-8 is as it is, whatever it says.
        let (_, words) = decoded(b"TRY abc\n".to_vec(), "1\ncaf\u{e9}\n".as_bytes().to_vec()).unwrap();
        assert_eq!(words, "1\ncaf\u{e9}\n");
    }

    #[test]
    fn words_are_what_is_asked_and_nothing_else_is() {
        assert_eq!(asked("Hello, world! (The notes.)"), ["Hello", "world", "The", "notes"]);
        // What is inside a word, and what joins two.
        assert_eq!(asked("don't 'quoted' dogs' well-known and/or"), ["don't", "quoted", "dogs", "well", "known", "and", "or"]);
        assert_eq!(asked("don\u{2019}t stop\u{2014}now"), ["don\u{2019}t", "stop", "now"]);
        // The marks of Markdown are around words, not in them.
        assert_eq!(asked("**bold** _slanted_ ~~struck~~ # Heading"), ["bold", "slanted", "struck", "Heading"]);
        // Addresses, names, hashtags, short codes.
        assert_eq!(asked("see https://example.com/a-page and www.example.com"), ["see", "and"]);
        assert_eq!(asked("nostr:npub1abcdefgh @alice bob@example.com #nostr :tada:"), Vec::<&str>::new());
        assert_eq!(asked("[label](https://example.com) lnbc1pabc"), Vec::<&str>::new());
        // Names of files and of things in code, and anything with a digit.
        assert_eq!(asked("file.rs snake_case v2 3rd e.g. a=b x"), ["x"]);
        // Code, in a line.
        assert_eq!(asked("run `cargo biuld --all` now"), ["run", "now"]);
        assert_eq!(asked("an `open tick is code to the end"), ["an"]);
    }

    #[test]
    fn what_is_found_is_always_whole_words_of_the_line_in_their_order() {
        // Letters of more than one byte, at every place a word can start
        // and end, and what joins and surrounds words with nothing to
        // join or surround.
        let lines = [
            "\u{2014}word a\u{2014}b\u{2014} x/y/z //",
            "\u{2019}tis \u{e9}t\u{e9}-l\u{e0} rock-'n'-roll '' - \u{2019}",
            "\u{65e5}\u{672c}-\u{8a9e} \u{00ab}mot\u{00bb} \u{201c}Wort\u{201d}\u{2026}",
            "a\u{301}b \u{1f600}smile\u{1f600} tab\there\u{a0}there\r",
            "`\u{e9}` ``` ~~~ :\u{e9}: @\u{e9} #\u{e9} \u{e9}://\u{e9}",
            "",
            "   ",
        ];
        for line in lines {
            let found = words(line, &mut false);
            let mut end = 0;
            for word in &found {
                let written = line.get(word.clone()).unwrap_or_else(|| panic!("{word:?} is not of {line:?}"));
                assert!(word.start >= end, "{found:?} of {line:?}");
                assert!(!written.is_empty() && written.chars().all(|c| c.is_alphabetic() || is_inside(c)), "{written:?}");
                end = word.end;
            }
        }
        assert_eq!(asked(lines[0]), ["word", "a", "b", "x", "y", "z"]);
        assert_eq!(asked(lines[1]), ["tis", "\u{e9}t\u{e9}", "l\u{e0}", "rock", "n", "roll"]);
        assert_eq!(asked(lines[2]), ["\u{65e5}\u{672c}", "\u{8a9e}", "mot", "Wort"]);
        assert_eq!(asked(lines[3]), ["smile", "tab", "here", "there"]);
        assert_eq!(asked(lines[4]), Vec::<&str>::new());
    }

    #[test]
    fn a_fenced_block_of_code_has_no_words() {
        let mut fenced = false;
        let lines = ["before", "```rust", "let wrod = 1;", "```", "after", "~~~", "inside"];
        let found: Vec<usize> = lines.iter().map(|line| words(line, &mut fenced).len()).collect();
        assert_eq!(found, [1, 0, 0, 0, 1, 0, 0]);
        assert!(fenced);
    }

    #[test]
    fn the_words_the_dictionary_does_not_have_are_told_by_line() {
        let speller = speller();
        let text = "Hello wrold, the notes\n\nreading teh worlds";
        let marked = speller.misspelt(text);
        let lines: Vec<&str> = text.split('\n').collect();
        let named: Vec<Vec<&str>> =
            marked.iter().zip(&lines).map(|(marks, line)| marks.iter().map(|mark| &line[mark.clone()]).collect()).collect();
        assert_eq!(named, [vec!["wrold"], vec![], vec!["teh"]]);
        // One line of marks for each line of text, as an editor has them.
        assert_eq!(speller.misspelt("").len(), 1);
        assert_eq!(speller.misspelt("a\n").len(), 2);
    }

    #[test]
    fn names_and_other_scripts_are_not_asked() {
        let speller = speller();
        let marked = |text: &str| speller.misspelt(text).concat().len();
        // All in capitals, or with a capital inside: the name of something.
        assert_eq!(marked("NIP GitHub iPhone"), 0);
        // Begun with a capital, as a sentence is: asked.
        assert_eq!(marked("Hello Wrold"), 1);
        // In letters the dictionary has no word in: another language.
        assert_eq!(marked("\u{65e5}\u{672c}\u{8a9e} \u{43f}\u{440}\u{438}\u{432}\u{435}\u{442} na\u{ef}ve"), 0);
        // In letters it has: asked, and it has this one.
        assert_eq!(marked("caf\u{e9}"), 0);
        assert_eq!(marked("cef\u{e9}"), 1);
        // What the app is for is no mistake, in small letters or begun
        // with a capital.
        assert_eq!(marked("Nostr nostr npub zaps Zapped"), 0);
        assert_eq!(marked("nsotr"), 1);
        // One letter is no word to ask about.
        assert_eq!(marked("x y z"), 0);
        // The apostrophe, straight or curled.
        assert_eq!(marked("don't don\u{2019}t"), 0);
    }

    #[test]
    fn what_a_word_may_have_been_meant_to_be_is_offered() {
        let speller = speller();
        let offered = speller.suggestions("wrold");
        assert!(offered.contains(&"world".to_string()), "{offered:?}");
        assert!(offered.len() <= SUGGESTED_MAX);
        assert!(speller.suggestions("teh").contains(&"the".to_string()));
    }

    #[test]
    fn the_word_at_the_cursor_is_the_one_it_is_in_or_at_the_end_of() {
        let marked = [2..5, 9..12];
        assert_eq!(at_cursor(&marked, 2), Some(2..5));
        assert_eq!(at_cursor(&marked, 4), Some(2..5));
        assert_eq!(at_cursor(&marked, 5), Some(2..5));
        assert_eq!(at_cursor(&marked, 6), None);
        assert_eq!(at_cursor(&marked, 12), Some(9..12));
        assert_eq!(at_cursor(&[], 0), None);
    }
}
