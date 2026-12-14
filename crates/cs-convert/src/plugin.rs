//! The entry points implemented by each stock format.

use std::{any::Any, collections::BTreeMap, error::Error};

use crate::index::DataFile;

use cs_pack_core::AssetId;
use serde_json::Value;

use crate::{asset::Asset, index::ClientIndex, report::RunOptions, writer::Package};

pub type FormatResult<T> = Result<T, Box<dyn Error + Send + Sync>>;

#[derive(Debug)]
pub struct Parsed<T> {
    pub data: T,
    /// Verbatim stock references. Omit empty strings that mean "no reference".
    pub references: Vec<String>,
    /// Known defects tolerated by the stock reader (CONV-032).
    pub known_defects: Vec<String>,
}

#[derive(Debug, Default)]
pub struct Converted {
    pub assets: Vec<Asset>,
    pub deviations: Vec<DeviationNote>,
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct DeviationNote {
    pub requirement: String,
    pub reason: String,
}

/// Access parsed dependencies from the same run, including dependencies of a
/// kind excluded by `--only`. Paths still resolve relative to the client root.
pub struct ConversionContext<'a> {
    pub(crate) index: &'a ClientIndex,
    pub(crate) parsed: &'a BTreeMap<String, ErasedParsed>,
    pub(crate) texture_uses: &'a BTreeMap<&'a str, TextureUse>,
    pub(crate) options: &'a RunOptions,
    pub(crate) package: Option<&'a Package>,
    /// CONV-012: records the stock data files a step resolved and found unread or unavailable.
    pub(crate) unresolved: Option<&'a crate::references::Lookups>,
}

/// MAP-021 usage in deterministic traversal order from the registered roots.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TextureUse {
    pub(crate) character_first: bool,
    pub(crate) mixed: bool,
}

impl ConversionContext<'_> {
    pub fn options(&self) -> &RunOptions {
        self.options
    }

    pub fn resolve(&self, reference: &str) -> Option<&str> {
        let file = self.index.lookup(reference)?;
        let resolved = self
            .parsed
            .get_key_value(file.key())
            .filter(|(_, parsed)| parsed.available)
            .map(|(key, _)| key.as_str());
        if resolved.is_none()
            && file.class() == crate::index::FileClass::Data
            && let Some(unresolved) = self.unresolved
        {
            unresolved.record(file.key());
        }
        resolved
    }

    /// Check a dependency's output if its kind is part of this run.
    pub(crate) fn output_available(&self, id: &AssetId, kind: &str) -> bool {
        (!self.options.only.is_empty() && !self.options.only.contains(kind))
            || self.package.is_some_and(|package| package.asset(id).is_some())
    }

    pub fn reference<T: Any>(&self, reference: &str) -> Option<&T> {
        self.parsed.get(self.resolve(reference)?)?.data.downcast_ref()
    }
}

pub trait Format: Send + Sync + 'static {
    type Data: Any + Send + Sync;

    /// Stable stock kind name used by `--only` and `report.json`.
    const KIND: &'static str;
    /// Lowercase stock file extensions without dots.
    const EXTENSIONS: &'static [&'static str];
    /// Exact lowercase client-relative paths for formats sharing an extension.
    const PATHS: &'static [&'static str] = &[];

    /// Return the spec's entry-point paths. Other inputs are reached through
    /// references yielded by readers. The index is available for roots defined
    /// by directory membership or a filename pattern.
    fn roots(&self, index: &ClientIndex) -> Vec<String>;

    fn read(&self, file: DataFile) -> FormatResult<Parsed<Self::Data>>;

    /// Read a source whose references or layout depend on its client-relative path.
    fn read_named(&self, _source: &str, file: DataFile) -> FormatResult<Parsed<Self::Data>> {
        self.read(file)
    }

    /// A diagnosed, tolerated stock defect can leave a reference unavailable.
    fn is_available(&self, _data: &Self::Data) -> bool {
        true
    }

    /// Convert one parsed source. Returning zero assets counts as skipped.
    /// Use the context to resolve declared references and handle missing dependencies.
    fn convert(
        &self,
        source: &str,
        data: &Self::Data,
        context: &ConversionContext<'_>,
    ) -> FormatResult<Converted>;

    /// Known stock defects that only apply to the selected conversion.
    fn conversion_warnings(
        &self,
        _source: &str,
        _data: &Self::Data,
        _context: &ConversionContext<'_>,
    ) -> Vec<String> {
        Vec::new()
    }

    fn inspect(&self, data: &Self::Data) -> FormatResult<Value>;
}

pub(crate) struct ErasedParsed {
    pub data: Box<dyn Any + Send + Sync>,
    pub references: Vec<String>,
    pub known_defects: Vec<String>,
    pub available: bool,
}

