//! MAP-583 (Q-2619): 1.264's text numbers. The profile keys name text rows by 1534's numbering, which 1.298 shares;
//! the 1.264 client holds some of those lines under other numbers and lacks others. For that client alone, each moved
//! number is written from the row where 1.264 holds its line, and each number it has no line for with the converter's
//! own words (marks as in 1534's row, bound the same way); every other number is taken as it is.
use ko_formats::tables::texts::{TextRow, TextTable};

/// Each moved `ko.text.<n>` and the 1.264 row that holds its line: Q-2619's, and Q-2622's (every number of the run
/// 3007 to 3033, not only those a `ko.text` key names, and the others it adds).
pub(super) const MOVED: [(u32, u32); 58] = [
    (3001, 3002),
    (3002, 3003),
    (3003, 3004),
    (3004, 3007),
    (3007, 3008),
    (3008, 3009),
    (3009, 3010),
    (3010, 3011),
    (3011, 3012),
    (3012, 3013),
    (3013, 3014),
    (3014, 3015),
    (3015, 3016),
    (3016, 3017),
    (3017, 3018),
    (3018, 3019),
    (3019, 3020),
    (3020, 3021),
    (3021, 3022),
    (3022, 3023),
    (3023, 3024),
    (3024, 3025),
    (3025, 3026),
    (3026, 3027),
    (3027, 3028),
    (3028, 3029),
    (3029, 3030),
    (3030, 3031),
    (3031, 3032),
    (3032, 3033),
    (3033, 3034),
    (3034, 3101),
    (3101, 3102),
    (3102, 3103),
    (3103, 3201),
    (3201, 2909),
    (7806, 6804),
    (11339, 10613),
    (11344, 10613),
    (11347, 10613),
    (11351, 10613),
    (11354, 10613),
    (11355, 10613),
    (11346, 9014),
    (11901, 3103),
    (11902, 3102),
    (2910, 2911),
    (2911, 2912),
    (2912, 2950),
    (2913, 2914),
    (2950, 2913),
    (4559, 4545),
    (7599, 7600),
    (8804, 8803),
    (8805, 8804),
    (8904, 8903),
    (8905, 8904),
    (15202, 6806),
];

/// Each `ko.text.<n>` 1.264 has no line for, and the converter's own words for it.
pub(super) const OWN: [(u32, &str); 18] = [
    (1501, "Characters can't be deleted at the moment."),
    (2714, "Leader"),
    (2715, "Member"),
    (2716, "Officer"),
    (2717, "Suspended"),
    (2718, "Trainee"),
    (2720, "Deputy leader"),
    (2732, "You don't meet the requirements for leading a clan yet."),
    (2733, "Registering a clan symbol costs %d coins."),
    (2734, "%s has come online."),
    (2735, "%s has gone offline."),
    (2801, "The lever is now on."),
    (2802, "The lever is now off."),
    (2905, "Could not reach the %s server. (%d)"),
    (2906, "Reached the %s server, but logging in failed. (%d)"),
    (2908, "The chosen server reported an error."),
    (2909, "No connection"),
    (2914, "This account is blocked. The connection will close."),
];

