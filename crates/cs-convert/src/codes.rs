//! CONV-086: the stable codes beside every warning, error and `why` in `scan --json`, `inventory.json` and
//! `report.json`, and what each means: `cs-convert explain <code>`. A code names a kind of problem; the rule a
//! sentence cites goes beside it as `rule`.

use serde::Serialize;

/// What one code means, whether it matters in the game, and what to do.
#[derive(Debug, Serialize)]
pub struct Explanation {
    pub code: &'static str,
    pub means: &'static str,
    pub in_game: &'static str,
    pub to_do: &'static str,
}

const fn entry(
    code: &'static str,
    means: &'static str,
    in_game: &'static str,
    to_do: &'static str,
) -> Explanation {
    Explanation {
        code,
        means,
        in_game,
        to_do,
    }
}

const NOTHING: &str = "Nothing.";
const NO_EFFECT: &str = "No: the release doesn't need it.";

/// Every code, in alphabetical order.
pub const EXPLANATIONS: &[Explanation] = &[
    entry(
        "archive_packed",
        "An archive (zip, rar, 7z, tar and the like) the converter does not open.",
        "Whatever is inside is not converted.",
        "Unpack it into a new folder and scan again.",
    ),
    entry(
        "carried_by_all",
        "A file nothing refers to, in the release only because the run had --all.",
        "No: nothing in the game names it.",
        NOTHING,
    ),
    entry(
        "checksum_list",
        "A checksum list in the server folder, not part of the export.",
        NO_EFFECT,
        NOTHING,
    ),
    entry(
        "client_unreadable",
        "A folder that looks like a game client, but its file index could not be built.",
        "The client cannot be converted.",
        "Check the folder is complete; the evidence says what failed.",
    ),
    entry(
        "client_version_unknown",
        "No version fingerprint settles the client's version.",
        "The client cannot be converted until its version is known.",
        "Scan or convert again with --client-version.",
    ),
    entry(
        "conversion_stopped",
        "The conversion stopped before writing a package.",
        "There is no release.",
        "Read convert/report.json's errors; --strict stops at the first problem.",
    ),
    entry(
        "depth_limit",
        "The scan stopped 8 folders deep.",
        "Files deeper down were not looked at.",
        "Scan the deeper folder on its own.",
    ),
    entry(
        "entry_limit",
        "The scan stopped after 500,000 entries.",
        "Files after that were not looked at.",
        "Scan a smaller folder.",
    ),
    entry(
        "file_convert_failed",
        "A file was read but its conversion failed.",
        "What it holds is missing from the game.",
        "Send the support ZIP if it is a stock file.",
    ),
    entry(
        "file_damaged",
        "A file the conversion needed, which its reader refused.",
        "What it holds is missing from the game.",
        "Check the file against a fresh copy of the client or server; send the support ZIP if it is a stock file.",
    ),
    entry(
        "file_failed",
        "A file the conversion needed, read but not converted.",
        "What it holds is missing from the game.",
        "Send the support ZIP if it is a stock file.",
    ),
    entry(
        "file_output_failed",
        "A converted file could not be written.",
        "What it holds is missing from the release.",
        "Check the output folder's free space and permissions, then run again.",
    ),
    entry(
        "file_read_failed",
        "A file the conversion needed could not be read.",
        "What it holds is missing from the game.",
        "Check the file against a fresh copy; send the support ZIP if it is a stock file.",
    ),
    entry(
        "file_unknown",
        "A file the conversion needed, of a layout the converter does not know.",
        "What it holds is missing from the game.",
        "Send the support ZIP.",
    ),
    entry(
        "file_validate_failed",
        "A converted file failed the engine's checks.",
        "What it holds is missing from the release.",
        "Send the support ZIP.",
    ),
    entry(
        "input_absent",
        "An input a mapping reads is absent; the documented value for an absent input is written.",
        "Usually a small difference: the rule named beside it says what the absent value gives.",
        NOTHING,
    ),
    entry(
        "inventoried_only",
        "A source listed but not converted: the conversion takes the first client and the first server data.",
        NO_EFFECT,
        "Put the source you want converted first.",
    ),
    entry(
        "later_client_needs_1534_client",
        "A later client, with no 1534 client beside it.",
        "A later client converts only with a 1534 client's windows.",
        "Add a 1534 client.",
    ),
    entry(
        "later_client_windows_are_1534",
        "The proposal puts a 1534 client's windows under a later client.",
        "The windows look like 1534's, not the later client's.",
        NOTHING,
    ),
    entry(
        "later_file_refused",
        "A later client's file its reader refused.",
        "What it holds is missing from the game.",
        NOTHING,
    ),
    entry(
        "links_skipped",
        "The scan skipped links (symbolic links) rather than follow them.",
        "Files behind a link were not looked at.",
        "Scan the folder the link points to.",
    ),
    entry(
        "log_or_settings",
        "A log or settings file: not read as data.",
        NO_EFFECT,
        NOTHING,
    ),
    entry(
        "lua_quests_not_read",
        "Lua quest scripts, which the converter does not read yet.",
        "Quests that rely on them are left out.",
        NOTHING,
    ),
    entry(
        "no_client",
        "No game client was found.",
        "There is nothing to convert.",
        "Add the client's folder (the one holding its program and its data folder) and scan again.",
    ),
    entry(
        "no_quest_scripts",
        "The server source has no zone event scripts.",
        "Quests that rely on them are left out.",
        NOTHING,
    ),
    entry(
        "no_server_data",
        "A client alone: no server data.",
        "The world and items convert; monsters, shops and quests do not.",
        "Add the server's database backup or export.",
    ),
    entry(
        "not_a_kind_read",
        "Not a kind of file the converter reads.",
        NO_EFFECT,
        NOTHING,
    ),
    entry(
        "not_converted",
        "A file whose contents are deliberately not converted; the rule beside it says why.",
        "What it holds is not in the game, by design.",
        NOTHING,
    ),
    entry(
        "not_game_data",
        "A file the client wrote for itself, such as a cached clan symbol: not game data.",
        NO_EFFECT,
        NOTHING,
    ),
    entry(
        "not_referenced",
        "No file or table the converter reads refers to it.",
        "No: nothing in the game names it. --all converts it anyway.",
        NOTHING,
    ),
    entry(
        "other_backup",
        "A game table in a backup the conversion did not read, because it took another source.",
        NO_EFFECT,
        "Put the backup you want converted first.",
    ),
    entry(
        "personal",
        "A table of accounts, characters, clans, mail or logs: player data, never read or copied.",
        "No: the game starts with a fresh database.",
        NOTHING,
    ),
    entry(
        "program",
        "A program or library: never read as data, and never run.",
        NO_EFFECT,
        NOTHING,
    ),
    entry(
        "quest_scripts_other_database",
        "Many of the Lua quest scripts' SaveEvent calls name a helper row the server database doesn't have.",
        "The scripts and the database don't belong together; those events are left out.",
        "Give the scripts that came with this database, or the database that came with these scripts.",
    ),
    entry(
        "quests_outside_server",
        "Zone event scripts outside the server folder, which the converter does not read there.",
        "Quests that rely on them are left out.",
        "Put a copy under quests/ in the server folder.",
    ),
    entry(
        "reader_refused_not_needed",
        "A file its reader refuses, which the release does not need.",
        NO_EFFECT,
        NOTHING,
    ),
    entry(
        "reference_failed_to_convert",
        "A file another file names, which failed to convert.",
        "The thing that names it shows without it.",
        "See the file's own error.",
    ),
    entry(
        "reference_failed_to_read",
        "A file another file names, which could not be read.",
        "The thing that names it shows without it.",
        "See the file's own error.",
    ),
    entry(
        "reference_ignored",
        "A file another file names, of a kind the converter ignores.",
        "The thing that names it shows without it.",
        NOTHING,
    ),
    entry(
        "reference_not_indexed",
        "A file another file names, which the client does not hold. Stock clients name some files they lack.",
        "The thing that names it shows without it, as in the stock client.",
        NOTHING,
    ),
    entry(
        "reference_program",
        "A file another file names, which is a program or library.",
        "The thing that names it shows without it.",
        NOTHING,
    ),
    entry(
        "reference_unsupported_format",
        "A file another file names, in a format the converter does not read.",
        "The thing that names it shows without it.",
        NOTHING,
    ),
    entry(
        "server_row_adjusted",
        "A server data row kept with a change: a value out of range clamped, a duplicate dropped, or the like.",
        "Usually a small difference; the rule named beside it says which.",
        NOTHING,
    ),
    entry(
        "server_row_refused",
        "A server data row the conversion could not take.",
        "What the row holds (a spawn, an item, a quest step) is missing from the game.",
        "Check the row in the server data; the sentence names its table and line.",
    ),
    entry(
        "server_unreadable",
        "The converter cannot read a server source.",
        "There is no server data to convert.",
        "Check the folder or backup is complete; the evidence says what failed.",
    ),
    entry(
        "spawns_dropped",
        "Spawn rows the conversion could not place.",
        "Those monsters and NPCs are missing.",
        "The sentence says why for each; often their zone's client row is missing.",
    ),
    entry(
        "stock_defect",
        "A known defect of the stock files; the documented fallback is written.",
        "Usually no: the stock game has the same defect.",
        NOTHING,
    ),
    entry(
        "table_not_read",
        "A backup table the converter does not read.",
        NO_EFFECT,
        NOTHING,
    ),
    entry(
        "unused_other",
        "A file the conversion does not use, for the reason its sentence gives.",
        NO_EFFECT,
        NOTHING,
    ),
    entry(
        "version_contradicted",
        "A version option the source's own fingerprints contradict.",
        "The source is read as the option says; tables may be misread.",
        "Check the option; leave it out to use the detected version.",
    ),
    entry(
        "versions_differ",
        "The client and the server data are of different versions.",
        "Mixed versions convert only where a look allows it.",
        "Use a client of the server data's version, or a look scan proposes.",
    ),
    entry(
        "zones_without_server_map",
        "Zones with no server map: they convert from the client's own ground and walls.",
        "They play, and keep their monsters.",
        "Look for the server's map folder and give it to --server-maps.",
    ),
];

