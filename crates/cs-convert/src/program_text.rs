//! The game's own wording for the strings whose text the repository does not carry, taken from the user's own
//! program files at conversion time.
//!
//! The profile ships a neutral fallback text for each of these string ids. `program_text/table.toml` lists, per
//! string id, the program group the original is read from (`source`), the SHA-256 of its normalised text (`hash`)
//! and the engine placeholder each of its printf conversions becomes, in order (`placeholders`). It holds no text.
//! An id can have several entries (alternative forms); the first one found wins. Ids with an `@` suffix are forms the
//! converter assembles itself (the war notices, `server/war.rs`); the others replace the string of that id.
//!
//! **Normalised form.** `N(s)` replaces every engine placeholder (`{name}` or `{name:format}`; `{{` and `}}` are one
//! literal brace each) and every printf conversion (`%`, flags `-+#0`, a width and a precision of digits or `*`, a
//! length modifier, a conversion letter: `%d`, `%s`, `%u`, `%ld`, `%5.2f`, …; `%%` is one literal percent sign) with
//! the one marker character U+FFFC. The hash is the SHA-256 of `N(s)` as UTF-8: case-sensitive and exact. Equal hashes
//! mean equal literal parts with the markers in the same places, so the original's printf conversions stand where the
//! fallback's placeholders stand, in the same order.
//!
//! **Scan.** Each candidate program file is read once, as bytes. It is never executed or loaded, and no instruction
//! is decoded: this is a raw byte scan for text. Files over 256 MiB are skipped. Its string literals are
//! - the null-terminated runs of printable bytes, decoded as Windows-949 (ASCII is a subset), and each such run's
//!   suffixes starting 1 to 8 bytes in: data before a literal can run into it with no null between, and the
//!   whole-text hash keeps a suffix from matching anything but the entry's own text (Q-2049);
//! - the runs of printable UTF-16LE code units at even offsets that end at a null or another C0 control unit: dialog
//!   templates end each text with a null, string-table resources put each text's length before the next.
//!
//! Runs longer than 4096 bytes or code units are skipped, so the scan is linear in the file size. The literals whose
//! normalised hash is in the table and whose source matches are kept.
//!
//! **Sources.** `client`: the client folder's `.exe` files (the index's executables with that extension) except the
//! setup tool; `setup`: the setup tool's program, `Option.exe` at the client root; `server`: the regular files directly
//! inside the `--server-programs` folder.
//!
//! **Use.** A found original replaces its fallback, its printf conversions rewritten to the table's placeholders by
//! position and its braces escaped. A miss keeps the fallback and, when the source's programs were read, adds a
//! warning naming the string id and source. The report's `program_text` lists, per source, the files scanned and the
//! ids found and fallen back; it never holds found text. The strings writer adds to the client's fallbacks, without a
//! warning, the `front.` message roles the 1534 client has no text for (KOP-073, Q-1717). The scan runs when the strings are written: a conversion of
//! the whole client or one with `--server`.

use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, HashMap},
    fmt::Write as _,
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{
    index::{ClientIndex, SETUP_PROGRAM},
    plugin::FormatResult,
    report::{Report, Warning, WarningClass},
    strings::{escape_braces, printf_conversion},
};

/// The marker that stands for each placeholder or printf conversion in the normalised form.
pub(crate) const MARKER: char = '\u{FFFC}';
/// Program files larger than this are skipped.
pub(crate) const MAX_FILE_BYTES: u64 = 256 << 20;
/// Longer runs, in bytes or UTF-16 code units, are not string literals the table can hold.
const MAX_LITERAL: usize = 4096;
/// CONV-014 (Q-2049): the furthest a CP949 run's suffix may start into the run.
const MAX_SUFFIX_START: usize = 8;
/// The printf length modifiers, longest first where one is a prefix of another.
const LENGTHS: [&str; 12] = ["hh", "ll", "I64", "I32", "h", "l", "L", "z", "j", "t", "I", "w"];

/// The program group an original is read from.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Source {
    Client,
    Setup,
    Server,
}

impl Source {
    const ALL: [Self; 3] = [Self::Client, Self::Setup, Self::Server];

    fn name(self) -> &'static str {
        match self {
            Self::Client => "client",
            Self::Setup => "setup",
            Self::Server => "server",
        }
    }
}

/// One table entry: a string id, its source, the hash of its normalised original and its placeholders.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Entry {
    pub(crate) id: String,
    pub(crate) source: Source,
    pub(crate) hash: String,
    pub(crate) placeholders: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Table {
    text: Vec<Entry>,
}

/// The shipped table.
pub(crate) fn table() -> FormatResult<Vec<Entry>> {
    Ok(toml::from_str::<Table>(include_str!("program_text/table.toml"))?.text)
}