/// The 1.264 client's text table renumbered to 1534's numbering. Each moved number takes its row's text as the client
/// read it; a row the client lacks leaves the number as it was, and is returned to be reported. Each number without a
/// line takes the converter's words, added when the client has no row of that number.
pub(super) fn renumber(texts: &TextTable) -> (TextTable, Vec<(u32, u32)>) {
    let read: std::collections::BTreeMap<u32, &str> =
        texts.rows.iter().map(|row| (row.id, row.text.as_str())).collect();
    let mut missing = Vec::new();
    let mut moved = std::collections::BTreeMap::new();
    for (number, from) in MOVED {
        match read.get(&from) {
            Some(text) => {
                moved.insert(number, (*text).to_owned());
            }
            None => missing.push((number, from)),
        }
    }
    for (number, text) in OWN {
        moved.insert(number, text.to_owned());
    }
    let mut rows: Vec<TextRow> = texts
        .rows
        .iter()
        .map(|row| TextRow {
            id: row.id,
            text: moved.remove(&row.id).unwrap_or_else(|| row.text.clone()),
        })
        .collect();
    rows.extend(moved.into_iter().map(|(id, text)| TextRow { id, text }));
    let table = TextTable {
        rows,
        duplicate_rows: texts.duplicate_rows,
        trailing_bytes: texts.trailing_bytes,
    };
    (table, missing)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(rows: &[(u32, &str)]) -> TextTable {
        TextTable {
            rows: rows
                .iter()
                .map(|(id, text)| TextRow {
                    id: *id,
                    text: (*text).to_owned(),
                })
                .collect(),
            duplicate_rows: 0,
            trailing_bytes: 0,
        }
    }

    /// MAP-583 (Q-2619): a moved number takes its 1.264 row's text, one whose row the client lacks stays and is
    /// returned, a number without a line takes the converter's words (added when absent), and the rest stay.
    #[test]
    fn map_583_q_2619_renumbering() {
        let texts = table(&[
            (3001, "one"),
            (3002, "two"),
            (3003, "three"),
            (2714, "x"),
            (5, "other"),
        ]);
        let (renumbered, missing) = renumber(&texts);
        let text = |id: u32| {
            renumbered
                .rows
                .iter()
                .find(|row| row.id == id)
                .map(|row| row.text.as_str())
        };
        assert_eq!(text(3001), Some("two"));
        assert_eq!(text(3002), Some("three"));
        assert_eq!(text(3003), Some("three"), "row 3004 is missing, so 3003 stays");
        assert!(missing.contains(&(3003, 3004)));
        assert_eq!(text(2714), Some("Leader"));
        assert_eq!(text(2735), Some("%s has gone offline."));
        assert_eq!(text(5), Some("other"));
        assert_eq!(renumbered.rows.len(), texts.rows.len() + OWN.len() - 1);
        // Each number appears once in the tables, and no number is both moved and written.
        let moved: std::collections::BTreeSet<u32> = MOVED.iter().map(|(number, _)| *number).collect();
        let own: std::collections::BTreeSet<u32> = OWN.iter().map(|(number, _)| *number).collect();
        assert_eq!((moved.len(), own.len()), (MOVED.len(), OWN.len()));
        assert!(moved.is_disjoint(&own));
    }

    /// The stock text table of a client folder, found case-insensitively.
    fn stock_texts(client: &std::path::Path) -> TextTable {
        let find = |dir: &std::path::Path, name: &str| {
            std::fs::read_dir(dir)
                .unwrap()
                .flatten()
                .map(|entry| entry.path())
                .find(|path| {
                    path.file_name()
                        .is_some_and(|file| file.eq_ignore_ascii_case(name))
                })
                .unwrap_or_else(|| panic!("{name} in {}", dir.display()))
        };
        let path = find(&find(client, "data"), "texts_us.tbl");
        TextTable::read(std::fs::File::open(path).unwrap()).unwrap()
    }

    /// MAP-583 (Q-2619), over the real clients (`CS_KO_CLIENTS_DIR`, folders `<version>/client`): each moved number's
    /// text, renumbered from 1.264's table, equals 1.298's (or, where 1.298's holds another line, 1534's) under the same
    /// number once case, spaces and punctuation are dropped, and each moved or written text holds the marks 1.298's row
    /// holds, so they bind the same way.
    #[test]
    fn map_583_q_2619_moved_texts_match_the_1298_client() {
        let Some(root) = std::env::var_os("CS_KO_CLIENTS_DIR") else {
            eprintln!("SKIPPED: CS_KO_CLIENTS_DIR is not set");
            return;
        };
        let root = std::path::Path::new(&root);
        let (renumbered, missing) = renumber(&stock_texts(&root.join("1264/client")));
        let reference = stock_texts(&root.join("1298/client"));
        // Q-2622: where 1.298's row holds another line too, the 1534 client's is the line (when the folder holds it).
        let current = root
            .join("1534/client")
            .is_dir()
            .then(|| stock_texts(&root.join("1534/client")));
        assert!(missing.is_empty(), "{missing:?}");
        let text = |table: &TextTable, id: u32| {
            table
                .rows
                .iter()
                .find(|row| row.id == id)
                .map(|row| row.text.clone())
                .unwrap_or_default()
        };
        let plain = |text: &str| -> String {
            text.chars()
                .filter(|c| c.is_alphanumeric())
                .flat_map(char::to_lowercase)
                .collect()
        };
        let marks = |text: &str| -> Vec<char> {
            let mut found = Vec::new();
            let mut chars = text.chars().peekable();
            while let Some(c) = chars.next() {
                if c == '%' {
                    while let Some(&next) = chars.peek() {
                        chars.next();
                        if next.is_ascii_alphabetic() {
                            found.push(next);
                            break;
                        }
                    }
                }
            }
            found
        };
        // Q-2622: a number whose 1.298 row is itself lacking, or that takes the converter's words whatever it holds,
        // has no line of 1.298's to compare with.
        let compared = |number: u32| {
            !super::super::older_words::lacking(&text(&reference, number))
                && !super::super::older_words::ROWS
                    .iter()
                    .any(|&(row, _, always)| always && row == number)
        };
        let mut problems = Vec::new();
        for (number, _) in MOVED {
            let (ours, theirs) = (text(&renumbered, number), text(&reference, number));
            let in_1534 = current.as_ref().map(|table| text(table, number));
            let matched = plain(&ours) == plain(&theirs)
                || in_1534.as_ref().is_some_and(|line| plain(&ours) == plain(line));
            if compared(number) && !matched {
                problems.push(format!(
                    "ko.text.{number}: {} chars, 1.298's {}, 1534's {:?}",
                    ours.len(),
                    theirs.len(),
                    in_1534.map(|line| line.len())
                ));
            }
        }
        for number in MOVED
            .iter()
            .map(|(number, _)| *number)
            .chain(OWN.iter().map(|(number, _)| *number))
        {
            let (ours, theirs) = (text(&renumbered, number), text(&reference, number));
            if compared(number) && marks(&ours) != marks(&theirs) {
                problems.push(format!(
                    "ko.text.{number}: marks {:?}, 1.298's {:?}",
                    marks(&ours),
                    marks(&theirs)
                ));
            }
        }
        assert!(problems.is_empty(), "{problems:#?}");
    }
}
