//! SQL Server releases by the numbers a backup carries: the internal database version on the boot page, and the
//! backup software's major version in the container's start-of-set block.
//!
//! Microsoft does not document the internal database versions; the table below follows the published lists named
//! in the README. Several releases have more than one value (a service pack or an upgrade step changed it).

/// The internal database version of SQL Server 2000.
pub const SQL_SERVER_2000_VERSION: u16 = 539;

/// The backup software major version SQL Server 2000 writes in the start-of-set block.
pub const SQL_SERVER_2000_SOFTWARE_MAJOR: u8 = 8;

/// The backup software major version of SQL Server 2005, whose catalog is not read.
pub const SQL_SERVER_2005_SOFTWARE_MAJOR: u8 = 9;

/// The releases read with the later catalog flavour: backup software major version, and the internal database
/// versions of that release's released builds (the published list's pre-release builds are left out). The reader
/// chooses the flavour from the major version alone; the database versions name the releases.
const LATER_RELEASES: &[(u8, &[u16])] = &[
    (10, &[655, 660, 661]),
    (11, &[706]),
    (12, &[782]),
    (13, &[852]),
    (14, &[868, 869]),
    (15, &[904]),
    (16, &[957]),
];

const DATABASE_VERSIONS: &[(u16, &str)] = &[
    (515, "SQL Server 7.0"),
    (539, "SQL Server 2000"),
    (611, "SQL Server 2005"),
    (612, "SQL Server 2005"),
    (655, "SQL Server 2008"),
    (660, "SQL Server 2008 R2"),
    (661, "SQL Server 2008 R2"),
    (706, "SQL Server 2012"),
    (782, "SQL Server 2014"),
    (852, "SQL Server 2016"),
    (868, "SQL Server 2017"),
    (869, "SQL Server 2017"),
    (904, "SQL Server 2019"),
    (957, "SQL Server 2022"),
    (998, "SQL Server 2025"),
];

const SOFTWARE_MAJORS: &[(u8, &str)] = &[
    (8, "SQL Server 2000"),
    (9, "SQL Server 2005"),
    (10, "SQL Server 2008 or 2008 R2"),
    (11, "SQL Server 2012"),
    (12, "SQL Server 2014"),
    (13, "SQL Server 2016"),
    (14, "SQL Server 2017"),
    (15, "SQL Server 2019"),
    (16, "SQL Server 2022"),
];

/// The release a database version belongs to, when it is a known one.
pub fn release_for_database_version(version: u16) -> Option<&'static str> {
    DATABASE_VERSIONS
        .iter()
        .find(|(v, _)| *v == version)
        .map(|&(_, name)| name)
}

/// The release the backup set's software version (major, minor) names, when it is a known one: SQL Server 2008 is
/// version 10.0 and SQL Server 2008 R2 version 10.50 (Microsoft's version history); other releases have one major
/// version each.
pub fn release_for_software_version(major: u8, minor: u8) -> Option<&'static str> {
    match (major, minor) {
        (10, 0) => Some("SQL Server 2008"),
        (10, 50) => Some("SQL Server 2008 R2"),
        _ => release_for_software_major(major),
    }
}

/// The release a backup software major version belongs to, when it is a known one.
pub fn release_for_software_major(major: u8) -> Option<&'static str> {
    SOFTWARE_MAJORS
        .iter()
        .find(|(v, _)| *v == major)
        .map(|&(_, name)| name)
}

/// Whether a database version is one of a release after SQL Server 2000.
pub fn is_later_release(version: u16) -> bool {
    version > SQL_SERVER_2000_VERSION && release_for_database_version(version).is_some()
}

/// For a backup software major version of SQL Server 2008 to 2022, the database versions its backups may hold.
pub fn database_versions_for_software_major(major: u8) -> Option<&'static [u16]> {
    LATER_RELEASES
        .iter()
        .find(|(m, _)| *m == major)
        .map(|&(_, versions)| versions)
}

/// Whether the reader reads databases of this internal version: SQL Server 2000, and 2008 to 2022.
pub fn is_read(version: u16) -> bool {
    version == SQL_SERVER_2000_VERSION || LATER_RELEASES.iter().any(|(_, v)| v.contains(&version))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_releases() {
        assert_eq!(release_for_database_version(539), Some("SQL Server 2000"));
        assert_eq!(release_for_database_version(957), Some("SQL Server 2022"));
        assert_eq!(release_for_database_version(600), None);
        assert_eq!(release_for_software_major(8), Some("SQL Server 2000"));
        assert_eq!(release_for_software_major(7), None);
        assert!(
            is_later_release(611) && !is_later_release(539) && !is_later_release(515) && !is_later_release(1)
        );
    }

    #[test]
    fn later_releases_agree_with_the_names() {
        for (major, versions) in LATER_RELEASES {
            let release = release_for_software_major(*major).unwrap();
            for version in *versions {
                let name = release_for_database_version(*version).unwrap();
                // "SQL Server 2008" and so on: the release year agrees.
                assert_eq!(release[..15], name[..15], "{major} {version}");
                assert!(is_read(*version));
            }
        }
        assert_eq!(database_versions_for_software_major(15), Some(&[904u16][..]));
        assert_eq!(release_for_software_version(10, 50), Some("SQL Server 2008 R2"));
        assert_eq!(release_for_software_version(10, 0), Some("SQL Server 2008"));
        assert_eq!(
            release_for_software_version(10, 25),
            Some("SQL Server 2008 or 2008 R2")
        );
        assert_eq!(release_for_software_version(15, 0), Some("SQL Server 2019"));
        assert_eq!(database_versions_for_software_major(9), None);
        assert!(is_read(539) && !is_read(611) && !is_read(612) && !is_read(998) && !is_read(950));
    }
}