enum Token<'a> {
    Text(char),
    /// An engine placeholder or a printf conversion, as written.
    Marker(&'a str),
}

/// The text as literal characters and markers.
fn tokens(text: &str) -> impl Iterator<Item = Token<'_>> {
    let mut rest = text;
    std::iter::from_fn(move || {
        let c = rest.chars().next()?;
        if rest.starts_with("{{") || rest.starts_with("}}") {
            rest = &rest[2..];
            return Some(Token::Text(c));
        }
        if rest.starts_with("%%") {
            rest = &rest[2..];
            return Some(Token::Text('%'));
        }
        let marker = match c {
            '{' => engine_placeholder(rest),
            '%' => printf_length(rest),
            _ => None,
        };
        if let Some(length) = marker {
            let (marker, after) = rest.split_at(length);
            rest = after;
            return Some(Token::Marker(marker));
        }
        rest = &rest[c.len_utf8()..];
        Some(Token::Text(c))
    })
}

/// The byte length of the engine placeholder `{name}` or `{name:format}` that `text` starts with.
fn engine_placeholder(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    if !bytes
        .get(1)
        .is_some_and(|byte| byte.is_ascii_alphabetic() || *byte == b'_')
    {
        return None;
    }
    let mut at = 2;
    while bytes
        .get(at)
        .is_some_and(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.'))
    {
        at += 1;
    }
    if bytes.get(at) == Some(&b':') {
        at += 1;
        while bytes.get(at).is_some_and(|byte| !matches!(byte, b'{' | b'}')) {
            at += 1;
        }
    }
    (bytes.get(at) == Some(&b'}')).then_some(at + 1)
}

/// The byte length of the printf conversion that `text` starts with (at its `%`).
pub(crate) fn printf_length(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let number = |at: &mut usize| {
        if bytes.get(*at) == Some(&b'*') {
            *at += 1;
        } else {
            while bytes.get(*at).is_some_and(u8::is_ascii_digit) {
                *at += 1;
            }
        }
    };
    let mut at = 1;
    while bytes.get(at).is_some_and(|byte| b"-+#0".contains(byte)) {
        at += 1;
    }
    number(&mut at);
    if bytes.get(at) == Some(&b'.') {
        at += 1;
        number(&mut at);
    }
    if let Some(length) = LENGTHS
        .iter()
        .find(|length| bytes[at..].starts_with(length.as_bytes()))
    {
        at += length.len();
    }
    bytes
        .get(at)
        .filter(|byte| b"diouxXeEfFgGaAcsSpn".contains(byte))
        .map(|_| at + 1)
}

/// `N(s)`: the text with each placeholder and printf conversion replaced by [`MARKER`].
pub(crate) fn normalise(text: &str) -> String {
    tokens(text)
        .map(|token| match token {
            Token::Text(c) => c,
            Token::Marker(_) => MARKER,
        })
        .collect()
}

fn digest(text: &str) -> [u8; 32] {
    Sha256::digest(normalise(text).as_bytes()).into()
}

/// The table's hash of a text: SHA-256 of `N(text)`, 64 lower-case hex digits.
#[cfg(test)]
pub(crate) fn hash(text: &str) -> String {
    digest(text).iter().fold(String::new(), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    })
}

