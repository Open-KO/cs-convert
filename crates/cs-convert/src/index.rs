//! Read-only, case-insensitive access to files under a stock client directory.

use std::{
    collections::BTreeMap,
    env,
    fs::{self, File},
    io::{self, ErrorKind},
    path::{Path, PathBuf},
};

use serde::Serialize;

pub(crate) const CURSOR_PROGRAM: &str = "knightonline.exe";
/// The setup tool's program, at the client root: the program-text scan's `setup` source.
pub(crate) const SETUP_PROGRAM: &str = "option.exe";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FileClass {
    Data,
    Ignored,
    Executable,
}

#[derive(Debug)]
pub struct ClientFile {
    key: String,
    path: PathBuf,
    class: FileClass,
}

impl ClientFile {
    /// Lowercase path relative to the client root, with forward slashes.
    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn class(&self) -> FileClass {
        self.class
    }

    /// The file's path on disk, as found under the client root.
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub struct IndexCounts {
    pub indexed: usize,
    pub data: usize,
    pub ignored: usize,
    pub executable_or_library: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stock_symbol_caches_skipped: Option<usize>,
}

#[derive(Debug)]
pub struct ClientIndex {
    root: PathBuf,
    root_spellings: [Option<String>; 2],
    files: BTreeMap<String, ClientFile>,
    counts: IndexCounts,
}

impl ClientIndex {
    /// Index regular files once. Directory and file symlinks are skipped.
    pub fn build(root: &Path) -> io::Result<Self> {
        let supplied = env::current_dir()?.join(root);
        let root = fs::canonicalize(&supplied)?;
        let root_spellings = [&root, &supplied].map(|path| path.to_str().map(fold));
        let mut index = Self {
            root,
            root_spellings,
            files: BTreeMap::new(),
            counts: IndexCounts::default(),
        };

        let mut directories = vec![(index.root.clone(), String::new())];
        while let Some((directory, prefix)) = directories.pop() {
            let mut entries = fs::read_dir(&directory)?.collect::<io::Result<Vec<_>>>()?;
            entries.sort_by_key(fs::DirEntry::file_name);
            for entry in entries {
                let file_type = entry.file_type()?;
                if !file_type.is_dir() && !file_type.is_file() {
                    continue;
                }
                let name = entry.file_name();
                let Some(name) = name.to_str().filter(|name| !name.contains(['\\', ':'])) else {
                    return Err(io::Error::new(
                        ErrorKind::InvalidData,
                        format!("non-portable filename under client root: {name:?}"),
                    ));
                };
                let key = format!("{prefix}{}", name.to_lowercase());
                if file_type.is_dir() {
                    directories.push((entry.path(), format!("{key}/")));
                } else {
                    index.insert(key, entry.path())?;
                }
            }
        }
        Ok(index)
    }

    fn insert(&mut self, key: String, path: PathBuf) -> io::Result<()> {
        let class = classify(&key);
        let file = ClientFile {
            key: key.clone(),
            path,
            class,
        };
        if self.files.insert(key.clone(), file).is_some() {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                format!("ambiguous case-insensitive client path {key:?}"),
            ));
        }
        self.counts.indexed += 1;
        if crate::server::clans::is_symbol_cache(&key) {
            *self.counts.stock_symbol_caches_skipped.get_or_insert(0) += 1;
        }
        match class {
            FileClass::Data => self.counts.data += 1,
            FileClass::Ignored => self.counts.ignored += 1,
            FileClass::Executable => self.counts.executable_or_library += 1,
        }
        Ok(())
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn counts(&self) -> IndexCounts {
        self.counts
    }

    pub fn files(&self) -> impl Iterator<Item = &ClientFile> {
        self.files.values()
    }

    /// Absolute references can match the indexed root. Other volumes and paths
    /// outside the root have no entry and are never opened.
    pub fn lookup(&self, reference: &str) -> Option<&ClientFile> {
        let absolute = reference.starts_with(['/', '\\'])
            || reference.contains([':', '\0'])
            || reference.contains("//")
            || reference.contains("\\\\");
        let folded = fold(reference);
        let relative = if absolute {
            self.root_spellings
                .iter()
                .flatten()
                .find_map(|root| folded.strip_prefix(root.trim_end_matches('/'))?.strip_prefix('/'))?
        } else {
            &folded
        };
        self.files.get(&relative_key(relative)?)
    }

    /// Open the configuration file allowed by MAP-201.
    pub(crate) fn open_server_version(&self) -> io::Result<File> {
        self.open_named_file("server.ini")
    }

    /// Open the configuration file allowed by MAP-460.
    pub(crate) fn open_stock_options(&self) -> io::Result<File> {
        self.open_named_file("option.ini")
    }

    /// CONV-013 permits opening this one root file for its cursor resources.
    pub(crate) fn read_program_cursors(&self) -> io::Result<ko_formats::cursors::Groups> {
        ko_formats::cursors::read(self.open_named_file(CURSOR_PROGRAM)?)
    }