pub(crate) trait RegisteredFormat: Send + Sync {
    fn kind(&self) -> &'static str;
    fn roots(&self, index: &ClientIndex) -> Vec<String>;
    fn read(&self, source: &str, file: DataFile) -> FormatResult<ErasedParsed>;
    fn convert(
        &self,
        source: &str,
        parsed: &ErasedParsed,
        context: &ConversionContext<'_>,
    ) -> FormatResult<(Converted, Vec<String>)>;
    fn inspect(&self, source: &str, file: DataFile) -> FormatResult<Value>;
}

impl<F: Format> RegisteredFormat for F {
    fn kind(&self) -> &'static str {
        F::KIND
    }

    fn roots(&self, index: &ClientIndex) -> Vec<String> {
        Format::roots(self, index)
    }

    fn read(&self, source: &str, file: DataFile) -> FormatResult<ErasedParsed> {
        let Parsed {
            data,
            references,
            known_defects,
        } = self.read_named(source, file)?;
        Ok(ErasedParsed {
            available: self.is_available(&data),
            data: Box::new(data),
            references,
            known_defects,
        })
    }

    fn convert(
        &self,
        source: &str,
        parsed: &ErasedParsed,
        context: &ConversionContext<'_>,
    ) -> FormatResult<(Converted, Vec<String>)> {
        let data = parsed
            .data
            .downcast_ref()
            .ok_or("registered reader returned the wrong data type")?;
        let converted = Format::convert(self, source, data, context)?;
        Ok((converted, self.conversion_warnings(source, data, context)))
    }

    fn inspect(&self, source: &str, file: DataFile) -> FormatResult<Value> {
        Format::inspect(self, &self.read_named(source, file)?.data)
    }
}

#[derive(Default)]
pub struct Registry {
    formats: BTreeMap<&'static str, Box<dyn RegisteredFormat>>,
    extensions: BTreeMap<&'static str, &'static str>,
    paths: BTreeMap<&'static str, &'static str>,
    pub(crate) cover_all_by_default: bool,
}

impl Registry {
    /// The production registry: an unfiltered run is a full-client run (CONV-012: it also follows the references
    /// of `references::table_roots`).
    pub fn cover_all_by_default(&mut self) {
        self.cover_all_by_default = true;
    }

    pub fn register<F: Format>(&mut self, format: F) -> FormatResult<()> {
        if F::KIND.is_empty() || self.formats.contains_key(F::KIND) {
            return Err(format!("invalid or duplicate stock format kind {:?}", F::KIND).into());
        }
        for extension in F::EXTENSIONS {
            if extension.is_empty()
                || !extension
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
                || self.extensions.contains_key(extension)
            {
                return Err(format!("invalid or duplicate stock extension {extension:?}").into());
            }
        }
        for path in F::PATHS {
            if self.paths.contains_key(path) {
                return Err(format!("duplicate stock format path {path:?}").into());
            }
        }
        self.formats.insert(F::KIND, Box::new(format));
        self.extensions
            .extend(F::EXTENSIONS.iter().map(|&ext| (ext, F::KIND)));
        self.paths.extend(F::PATHS.iter().map(|&path| (path, F::KIND)));
        Ok(())
    }

    pub(crate) fn has_kind(&self, kind: &str) -> bool {
        self.formats.contains_key(kind)
    }

    /// The registered format of a stock kind.
    pub(crate) fn format(&self, kind: &str) -> Option<&dyn RegisteredFormat> {
        self.formats.get(kind).map(Box::as_ref)
    }

    pub(crate) fn formats(&self) -> impl Iterator<Item = &dyn RegisteredFormat> {
        self.formats.values().map(Box::as_ref)
    }

    pub(crate) fn for_file(&self, key: &str) -> Option<&dyn RegisteredFormat> {
        if let Some(kind) = self.paths.get(key) {
            return self.formats.get(kind).map(Box::as_ref);
        }
        let kind = self.extensions.get(crate::index::extension(key)?)?;
        self.formats.get(kind).map(Box::as_ref)
    }

    /// The format of a client file: by its key, else by the stock name of the tailed table it is under the tail
    /// the index reads (CONV-060, Q-1853).
    pub(crate) fn for_client_file(&self, index: &ClientIndex, key: &str) -> Option<&dyn RegisteredFormat> {
        self.for_file(key)
            .or_else(|| self.for_file(&index.stock_name(key)?))
    }

    pub(crate) fn for_inspection(&self, name: &str) -> Option<&dyn RegisteredFormat> {
        let mut matches = self
            .paths
            .iter()
            .filter(|(path, _)| path.rsplit('/').next() == Some(name));
        if let Some((_, kind)) = matches.next()
            && matches.next().is_none()
        {
            return self.formats.get(kind).map(Box::as_ref);
        }
        self.for_file(name)
    }
}