fn parse_hash(hex: &str) -> Option<[u8; 32]> {
    let mut bytes = [0; 32];
    if hex.len() != 64 {
        return None;
    }
    for (byte, pair) in bytes.iter_mut().zip(hex.as_bytes().as_chunks::<2>().0) {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(bytes)
}

/// The found original in the engine's string format: braces escaped, the `n`th marker renamed to the `n`th
/// placeholder. A printf conversion keeps the format it maps to (`%02d` gives `{name:int:02}`) unless the placeholder
/// has its own. `None` when the marker and placeholder counts differ.
fn engine_text(found: &str, placeholders: &[String]) -> Option<String> {
    let mut text = String::with_capacity(found.len());
    let mut names = placeholders.iter();
    for token in tokens(found) {
        match token {
            Token::Text(c) => text.push_str(&escape_braces(c.encode_utf8(&mut [0; 4]))),
            Token::Marker(marker) => {
                let name = names.next()?;
                let format = match marker.strip_prefix('%') {
                    Some(directive) if !name.contains(':') => {
                        let conversion = directive.len() - 1;
                        let (spec, letter) = directive.split_at(conversion);
                        let spec = LENGTHS
                            .iter()
                            .find_map(|length| spec.strip_suffix(length))
                            .unwrap_or(spec);
                        printf_conversion(&format!("{spec}{letter}"))
                            .map_or(String::new(), |(_, format)| format)
                    }
                    _ => String::new(),
                };
                let _ = write!(text, "{{{name}{format}}}");
            }
        }
    }
    names.next().is_none().then_some(text)
}

/// Calls `visit` with each string literal of a program file's bytes (see the module documentation).
fn literals(bytes: &[u8], mut visit: impl FnMut(&str)) {
    let mut start = 0;
    for (at, &byte) in bytes.iter().enumerate() {
        if matches!(byte, b'\t' | b'\n' | b'\r' | 0x20..=0x7e | 0x81..=0xfe) {
            continue;
        }
        if byte == 0 && at > start && at - start <= MAX_LITERAL {
            for from in start..at.min(start + MAX_SUFFIX_START + 1) {
                if let Ok(text) = ko_formats::text::decode_cp949(&bytes[from..at]) {
                    visit(&text);
                }
            }
        }
        start = at + 1;
    }
    let mut run = Vec::new();
    let mut too_long = false;
    for pair in bytes.as_chunks::<2>().0 {
        let unit = u16::from_le_bytes(*pair);
        if matches!(unit, 0x09 | 0x0a | 0x0d | 0x20..=0x7e | 0xa0..=0xfffd) {
            if run.len() < MAX_LITERAL {
                run.push(unit);
            } else {
                too_long = true;
            }
            continue;
        }
        if unit < 0x20
            && !run.is_empty()
            && !too_long
            && let Ok(text) = String::from_utf16(&run)
        {
            visit(&text);
        }
        run.clear();
        too_long = false;
    }
}

/// Per source: the files read and skipped, and the string ids found and fallen back (an id's `@` forms count as
/// the id).
#[derive(Clone, Debug, Default, Serialize)]
pub(crate) struct SourceSummary {
    pub(crate) files_scanned: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) files_skipped: Vec<String>,
    pub(crate) found: BTreeSet<String>,
    pub(crate) fallback: BTreeSet<String>,
}

#[derive(Clone, Debug)]
struct Found {
    raw: String,
    text: String,
}

/// The originals found by one scan.
#[derive(Clone, Debug, Default)]
pub(crate) struct ProgramTexts {
    found: BTreeMap<String, Found>,
    summary: BTreeMap<Source, SourceSummary>,
}

impl ProgramTexts {
    /// The found original of `id` in the engine's string format.
    pub(crate) fn text(&self, id: &str) -> Option<&str> {
        self.found.get(id).map(|found| found.text.as_str())
    }

    /// `entries` with each string whose original was found replaced by it (ids without an `@` form).
    pub(crate) fn apply<'a>(
        &self,
        entries: &'a BTreeMap<String, String>,
    ) -> Cow<'a, BTreeMap<String, String>> {
        let mut entries = Cow::Borrowed(entries);
        for (id, found) in &self.found {
            if !id.contains('@') && entries.get(id).is_some_and(|text| *text != found.text) {
                entries.to_mut().insert(id.clone(), found.text.clone());
            }
        }
        entries
    }

    /// The blocked words found in the server programs (`name_filter.<n>`, in order), or `None` when none was.
    pub(crate) fn name_filter_words(&self) -> Option<Vec<String>> {
        let mut words: Vec<_> = self
            .found
            .iter()
            .filter_map(|(id, found)| {
                let index: u32 = id.strip_prefix("name_filter.")?.parse().ok()?;
                (1..=crate::cli::MAX_NAME_FILTER_WORD)
                    .contains(&found.raw.len())
                    .then_some((index, found.raw.clone()))
            })
            .collect();
        words.sort();
        (!words.is_empty()).then(|| words.into_iter().map(|(_, word)| word).collect())
    }

    /// Writes the per-source summary to the report, with a warning for each string id that fell back in a source
    /// whose programs were read. A source with no program read (no `--server-programs`, no setup tool) lists its ids
    /// as fallen back, without a warning each.
    pub(crate) fn record(&self, report: &mut Report) {
        for (source, summary) in &self.summary {
            if summary.files_scanned.is_empty() {
                continue;
            }
            for id in &summary.fallback {
                report.warnings.insert(Warning {
                    file: format!("{} programs", source.name()),
                    class: WarningClass::Absent,
                    reason: format!(
                        "program text {id} ({}) not found; the fallback text is written",
                        source.name()
                    ),
                });
            }
        }
        report.program_text.clone_from(&self.summary);
    }
}

struct Scan<'a> {
    table: &'a [Entry],
    by_hash: HashMap<[u8; 32], Vec<usize>>,
    texts: ProgramTexts,
}