/// The explanation of `code`, if it is one.
pub fn explain(code: &str) -> Option<&'static Explanation> {
    EXPLANATIONS.iter().find(|explanation| explanation.code == code)
}

/// The rule a sentence starts with (`MAP-673 check 1: ...` gives `MAP-673`).
pub fn rule(reason: &str) -> Option<&str> {
    let word = reason.split([' ', ':', ',', ';']).next()?;
    let (letters, digits) = word.split_once('-')?;
    (letters.len() >= 2
        && letters.bytes().all(|byte| byte.is_ascii_uppercase())
        && digits.bytes().next().is_some_and(|byte| byte.is_ascii_digit())
        && digits.bytes().all(|byte| byte.is_ascii_alphanumeric()))
    .then_some(word)
}

/// The code of an inventory entry from its status and `why`; none for a converted file with no `why`.
pub(crate) fn inventory(status: &str, why: Option<&str>) -> Option<&'static str> {
    let why = why.unwrap_or_default();
    Some(match status {
        "unknown" => "file_unknown",
        "damaged" => "file_damaged",
        "failed" => "file_failed",
        "personal" => "personal",
        "converted" if why.is_empty() => return None,
        "converted" => "carried_by_all",
        _ => [
            ("a cached clan symbol", "not_game_data"),
            ("a checksum list", "checksum_list"),
            ("a known stock defect", "stock_defect"),
            ("a log or settings file", "log_or_settings"),
            ("a program or library", "program"),
            ("inventoried only", "inventoried_only"),
            ("its reader refuses it", "reader_refused_not_needed"),
            ("not a kind of file", "not_a_kind_read"),
            ("not a table the converter reads", "table_not_read"),
            ("not converted", "not_converted"),
            ("not read: the conversion took another", "other_backup"),
            ("not referenced", "not_referenced"),
        ]
        .into_iter()
        .find(|(start, _)| why.starts_with(start))
        .map_or("unused_other", |(_, code)| code),
    })
}

