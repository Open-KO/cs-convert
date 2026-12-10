//! Paths as text in the converter's output.

use std::path::{Component, Path};

/// A path as text with `/` between its parts on every system, for reports, messages and package files. A
/// Windows drive or share prefix is kept as it is, followed by `/` (for example `C:/KnightOnline/data`).
pub fn slash(path: &Path) -> String {
    let mut text = String::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => text.push_str(&prefix.as_os_str().to_string_lossy()),
            Component::RootDir => text.push('/'),
            part => {
                if !(text.is_empty() || text.ends_with('/')) {
                    text.push('/');
                }
                text.push_str(&part.as_os_str().to_string_lossy());
            }
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::slash;

    #[test]
    fn parts_are_joined_with_forward_slashes() {
        let relative: PathBuf = ["maps", "sample.smd"].iter().collect();
        assert_eq!(slash(&relative), "maps/sample.smd");
        assert_eq!(slash(&PathBuf::from("ITEM.csv")), "ITEM.csv");
        assert_eq!(slash(&PathBuf::from("")), "");
        let absolute: PathBuf = [std::path::MAIN_SEPARATOR_STR, "data", "maps", "a.smd"]
            .iter()
            .collect();
        assert_eq!(slash(&absolute), "/data/maps/a.smd");
        #[cfg(windows)]
        {
            assert_eq!(slash(&PathBuf::from(r"maps\sample.smd")), "maps/sample.smd");
            assert_eq!(
                slash(&PathBuf::from(r"C:\KnightOnline\data")),
                "C:/KnightOnline/data"
            );
        }
    }
}