impl<'a> Scan<'a> {
    fn new(table: &'a [Entry]) -> FormatResult<Self> {
        let mut by_hash = HashMap::<_, Vec<_>>::new();
        for (index, entry) in table.iter().enumerate() {
            let hash =
                parse_hash(&entry.hash).ok_or_else(|| format!("program text {}: invalid hash", entry.id))?;
            by_hash.entry(hash).or_default().push(index);
        }
        let mut texts = ProgramTexts::default();
        for source in Source::ALL {
            texts.summary.insert(source, SourceSummary::default());
        }
        Ok(Self {
            table,
            by_hash,
            texts,
        })
    }

    fn file(&mut self, source: Source, name: String, bytes: io::Result<Option<Vec<u8>>>, limit: u64) {
        let summary = self.texts.summary.get_mut(&source).expect("every source");
        match bytes {
            Ok(Some(bytes)) => {
                summary.files_scanned.push(name);
                literals(&bytes, |text| self.offer(source, text));
            }
            Ok(None) => summary
                .files_skipped
                .push(format!("{name}: larger than {limit} bytes")),
            Err(error) => summary.files_skipped.push(format!("{name}: {}", error.kind())),
        }
    }

    fn offer(&mut self, source: Source, text: &str) {
        let Some(indices) = self.by_hash.get(&digest(text)) else {
            return;
        };
        for &index in indices {
            let entry = &self.table[index];
            if entry.source != source || self.texts.found.contains_key(&entry.id) {
                continue;
            }
            if let Some(engine) = engine_text(text, &entry.placeholders) {
                self.texts.found.insert(
                    entry.id.clone(),
                    Found {
                        raw: text.to_owned(),
                        text: engine,
                    },
                );
            }
        }
    }

    fn finish(mut self) -> ProgramTexts {
        fn base(id: &str) -> &str {
            id.split_once('@').map_or(id, |(base, _)| base)
        }
        let found: BTreeSet<_> = self.texts.found.keys().map(|id| base(id).to_owned()).collect();
        for entry in self.table {
            let id = base(&entry.id);
            let summary = self.texts.summary.get_mut(&entry.source).expect("every source");
            if found.contains(id) {
                summary.found.insert(id.to_owned());
            } else {
                summary.fallback.insert(id.to_owned());
            }
        }
        self.texts
    }
}

/// `--server-programs`: the regular files directly inside `dir` (no recursion; links are skipped), by name.
pub(crate) fn server_program_files(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_file() {
            files.push(entry.path());
        }
    }
    files.sort();
    Ok(files)
}

/// Reads at most `limit` bytes of a regular file; `None` when it is larger.
pub(crate) fn read_bounded(path: &Path, limit: u64) -> io::Result<Option<Vec<u8>>> {
    if !fs::symlink_metadata(path)?.is_file() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a regular file"));
    }
    let file = File::open(path)?;
    if file.metadata()?.len() > limit {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    Ok((bytes.len() as u64 <= limit).then_some(bytes))
}

/// Scans the client's programs and the server programs for the shipped table's originals.
pub(crate) fn scan(index: &ClientIndex, server_programs: &[PathBuf]) -> FormatResult<ProgramTexts> {
    scan_with(&table()?, index, server_programs, MAX_FILE_BYTES)
}

fn scan_with(
    table: &[Entry],
    index: &ClientIndex,
    server_programs: &[PathBuf],
    limit: u64,
) -> FormatResult<ProgramTexts> {
    let mut scan = Scan::new(table)?;
    for file in index.programs() {
        let source = if file.key() == SETUP_PROGRAM {
            Source::Setup
        } else {
            Source::Client
        };
        scan.file(
            source,
            file.key().to_owned(),
            index.read_program(file, limit),
            limit,
        );
    }
    for path in server_programs {
        let name = path
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        scan.file(Source::Server, name, read_bounded(path, limit), limit);
    }
    Ok(scan.finish())
}

/// The real scanner over in-memory program files, for tests of the code that uses its results.
#[cfg(test)]
pub(crate) fn scan_files(table: &[Entry], files: Vec<(Source, &str, Vec<u8>)>) -> ProgramTexts {
    let mut scan = Scan::new(table).unwrap();
    for (source, name, bytes) in files {
        scan.file(source, name.to_owned(), Ok(Some(bytes)), MAX_FILE_BYTES);
    }
    scan.finish()
}

/// A test table entry for a synthetic original.
#[cfg(test)]
pub(crate) fn test_entry(id: &str, source: Source, original: &str, placeholders: &[&str]) -> Entry {
    Entry {
        id: id.into(),
        source,
        hash: hash(original),
        placeholders: placeholders.iter().map(|name| (*name).to_owned()).collect(),
    }
}

/// UTF-16LE bytes of a text, null-terminated.
#[cfg(test)]
pub(crate) fn utf16z(text: &str) -> Vec<u8> {
    text.encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect()
}

#[cfg(test)]
mod tests;