    /// The client's programs for the program-text scan: the indexed executables with the `.exe` extension.
    pub(crate) fn programs(&self) -> impl Iterator<Item = &ClientFile> {
        self.files
            .values()
            .filter(|file| file.class == FileClass::Executable && extension(&file.key) == Some("exe"))
    }

    /// CONV-011 exception for the program-text scan (`program_text`): an indexed `.exe` file's bytes, read as data
    /// to look for the game's own wording, at most `limit` of them (`None` when the file is larger). The file is
    /// never executed or loaded. Every other executable, and every other way of opening one, stays refused.
    pub(crate) fn read_program(&self, file: &ClientFile, limit: u64) -> io::Result<Option<Vec<u8>>> {
        if file.class != FileClass::Executable || extension(&file.key) != Some("exe") {
            return Err(refused(&file.key));
        }
        if fs::canonicalize(&file.path)? != file.path {
            return Err(refused(&file.key));
        }
        crate::program_text::read_bounded(&file.path, limit)
    }

    fn open_named_file(&self, path: &str) -> io::Result<File> {
        let file = self
            .lookup(path)
            .ok_or_else(|| io::Error::new(ErrorKind::NotFound, path.to_owned()))?;
        if fs::canonicalize(&file.path)? != file.path || !fs::symlink_metadata(&file.path)?.is_file() {
            return Err(refused(path));
        }
        File::open(&file.path)
    }

    /// Open an indexed data file. Executable, library, and ignored entries
    /// are refused before a filesystem open.
    pub fn open(&self, reference: &str) -> io::Result<File> {
        let file = self
            .lookup(reference)
            .ok_or_else(|| io::Error::new(ErrorKind::NotFound, format!("client file {reference:?}")))?;
        if file.class != FileClass::Data {
            return Err(refused(file.key()));
        }
        if fs::canonicalize(&file.path)? != file.path {
            return Err(refused(file.key()));
        }
        open_data_file(&file.path)
    }
}

pub(crate) fn fold(path: &str) -> String {
    path.replace('\\', "/").to_lowercase()
}

pub(crate) fn relative_key(path: &str) -> Option<String> {
    if path.starts_with('/') || path.contains([':', '\0']) {
        return None;
    }
    let mut segments = Vec::new();
    for segment in path.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop()?;
            }
            name => segments.push(name),
        }
    }
    (!segments.is_empty()).then(|| segments.join("/"))
}

/// Classify a path by the same name rules used by the index and file opener.
pub fn classify_path(path: &str) -> FileClass {
    classify(&fold(path))
}

fn classify(path: &str) -> FileClass {
    if crate::server::clans::is_symbol_cache(path) {
        return FileClass::Ignored;
    }
    let name = path
        .rsplit('/')
        .next()
        .unwrap_or(path)
        .trim_end_matches(['.', ' ']);
    match name.rsplit_once('.').map(|(_, extension)| extension) {
        Some(
            "exe" | "dll" | "asi" | "com" | "scr" | "ocx" | "cpl" | "drv" | "sys" | "efi" | "msi" | "msp"
            | "pif" | "bat" | "cmd" | "ps1" | "vbs" | "js" | "jse" | "wsf" | "hta" | "sh" | "elf" | "bin"
            | "so" | "dylib" | "bundle" | "lib" | "a" | "o" | "obj",
        ) => FileClass::Executable,
        _ if name.contains(".so.") => FileClass::Executable,
        Some("ini" | "log") => FileClass::Ignored,
        _ if name.contains(".log.") => FileClass::Ignored,
        _ => FileClass::Data,
    }
}

fn refused(path: &str) -> io::Error {
    io::Error::new(ErrorKind::PermissionDenied, format!("refusing to open {path:?}"))
}

/// Shared by indexed conversion and single-file inspection.
pub(crate) fn open_data_file(path: &Path) -> io::Result<File> {
    open_checked(path, |name| classify_path(name) == FileClass::Data)
}

pub(crate) fn open_options_file(path: &Path) -> io::Result<File> {
    open_checked(path, |name| {
        classify_path(name) == FileClass::Data || extension(&fold(name)) == Some("ini")
    })
}

fn open_checked(path: &Path, allowed: impl FnOnce(&str) -> bool) -> io::Result<File> {
    let name = path.file_name().and_then(|name| name.to_str());
    if !name.is_some_and(|name| !name.contains([':', '\\']) && allowed(name))
        || !fs::symlink_metadata(path)?.file_type().is_file()
    {
        return Err(refused(&path.to_string_lossy()));
    }
    File::open(path)
}

