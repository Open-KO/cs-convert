//! 52 `[[warp]]`, "Warp texts in English" (Q-2288): the stock server maps' warp names and notices are partly Chinese
//! (GBK) and partly Korean, so a cp949 reading shows the Chinese ones as nonsense. A name is matched against a fixed
//! table of encoded texts, kept here as hashes only, and the English name a match gives is the client's own text
//! with that name's hash: no place name is written into the converter. A notice that is not English is rewritten
//! around the name.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use sha2::{Digest, Sha256};

/// A converted warp whose name or notice holds a byte above 0x7F, resolved once the client's texts are written.
#[derive(Clone, Debug)]
pub(crate) struct PendingWarp {
    pub(crate) zone: u16,
    pub(crate) warp: u32,
    pub(crate) name_id: String,
    pub(crate) notice_id: String,
    /// The table's English name for the warp's name ([`WARP_ENGLISH`] index), when it matched.
    pub(crate) english: Option<usize>,
    /// Whether the stored name is English: no byte above 0x7F.
    pub(crate) name_is_english: bool,
    /// Whether the stored notice holds a byte above 0x7F.
    pub(crate) notice_is_foreign: bool,
    pub(crate) price: u32,
}

impl PendingWarp {
    /// The warp's entry when its name or notice needs the rule, else `None`.
    pub(crate) fn of(
        zone: u16,
        warp: u32,
        name: (&str, &[u8]),
        notice: (&str, &[u8]),
        price: u32,
    ) -> Option<Self> {
        let name_is_english = name.1.is_ascii();
        let notice_is_foreign = !notice.1.is_ascii();
        (!name_is_english || notice_is_foreign).then(|| Self {
            zone,
            warp,
            name_id: name.0.to_owned(),
            notice_id: notice.0.to_owned(),
            english: match_in(&WARP_TEXTS, name.1),
            name_is_english,
            notice_is_foreign,
            price,
        })
    }
}

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The table row's English name for a name's stored bytes: the bytes, trailing spaces removed, match a text's
/// encoding whole; when they do not and the last byte is above 0x7F (a stray half character), the bytes without it
/// match a text's encoding, or the bytes match a text's encoding without its last byte.
fn match_in(table: &[(&str, &str, usize)], bytes: &[u8]) -> Option<usize> {
    let end = bytes
        .iter()
        .rposition(|&byte| byte != b' ')
        .map_or(0, |at| at + 1);
    let name = &bytes[..end];
    if name.is_empty() {
        return None;
    }
    let whole = digest(name);
    if let Some(&(_, _, english)) = table.iter().find(|(text, _, _)| *text == whole) {
        return Some(english);
    }
    if name.last().is_some_and(|&byte| byte > 0x7f) {
        let shorter = digest(&name[..name.len() - 1]);
        if let Some(&(_, _, english)) = table.iter().find(|(text, _, _)| *text == shorter) {
            return Some(english);
        }
        if let Some(&(_, _, english)) = table.iter().find(|(_, cut, _)| *cut == whole) {
            return Some(english);
        }
    }
    None
}