/// Writes `code` and, when the sentence cites one, `rule` into a struct being serialised.
pub(crate) fn serialize_code<S: serde::ser::SerializeStruct>(
    state: &mut S,
    code: &'static str,
    reason: &str,
) -> Result<(), S::Error> {
    state.serialize_field("code", code)?;
    match rule(reason) {
        Some(rule) => state.serialize_field("rule", rule),
        None => state.skip_field("rule"),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use crate::report::{ErrorStage, MissingReason, WarningClass};

    /// Every code the converter gives: those the report's classes, stages and reasons map to, the inventory's, the
    /// summary's and `scan`'s.
    fn given() -> BTreeSet<&'static str> {
        let mut codes = BTreeSet::new();
        for class in [
            WarningClass::KnownDefect,
            WarningClass::Absent,
            WarningClass::Version,
        ] {
            codes.insert(class.code());
        }
        for stage in [
            ErrorStage::Read,
            ErrorStage::Convert,
            ErrorStage::Validate,
            ErrorStage::Output,
        ] {
            codes.insert(stage.code());
        }
        for reason in [
            MissingReason::NotIndexed,
            MissingReason::Ignored,
            MissingReason::ExecutableOrLibrary,
            MissingReason::UnsupportedFormat,
            MissingReason::FailedToRead,
            MissingReason::FailedToConvert,
        ] {
            codes.insert(reason.code());
        }
        codes.insert(crate::report::LATER_FILE_REFUSED);
        codes.extend([crate::server::ROW_REFUSED, crate::server::ROW_ADJUSTED]);
        for status in ["unknown", "damaged", "failed", "personal", "converted"] {
            codes.extend(super::inventory(status, Some("carried by --all")));
        }
        for why in [
            "a cached clan symbol the client wrote: not game data",
            "a checksum list, not part of the export",
            "a known stock defect leaves it unavailable (CONV-032)",
            "a log or settings file: not read as data (CONV-011)",
            "a program or library: never read as data (CONV-011)",
            "inventoried only: the conversion takes the first source of each role (CONV-080)",
            "its reader refuses it (x); the release does not need it",
            "not a kind of file the converter reads; the release does not need it",
            "not a table the converter reads; the release does not need it",
            "not converted (MAP-700)",
            "not read: the conversion took another source or backup",
            "not referenced: no file or table the converter reads refers to it (CONV-012)",
            "cannot be read: x",
        ] {
            codes.extend(super::inventory("unused", Some(why)));
        }
        codes.extend(crate::cli::summary_codes());
        codes.extend(crate::cli::scan_codes());
        codes
    }

    /// CONV-086: every code has an explanation, and every explanation a code.
    #[test]
    fn conv_086_every_code_is_explained_and_every_explanation_is_a_code() {
        let explained: BTreeSet<&str> = super::EXPLANATIONS
            .iter()
            .map(|explanation| explanation.code)
            .collect();
        let given = given();
        let unexplained: Vec<_> = given.difference(&explained).collect();
        let unused: Vec<_> = explained.difference(&given).collect();
        assert!(
            unexplained.is_empty(),
            "codes with no explanation: {unexplained:?}"
        );
        assert!(unused.is_empty(), "explanations of no code: {unused:?}");
        let order: Vec<&str> = super::EXPLANATIONS
            .iter()
            .map(|explanation| explanation.code)
            .collect();
        let mut sorted = order.clone();
        sorted.sort_unstable();
        assert_eq!(order, sorted, "in alphabetical order");
        for explanation in super::EXPLANATIONS {
            assert!(
                explanation
                    .code
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_'),
                "{} is snake_case",
                explanation.code
            );
            for text in [explanation.means, explanation.in_game, explanation.to_do] {
                assert!(text.ends_with('.'), "{}: {text}", explanation.code);
            }
        }
    }

    #[test]
    fn conv_086_a_rule_is_read_from_the_sentence() {
        assert_eq!(super::rule("MAP-673 check 1: x"), Some("MAP-673"));
        assert_eq!(super::rule("SVD-103: a row"), Some("SVD-103"));
        assert_eq!(super::rule("MAP-198C, the look"), Some("MAP-198C"));
        assert_eq!(super::rule("not a rule"), None);
        assert_eq!(super::rule("A-1 too short"), None);
    }

    /// CONV-086: each report entry carries its code, and its rule when the sentence cites one.
    #[test]
    fn conv_086_report_entries_carry_code_and_rule() {
        let warning = crate::report::Warning {
            file: "a".into(),
            class: WarningClass::KnownDefect,
            reason: "MAP-358 check 1: x".into(),
        };
        let value = serde_json::to_value(&warning).unwrap();
        assert_eq!(value["code"], "stock_defect");
        assert_eq!(value["rule"], "MAP-358");
        assert_eq!(value["class"], "known_defect");
        let error = crate::report::FileError {
            file: "b".into(),
            stage: ErrorStage::Read,
            reason: "no rule here".into(),
        };
        let value = serde_json::to_value(&error).unwrap();
        assert_eq!(value["code"], "file_read_failed");
        assert!(value.get("rule").is_none());
        let back: crate::report::FileError = serde_json::from_value(value).unwrap();
        assert_eq!(back, error, "a report read back ignores its codes");
    }
}