pub(crate) fn extension(path: &str) -> Option<&str> {
    path.rsplit('/')
        .next()?
        .rsplit_once('.')
        .map(|(_, extension)| extension)
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use super::*;

    fn files(root: &Path, paths: &[(&str, &str)]) {
        for (path, text) in paths {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
    }

    fn read(mut file: File) -> String {
        let mut text = String::new();
        file.read_to_string(&mut text).unwrap();
        text
    }

    // CONV-010: the index is built once at start; references resolve as the stock client resolves them: backslash
    // separators, any case, relative to the client root (an absolute path under the root too). Paths outside the
    // root and symbolic links are not indexed, and a path replaced by a link after the index was built is refused.
    #[cfg(unix)]
    #[test]
    fn conv_010_case_insensitive_index_of_the_client_root() {
        use std::os::unix::fs::symlink;

        let temp = tempfile::tempdir().unwrap();
        let client = temp.path().join("client");
        files(
            temp.path(),
            &[
                ("client/Data/Item_Org.TBL", "item"),
                ("client/UI/Co_Login.uif", "ui"),
                ("outside.dxt", "out"),
            ],
        );
        symlink(temp.path().join("outside.dxt"), client.join("Linked.dxt")).unwrap();
        let index = ClientIndex::build(&client).unwrap();
        assert_eq!(index.counts().indexed, 2);
        assert_eq!(
            index.lookup(r"DATA\item_org.tbl").unwrap().key(),
            "data/item_org.tbl"
        );
        assert_eq!(read(index.open(r"ui\CO_LOGIN.UIF").unwrap()), "ui");
        assert_eq!(read(index.open(r"Data\.\..\Data\Item_Org.tbl").unwrap()), "item");
        let absolute = format!("{}/DATA/ITEM_ORG.TBL", client.display());
        assert_eq!(read(index.open(&absolute).unwrap()), "item");
        assert!(index.lookup("linked.dxt").is_none());
        assert!(index.lookup(r"..\outside.dxt").is_none());
        assert!(index.lookup(r"X:\client\Data\Item_Org.tbl").is_none());
        // Built once: a file added later is not seen.
        files(&client, &[("Data/Later.tbl", "")]);
        assert!(index.lookup("data/later.tbl").is_none());
        // A folder replaced by a link is refused.
        fs::rename(client.join("UI"), client.join("Old")).unwrap();
        symlink(client.join("Old"), client.join("UI")).unwrap();
        assert_eq!(
            index.open(r"UI\Co_Login.uif").unwrap_err().kind(),
            ErrorKind::PermissionDenied
        );
    }

    // CONV-011 (CONV-013 and the program-text scan the two exceptions): executables and libraries, logs and `.ini`
    // files are indexed but never opened as data; only the `.ini` files the specs name (`Server.ini`, MAP-201;
    // `Option.ini`, MAP-460) and the program file's cursor resources (CONV-013) are opened, each by its own named
    // entry, and the `.exe` files are read as bytes for the program-text scan only.
    #[test]
    fn conv_011_only_data_files_are_opened() {
        let temp = tempfile::tempdir().unwrap();
        files(
            temp.path(),
            &[
                ("Data/Table.tbl", "data"),
                ("KnightOnLine.exe", "program"),
                ("Launcher.DLL", "library"),
                ("Plugin.asi", "plugin"),
                ("Error.log", "log"),
                ("Server.ini", "[Version]"),
                ("Option.INI", "[Sound]"),
                ("Other.ini", "[Other]"),
            ],
        );
        let index = ClientIndex::build(temp.path()).unwrap();
        assert_eq!(
            (
                index.counts().data,
                index.counts().ignored,
                index.counts().executable_or_library
            ),
            (1, 4, 3)
        );
        assert!(index.open("data/table.tbl").is_ok());
        for refused in [
            "knightonline.exe",
            "launcher.dll",
            "plugin.asi",
            "error.log",
            "server.ini",
            "option.ini",
            "other.ini",
        ] {
            assert_eq!(
                index.open(refused).unwrap_err().kind(),
                ErrorKind::PermissionDenied,
                "{refused}"
            );
        }
        assert_eq!(read(index.open_server_version().unwrap()), "[Version]");
        assert_eq!(read(index.open_stock_options().unwrap()), "[Sound]");
        // CONV-013: the program file is opened only for its cursor resources; it holds none here.
        assert!(index.read_program_cursors().is_err());
        assert!(open_data_file(&temp.path().join("Plugin.asi")).is_err());
        assert!(open_options_file(&temp.path().join("Option.INI")).is_ok());
        assert!(open_options_file(&temp.path().join("Launcher.DLL")).is_err());
        // The program-text scan reads the `.exe` files' bytes, bounded, and nothing else.
        assert_eq!(
            index.programs().map(ClientFile::key).collect::<Vec<_>>(),
            ["knightonline.exe"]
        );
        let program = index.lookup("knightonline.exe").unwrap();
        assert_eq!(index.read_program(program, 7).unwrap().unwrap(), b"program");
        assert!(index.read_program(program, 6).unwrap().is_none());
        assert!(open_data_file(&temp.path().join("KnightOnLine.exe")).is_err());
        assert!(open_options_file(&temp.path().join("KnightOnLine.exe")).is_err());
        for other in ["launcher.dll", "plugin.asi", "data/table.tbl", "option.ini"] {
            assert_eq!(
                index
                    .read_program(index.lookup(other).unwrap(), 1 << 20)
                    .unwrap_err()
                    .kind(),
                ErrorKind::PermissionDenied,
                "{other}"
            );
        }
    }
}
