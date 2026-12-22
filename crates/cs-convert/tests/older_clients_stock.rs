//! T-CONV-13 (CONV-060): with `CS_KO_CLIENTS_DIR` naming a folder of client folders (`<version>/client`), the studio's
//! scan settles the 1.097, 1.264, 1.298 and 1534 clients as their own versions from their fingerprints, not as an
//! assumed 1534.

use std::path::Path;

use cs_convert::studio::{Cancel, HashCache, Source, SourceKind, Version, scan};

#[test]
fn conv_060_older_clients_settle_their_own_versions() {
    let Some(root) = std::env::var_os("CS_KO_CLIENTS_DIR") else {
        eprintln!("SKIPPED: CS_KO_CLIENTS_DIR is not set");
        return;
    };
    let registry = cs_convert::stock_registry().unwrap();
    let mut problems = Vec::new();
    for (folder, expected) in [
        ("1097", Version::Ko1097),
        ("1264", Version::Ko1264),
        ("1268", Version::Ko1268),
        ("1453", Version::Ko1453),
        ("1298", Version::Ko1298),
        ("1534", Version::Ko1534),
    ] {
        let client = Path::new(&root).join(folder).join("client");
        if !client.is_dir() {
            problems.push(format!("{folder}: no client folder"));
            continue;
        }
        let source = Source {
            id: "client".into(),
            kind: SourceKind::Client,
            path: client,
        };
        let scanned = scan(
            std::slice::from_ref(&source),
            &mut HashCache::default(),
            &registry,
            &mut |_| {},
            &Cancel::default(),
        );
        match scanned {
            Ok(mut scans) => {
                let scan = scans.remove(0);
                eprintln!("== {folder}: {} ({})", scan.version, scan.version_detail);
                if scan.version != expected {
                    problems.push(format!("{folder}: settled as {}, not {expected}", scan.version));
                }
            }
            Err(error) => problems.push(format!("{folder}: the scan failed: {error}")),
        }
    }
    assert!(problems.is_empty(), "{problems:#?}");
}
