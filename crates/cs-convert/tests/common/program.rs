use std::{fs, path::Path};

/// `--client` takes the client folder only: the one that holds `KnightOnLine.exe`. Writes a synthetic program there
/// (a short made-up marker, not a real program) so that a synthetic client folder is accepted.
pub fn write_program(client: &Path) {
    fs::create_dir_all(client).unwrap();
    fs::write(client.join("KnightOnLine.exe"), b"synthetic test program\0").unwrap();
}