/// `price` with its thousands grouped by commas.
fn grouped(price: u32) -> String {
    let digits = price.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// Writes the English names and notices of `pending` into `entries`, the strings file's entries once the client's
/// texts are in it. A matched name takes the entry whose text hashes as its English name, from the client's own texts,
/// else from the converted maps' warp names that are English already (Q-2615); a name that is not English and
/// matches nothing, or whose English name neither source holds, is kept and reported once, and never stops the
/// conversion (Q-2615). A notice that is not English becomes "You will be transported to {name}." (with the fee for
/// a price above 0) when the warp has an English name, and is kept otherwise.
pub(crate) fn resolve(
    entries: &mut BTreeMap<String, String>,
    pending: &[PendingWarp],
    report: impl FnMut(&Path, String),
) {
    resolve_in((&WARP_ENGLISH, &WARP_ENGLISH_ALSO), entries, pending, report);
}

fn resolve_in(
    (english_names, also): (&[&str], &[(&str, usize)]),
    entries: &mut BTreeMap<String, String>,
    pending: &[PendingWarp],
    mut report: impl FnMut(&Path, String),
) {
    if pending.is_empty() {
        return;
    }
    // Each English name's hash, and those of its other spellings after it (Q-2488).
    let wanted: BTreeMap<&str, (usize, usize)> = english_names
        .iter()
        .enumerate()
        .map(|(at, hash)| (*hash, (at, 0)))
        .chain(also.iter().map(|(hash, at)| (*hash, (*at, 1))))
        .collect();
    let mut names: BTreeMap<usize, (usize, String)> = BTreeMap::new();
    for (id, text) in entries.iter() {
        if id.starts_with("ko.warp.") {
            continue;
        }
        // Q-2290: the client's texts are compared, and written, with their outer spaces removed.
        let text = text.trim_matches(' ');
        if let Some(&(at, rank)) = wanted.get(digest(text.as_bytes()).as_str())
            && names.get(&at).is_none_or(|(kept, _)| rank < *kept)
        {
            names.insert(at, (rank, text.to_owned()));
        }
    }
    // Q-2615: a name the client's texts lack may stand in English among the converted maps' own warp names (a warp
    // name that is ASCII already, not one of the names being resolved).
    let resolving: BTreeSet<&str> = pending
        .iter()
        .filter(|warp| !warp.name_is_english)
        .map(|warp| warp.name_id.as_str())
        .collect();
    let mut from_maps: BTreeMap<usize, (usize, String)> = BTreeMap::new();
    for (id, text) in entries.iter() {
        if !id.starts_with("ko.warp.") || !id.ends_with(".name") || resolving.contains(id.as_str()) {
            continue;
        }
        let text = text.trim_matches(' ');
        if !text.is_ascii() {
            continue;
        }
        if let Some(&(at, rank)) = wanted.get(digest(text.as_bytes()).as_str())
            && !names.contains_key(&at)
            && from_maps.get(&at).is_none_or(|(kept, _)| rank < *kept)
        {
            from_maps.insert(at, (rank, text.to_owned()));
        }
    }
    names.extend(from_maps);
    let names: BTreeMap<usize, String> = names.into_iter().map(|(at, (_, text))| (at, text)).collect();
    for warp in pending {
        let file = format!("zones/{}.cszsrv", warp.zone);
        let english = warp.english.and_then(|at| names.get(&at).cloned());
        match (warp.english, &english) {
            (Some(_), None) => report(
                Path::new(&file),
                format!(
                    "52 (Q-2288, Q-2615): warp {} matches the warp text table, but neither the client's texts nor \
                     the maps' warp names hold its English name; its name is kept",
                    warp.warp
                ),
            ),
            (None, None) if !warp.name_is_english => report(
                Path::new(&file),
                format!(
                    "52 (Q-2288): warp {} has a name outside ASCII that matches no warp text; it is kept",
                    warp.warp
                ),
            ),
            _ => {}
        }
        if let Some(name) = &english {
            entries.insert(warp.name_id.clone(), name.clone());
        }
        let name = english.or_else(|| {
            warp.name_is_english
                .then(|| entries.get(&warp.name_id).cloned())
                .flatten()
        });
        if warp.notice_is_foreign
            && let Some(name) = name
        {
            let mut notice = format!("You will be transported to {name}.");
            if warp.price > 0 {
                notice.push_str(&format!(" The transport fee is {} Noahs.", grouped(warp.price)));
            }
            entries.insert(warp.notice_id.clone(), notice);
        }
    }
}

/// 52 `[[warp]]` (Q-2288, Q-2290): each table text by the SHA-256 of its encoded bytes and of those bytes without their last
/// byte, with the index of its English name in [`WARP_ENGLISH`]. Only the hashes are kept here.
const WARP_TEXTS: [(&str, &str, usize); 27] = [
    (
        "1c0014abd33364d0d2b6dbf54d296d4dae1f31df453b1c57a656c1c97a06980b",
        "69cb27c9113fae5d0c0f0286089472ebd6020802566e48633728a0d0cef706d6",
        0,
    ),
    (
        "7b9a06c59153cf4ceb6f9f6553b1622af558eff057862510b65e3a729db631aa",
        "994b5cd6c3ee9b85c675c1c1865d4377b1187a7e3b3d82ec53120eec029aaadb",
        1,
    ),
    (
        "210a5b1cf0ae46ec40fde1e76b36d0b53d5e9be77f86d8a21047450f9b791e58",
        "91d5e9ee37ea5324a0ff7dadb9566c8c9eb1f76e5d179bc759fec5f8e4464d79",
        1,
    ),
    (
        "23cb2f30239603c2235d0f2986ddfba6b7de43467e7029251e1fd9630916f655",
        "725b41f9f52fe86f79221661664317acaecf2c38594e7daabc859df473bdaa02",
        2,
    ),
    (
        "8a0f8a7e6c948209402ee59c694222350430fa4b17c77b616f5648a2edb71838",
        "ef2d3b25bfd922911ab917e35da8449ed3924fcaf8c35773e000e7ee51098050",
        3,
    ),
    (
        "10d065dc2e097f9e607268ba9a4802295addbfe22d7993c8086255cf114237e1",
        "39cd35a49eb48c0d0032eb74badd4b91ec0f2efe3851f5b7d3444c23214358f3",
        3,
    ),
    (
        "75123e80d032a05a7d0d30cf6b717186f96b5a067122126fac2937746e1f2d28",
        "380a1da1b35d138a420b30175f5d50c19b33a0f35a91ed55b4b5090ba2982915",
        4,
    ),
    (
        "4789b123ce74aab7a063c9877ba3c8ae272e290ae45ffa201d960da37bb04972",
        "7f8b818846d2ebaf40e1e21c4742ba7e77f570fa983d348c84501b7afe4ad8f4",
        5,
    ),
    (
        "b52c44da43bf3dc28f71fa2d232382aafc1a44aef71d3ee9ea31d20deb28dd52",
        "c8400c6eb1b814f500afce0f734ae33c27bc0cd85beba5215a9cd6ca0e991e9f",
        6,
    ),
    (
        "70f88cc4c2715d8e508c3dc8d48fb526b9bd8734891857cca742c47477d6cead",
        "cb3eb043cb0d8da0c7d74fce9e260af00e590ea2128d4e3cc2c7f3af01f895ed",
        7,
    ),
    (
        "9f969b599a2379834056f4fd2f35b0876c276c9276637ef9062a6996546dd77e",
        "743a4167693014ea3f01d84c5096aeb860fd7d33b7b3052cc16d7de73246ad2a",
        8,
    ),
    (
        "224dd3b90f9f2b38a596e7c501bd6b2cefbd50bf7e7aa69ab2e984828100b75c",
        "b235725ca012412d23af73b140a614ff4f9555707ee5940c44b63323fb8b24c9",
        9,
    ),
    (
        "e3715a503471182e0e6bcd6a3badc740a6aecf8f4c4538586f7bce7618628432",
        "6b26214e529617b74c1db1e92b2db3c2e739ee0e593451ac33b1eb286bb4c482",
        10,
    ),
    (
        "7460b076910e695203b796d913c9ecdbba3a6ddea00449cfc78eba3b69de650d",
        "7007e8db32c853586aa2595dd0098313498294d32549d31cc9866346de0dcf33",
        11,
    ),
    (
        "57e9ed89dfd676e6415360baa4c1f3f61242a6d5e68bd33bfe45ac735d732575",
        "915bfd7441e00a5ad3af03f795858c7607e93a79b74a5ecd4b0018d1e5261cfa",
        12,
    ),
    (
        "2afe64866fb8ab43b5e72e163bf5a4dce39733b47d86fb4c5c6aa5b9fe216d3a",
        "e92b019d898b4ab0f56277138ca3730de21f8e2cfec84c3052cb3009806f1f3d",
        13,
    ),
    (
        "76a8c2d675eb4551b6396f9d89a0e8130174ae81145103feaf59738cac001e4c",
        "b2af5763b4c80b2e0af9b257fcf7a59d3b7e3e50da15f26b0f7816dc8e5f5d9a",
        13,
    ),
    (
        "11d61e7d588d168b2a211c394733330616a9722bc46f0979ad43229f562b394f",
        "0cba27d4af27a23e10e1fe4006689cf84042f9937502f181ce5e25045cc84fdf",
        13,
    ),
    (
        "16f26281529b96b64047bf1db774caf3750a1f94548015d6c3d37008d907b95c",
        "914d4683bbe7d41b00dbe46a6fbe57e821937af57018cc78839210c642dedbb8",
        14,
    ),
    (
        "b979d1095c343cff9a8cb7f2db60e6ecfec082ddef1a574ce36e7af94e202fa1",
        "00d7321fc0e9d939528baacba742a1539be22ace3435a0a66118f63e9392278d",
        13,
    ),
    (
        "de909fc80454b781eabe3e15b36be1a779ea778b39d82a625b2b5b8d5e454df2",
        "0a110a16b21757079ad173df8321fcb5f3ac85ee66ada71b00e3ba427ba61981",
        13,
    ),
    (
        "51a07dec547077df577b284cbb25f4578747df63047969d4d984c3c1a7c304c3",
        "8e3d30a31766a64e5e023bab87152547045821f09277db7f394e1bb393425d52",
        14,
    ),
    (
        "0df5d4ad4c924fc1ca6d53541503e53c7a869f7897d3caed94152cbf2852de04",
        "3a7dfbf363ee30b2b4ca7b8a97383601d2797eecde0300307741403bfa2bdc48",
        14,
    ),
    (
        "9b19ace6e04d66cf22f4ed96eecc7699a6515e685f3ddf800fa31c4f7e820a9f",
        "dae62109f2a70cefe96ac24efa1349a91f43ba89fabd9b92cfaadb090ec7e805",
        3,
    ),
    (
        "2e80bfdff48d1a886221ad674fc8430581a76d01f1741d3049d20e01146acb2a",
        "2ad257263b9b41b79750038c6c86cf028dd4b01f7481f6fac07ca539a9a59031",
        15,
    ),
    (
        "7a74bf278021feaa039d47fa3d688a64d86bce8d168b4826c2181a4fb5323cc2",
        "269551bd0c772a76a26a44ec533cbbb8e47e959c792e232b91ecc99ee5adff8e",
        15,
    ),
    (
        "a713c1b14878c4a403bc64cf066c7aeadcc64352096654b7d75a59a712f185cd",
        "d0e7524987151f324c7fd8d720c135116f4a724895ed4c159fd7e20ab6ff3831",
        15,
    ),
];

/// Q-2488: the SHA-256 of another spelling of an English name some client has instead (2613's for the eleventh), and
/// that name's [`WARP_ENGLISH`] index. The first spelling wins where a client has both.
const WARP_ENGLISH_ALSO: [(&str, usize); 1] = [(
    "1922d7c1b47171c7e851e09860bb90175824dda05a9469139e2e1f74b310bbd4",
    11,
)];

/// 52 `[[warp]]` (Q-2288, Q-2290): the SHA-256 of each English name, which is taken from the client's own texts.
const WARP_ENGLISH: [&str; 16] = [
    "7295d6c1cb5d693f100614db82c4c9d108f835ef07157f91d8855f867597fa5d",
    "e1be75706c69456b06bb494c5a781ced167ff317e7650b54c14732f579d76914",
    "c18610df4b2f935f516b12d1522cd9856df0287532ef31c7979d2561f9b78539",
    "db71f1d95cd884dbcf1d6a9998d34783ccc435d4b81ff0f7bd41f71cca01c98f",
    "cfe0cdb6ea5af343fd660d9ea1ae167ed5d8627413e89557b6a338a499c94db6",
    "e0096c3b7ebcde2168485f5e9fe94194c9f4a875f76aecea53299baff7645e4b",
    "7104c043261a0e913d67c5308bca0a5e3e768cb228f7b9ccba74a999eee0b10f",
    "73e58f0d9584b683bce186aa02bf4681701244e1d51df62be12fd2471e33641f",
    "927d49de081eecd482e7019bdc07f6ccfa1f1d6205735e4cd628b389ff3d6183",
    "446884ff178cdb9ef4097b8991998bd748893a1bc8315f51eedd29fd5b4d3637",
    "a8ed4c53af0b13f81dd5d0afbcfed9a04399d6d6faf2c94c547c4d6a30f22bc2",
    "d7d5d1604377d3b09e8fddd3450ae7fbd02a1a40489e364ac707b08eae73b50e",
    "ca001d96d762d539a2308fe94ab0d654a49f7d43cdf0846b3872faacd7599d20",
    "fa37bd1128aba3b22c62806694d61c3f3f46c706201ee111a19cad963522daec",
    "424b89223e75e09fd73e2fea9cde9bdcb4e1f498e93576a676337f5d492aa403",
    "750b72fbe02aaf5195cd7d2fca7b52881ad2852e5602f8e5fa7199d5e2d3d43f",
];

#[cfg(test)]
mod tests {
    use super::*;

    /// Synthetic table texts (not place names): cp949 Hangul syllables, the second one 32 bytes long.
    const SHORT: &[u8] = &[0xb0, 0xa1, 0xb3, 0xaa];
    const LONG: [u8; 32] = [0xb0; 32];

    fn matched(bytes: &[u8]) -> Option<usize> {
        let table: Vec<(String, String, usize)> = [(SHORT, 0), (&LONG[..], 1)]
            .into_iter()
            .map(|(text, english)| (digest(text), digest(&text[..text.len() - 1]), english))
            .collect();
        let rows: Vec<(&str, &str, usize)> = table
            .iter()
            .map(|(text, cut, english)| (text.as_str(), cut.as_str(), *english))
            .collect();
        match_in(&rows, bytes)
    }

    /// 52 `[[warp]]` (Q-2288): a name matches whole after its trailing spaces; with a stray half character, the bytes
    /// without it match, or the name matches a text cut by its last byte, as the 32-byte field cuts a long one; an
    /// English name, an empty one and a foreign one outside the table match nothing.
    #[test]
    fn q_2288_warp_names_match_the_table_whole_or_by_a_stray_half_character() {
        assert_eq!(matched(SHORT), Some(0));
        assert_eq!(matched(&[SHORT, b"  "].concat()), Some(0));
        assert_eq!(matched(&[SHORT, &[0xc7]].concat()), Some(0));
        assert_eq!(matched(&SHORT[..3]), Some(0));
        // The 32-byte field keeps 31 bytes of the 32-byte text before its zero.
        assert_eq!(matched(&LONG[..31]), Some(1));
        assert_eq!(matched(&LONG[..30]), None);
        assert_eq!(matched(b"Synthetic Gate"), None);
        assert_eq!(matched(b""), None);
        assert_eq!(matched(&[0xb0, 0xa2]), None);
        // A stray byte below 0x80 is not a half character.
        assert_eq!(matched(&[SHORT, b"x"].concat()), None);
    }

    fn pending(name: &[u8], notice: &[u8], price: u32, english: Option<usize>) -> PendingWarp {
        let mut warp = PendingWarp::of(
            10,
            1001,
            ("ko.warp.10.1001.name", name),
            ("ko.warp.10.1001.notice", notice),
            price,
        )
        .unwrap();
        warp.english = english;
        warp
    }

    /// 52 `[[warp]]` (Q-2288): a matched name takes the client's text that hashes as its English name, and a notice
    /// outside ASCII becomes the English sentence with the fee grouped by commas (the text trimmed, Q-2290); an unmatched foreign name and its
    /// notice are kept and reported once; an English name keeps its text and gets the sentence; a matched name the
    /// client's texts lack is kept and reported.
    #[test]
    fn q_2288_warp_names_and_notices_become_english() {
        let english = [digest(b"Synthetic Keep"), digest(b"Synthetic Vale")];
        let english: Vec<&str> = english.iter().map(String::as_str).collect();
        let base = BTreeMap::from([
            ("ko.zone.10".to_owned(), "Synthetic Keep ".to_owned()),
            ("ko.warp.10.1001.name".to_owned(), "garbled".to_owned()),
            ("ko.warp.10.1001.notice".to_owned(), "garbled notice".to_owned()),
        ]);
        let run = |warp: PendingWarp| {
            let mut entries = base.clone();
            let mut reports = Vec::new();
            resolve_in((&english, &[]), &mut entries, &[warp], |file, reason| {
                reports.push(format!("{}: {reason}", file.display()))
            });
            (entries, reports)
        };
        let (entries, reports) = run(pending(SHORT, SHORT, 1_250_000, Some(0)));
        assert_eq!(entries["ko.warp.10.1001.name"], "Synthetic Keep");
        assert_eq!(
            entries["ko.warp.10.1001.notice"],
            "You will be transported to Synthetic Keep. The transport fee is 1,250,000 Noahs."
        );
        assert!(reports.is_empty(), "{reports:?}");
        let (entries, _) = run(pending(SHORT, SHORT, 0, Some(0)));
        assert_eq!(
            entries["ko.warp.10.1001.notice"],
            "You will be transported to Synthetic Keep."
        );
        // An English notice is left as it was.
        let (entries, _) = run(pending(SHORT, b"Go", 5, Some(0)));
        assert_eq!(entries["ko.warp.10.1001.notice"], "garbled notice");
        let (entries, reports) = run(pending(&[0xb0, 0xa2], SHORT, 5, None));
        assert_eq!(entries["ko.warp.10.1001.name"], "garbled");
        assert_eq!(entries["ko.warp.10.1001.notice"], "garbled notice");
        assert_eq!(reports.len(), 1);
        assert!(reports[0].starts_with("zones/10.cszsrv: ") && reports[0].contains("warp 1001"));
        let (entries, reports) = run(pending(b"Gate", SHORT, 999, None));
        assert_eq!(
            entries["ko.warp.10.1001.notice"],
            "You will be transported to garbled. The transport fee is 999 Noahs."
        );
        assert!(reports.is_empty());
        let (entries, reports) = run(pending(SHORT, b"", 0, Some(1)));
        assert_eq!(entries["ko.warp.10.1001.name"], "garbled");
        assert_eq!(reports.len(), 1);
        assert!(PendingWarp::of(10, 1, ("n", b"Gate"), ("m", b"Go there"), 0).is_none());
        assert!(PendingWarp::of(10, 1, ("n", b"Gate"), ("m", b""), 0).is_none());
    }

    /// Q-2488: a client that spells a name otherwise takes its spelling, one with both takes the first. Q-2615: a
    /// name the client's texts lack comes from a converted map's warp name that is English already; one neither source
    /// holds is kept and reported once, and nothing stops.
    #[test]
    fn q_2488_q_2615_another_spelling_and_the_maps_warp_names() {
        let english = [digest(b"Synthetic Keep")];
        let english: Vec<&str> = english.iter().map(String::as_str).collect();
        let other = digest(b"Synthetic Kept");
        let also = [(other.as_str(), 0)];
        let run = |texts: &[(&str, &str)]| {
            let mut entries: BTreeMap<String, String> = texts
                .iter()
                .map(|(id, text)| ((*id).to_owned(), (*text).to_owned()))
                .collect();
            entries.insert("ko.warp.10.1001.name".into(), "garbled".into());
            entries.insert("ko.warp.10.1001.notice".into(), "garbled notice".into());
            let mut reports = Vec::new();
            resolve_in(
                (&english, &also),
                &mut entries,
                &[pending(SHORT, SHORT, 0, Some(0))],
                |_, reason| reports.push(reason),
            );
            (entries["ko.warp.10.1001.name"].clone(), reports.len())
        };
        assert_eq!(
            run(&[("ko.zone.10", "Synthetic Kept")]),
            ("Synthetic Kept".into(), 0)
        );
        assert_eq!(
            run(&[("ko.zone.10", "Synthetic Kept"), ("ko.zone.20", "Synthetic Keep")]),
            ("Synthetic Keep".into(), 0)
        );
        // Q-2615: the same zone's warp two rows earlier stands in English; the client's own text comes first.
        assert_eq!(
            run(&[
                ("ko.warp.10.999.name", " Synthetic Keep "),
                ("ko.warp.10.999.notice", "Go")
            ]),
            ("Synthetic Keep".into(), 0)
        );
        assert_eq!(
            run(&[
                ("ko.warp.10.999.name", "Synthetic Keep"),
                ("ko.zone.10", "Synthetic Kept")
            ]),
            ("Synthetic Kept".into(), 0)
        );
        // A notice is not a name, and neither source holding it keeps the name, reported once.
        assert_eq!(
            run(&[("ko.warp.10.999.notice", "Synthetic Keep")]),
            ("garbled".into(), 1)
        );
        let mut entries = BTreeMap::from([
            ("ko.warp.10.1001.name".to_owned(), "\u{c7}x".to_owned()),
            ("ko.warp.10.1001.notice".to_owned(), "plain".to_owned()),
        ]);
        let mut reports = 0;
        resolve(&mut entries, &[pending(SHORT, b"plain", 0, None)], |_, _| {
            reports += 1
        });
        assert_eq!(entries["ko.warp.10.1001.name"], "\u{c7}x");
        assert_eq!(reports, 1);
    }

    /// 52 `[[warp]]` (Q-2288): the table has the spec's 27 texts and 16 English names, each a SHA-256 in hex.
    #[test]
    fn q_2288_the_table_is_hashes() {
        let hex = |text: &str| text.len() == 64 && text.bytes().all(|byte| byte.is_ascii_hexdigit());
        assert_eq!(WARP_TEXTS.len(), 27);
        assert_eq!(WARP_ENGLISH.len(), 16);
        assert!(
            WARP_TEXTS
                .iter()
                .all(|(text, cut, english)| hex(text) && hex(cut) && *english < WARP_ENGLISH.len())
        );
        assert!(WARP_ENGLISH.iter().all(|name| hex(name)));
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1_000), "1,000");
        assert_eq!(grouped(1_250_000), "1,250,000");
    }
}
