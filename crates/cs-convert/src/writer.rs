use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    fs::{self, File, OpenOptions},
    io::{self, ErrorKind, Write},
    path::{Component, Path, PathBuf},
};

use cs_pack_core::{AssetId, AssetKind, FolderRules};
use serde::Serialize;

use crate::{
    asset::{Asset, ValidatedAsset},
    plugin::FormatResult,
    report::Report,
};

pub(crate) const PACKAGE_NAME: &str = "ko1534.base";
const DESCRIPTOR: &str = "package.toml";
pub(crate) const REPORT: &str = "report.json";

#[derive(Default)]
pub(crate) struct Package {
    assets: BTreeMap<String, ValidatedAsset>,
    /// CONV-012: the asset IDs looked up while they were not in the package.
    misses: crate::references::Lookups,
}

impl Package {
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.assets.len()
    }

    pub(crate) fn asset(&self, id: &AssetId) -> Option<&Asset> {
        let asset = self.assets.get(id.as_str()).map(ValidatedAsset::asset);
        if asset.is_none() {
            self.misses.record(id.as_str());
        }
        asset
    }

    /// The asset at `id`, if any, without recording a miss (a lookup that is not a reference).
    pub(crate) fn peek(&self, id: &str) -> Option<&Asset> {
        self.assets.get(id).map(ValidatedAsset::asset)
    }

    /// Takes the asset at `id` out of the package.
    pub(crate) fn remove(&mut self, id: &str) -> Option<ValidatedAsset> {
        self.assets.remove(id)
    }

    pub(crate) fn ids(&self) -> impl Iterator<Item = &AssetId> {
        self.assets.values().map(|asset| &asset.asset().id)
    }

    /// CONV-012: every asset ID looked up while it was not in the package.
    pub(crate) fn misses(&self) -> BTreeSet<String> {
        self.misses.names()
    }

    /// Add a TOML document, or deep-merge it into the document already generated at the same ID (two conversions
    /// that fill different groups of one profile file). A value present in both with different contents is an error.
    pub(crate) fn merge_toml(
        &mut self,
        id: &str,
        kind: AssetKind,
        role: cs_pack_core::Role,
        document: &toml::Table,
    ) -> FormatResult<()> {
        let Some(existing) = self.asset(&id.parse()?) else {
            return self.add(vec![ValidatedAsset::toml(id, kind, role, document)?]);
        };
        let mut merged: toml::Table = toml::from_slice(&existing.bytes)?;
        merge_table(&mut merged, document, id)?;
        self.replace(ValidatedAsset::toml(id, kind, role, &merged)?)
    }

    /// Update an already generated asset without changing its package classification.
    pub(crate) fn replace(&mut self, replacement: ValidatedAsset) -> FormatResult<()> {
        let asset = replacement.asset();
        let previous = self
            .assets
            .get_mut(asset.id.as_str())
            .ok_or("asset to replace is missing")?;
        if (asset.kind, asset.role) != (previous.asset().kind, previous.asset().role) {
            return Err("asset replacement changes its classification".into());
        }
        *previous = replacement;
        Ok(())
    }

    /// Replaces each asset the package holds an asset of that ID for, and adds the rest together.
    pub(crate) fn put_all(&mut self, assets: Vec<ValidatedAsset>) -> FormatResult<()> {
        let (held, new): (Vec<_>, Vec<_>) = assets
            .into_iter()
            .partition(|asset| self.assets.contains_key(asset.asset().id.as_str()));
        for asset in held {
            self.replace(asset)?;
        }
        self.add(new)
    }

    /// Accept all assets from a source together after checking path collisions.
    pub(crate) fn add(&mut self, assets: Vec<ValidatedAsset>) -> FormatResult<()> {
        let rules = FolderRules::default();
        let mut incoming = BTreeMap::new();
        for validated in assets {
            let asset = validated.asset();
            let id = asset.id.as_str();
            if id == DESCRIPTOR || id.starts_with("package.toml/") {
                return Err(format!("asset ID {id} conflicts with the package descriptor").into());
            }
            if let Some(kind) = rules.kind_for(&asset.id)
                && kind != asset.kind
                && !matches!(
                    (kind, asset.kind),
                    (AssetKind::Sound, AssetKind::Music) | (AssetKind::Music, AssetKind::Sound)
                )
            {
                return Err(format!("asset ID {id} implies kind {kind}, received {}", asset.kind).into());
            }
            // PKG-034 (Q-1532): every `profile/world/` file has role server; cs-pack refuses any other declaration.
            if id.starts_with(crate::profile::WORLD_PREFIX) && asset.role != cs_pack_core::Role::Server {
                return Err(
                    format!("asset ID {id} is under profile/world/ and must have role server").into(),
                );
            }
            if conflicts(&self.assets, id) || conflicts(&incoming, id) {
                return Err(format!("asset ID {id} conflicts with another output asset").into());
            }
            incoming.insert(id.to_owned(), validated);
        }
        self.assets.append(&mut incoming);
        Ok(())
    }

    fn write(&self, directory: &Path) -> FormatResult<()> {
        fs::create_dir(directory)?;
        let rules = FolderRules::default();
        let mut descriptor = Descriptor {
            name: PACKAGE_NAME,
            version: env!("CARGO_PKG_VERSION"),
            kinds: BTreeMap::new(),
            roles: BTreeMap::new(),
            licences: BTreeMap::new(),
        };
        for (id, validated) in &self.assets {
            let asset = validated.asset();
            if rules.kind_for(&asset.id) != Some(asset.kind) {
                descriptor.kinds.entry(asset.kind.as_str()).or_default().push(id);
            }
            if asset.kind == AssetKind::Font {
                use crate::profile::fonts;
                if id.starts_with("fonts/cs-sans-wide/") {
                    descriptor.licences.insert(fonts::WIDE_LICENCE, fonts::WIDE_GLOBS);
                } else {
                    descriptor.licences.insert(fonts::LICENCE, fonts::GLOBS);
                }
            }
            if rules.role_for(&asset.id) != asset.role || id == "profile/quests_party.toml" {
                descriptor.roles.entry(asset.role.as_str()).or_default().push(id);
            }
            let file = directory.join(id);
            if let Some(parent) = file.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(file, &asset.bytes)?;
        }
        fs::write(directory.join(DESCRIPTOR), toml::to_string(&descriptor)?)?;
        Ok(())
    }
}

fn conflicts(assets: &BTreeMap<String, ValidatedAsset>, id: &str) -> bool {
    if assets.contains_key(id) || id.match_indices('/').any(|(i, _)| assets.contains_key(&id[..i])) {
        return true;
    }
    let prefix = format!("{id}/");
    assets
        .range(prefix.clone()..)
        .next()
        .is_some_and(|(path, _)| path.starts_with(&prefix))
}

#[derive(Serialize)]
struct Descriptor<'a> {
    name: &'a str,
    version: &'a str,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    kinds: BTreeMap<&'a str, Vec<&'a str>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    roles: BTreeMap<&'a str, Vec<&'a str>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    licences: BTreeMap<&'a str, &'a [&'a str]>,
}

/// Check the output's prospective location even when it does not exist yet.
pub(crate) fn output_path(out: &Path, client: &Path) -> FormatResult<PathBuf> {
    let mut resolved = PathBuf::new();
    let absolute = env::current_dir()?.join(out);
    for component in absolute.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                resolved.pop();
            }
            Component::Normal(_) => {
                resolved.push(component);
                match fs::canonicalize(&resolved) {
                    Ok(path) => resolved = path,
                    Err(error) if error.kind() == ErrorKind::NotFound => {}
                    Err(error) => return Err(error.into()),
                }
            }
            _ => resolved.push(component),
        }
    }
    check_input_overlap(&resolved, client, "client")?;
    Ok(resolved)
}

pub(crate) fn check_input_overlap(resolved: &Path, input: &Path, name: &str) -> FormatResult<()> {
    if resolved.starts_with(input)
        || input.starts_with(resolved.join(PACKAGE_NAME))
        || input.starts_with(resolved.join(REPORT))
    {
        return Err(format!("output overlaps the read-only {name} tree").into());
    }
    Ok(())
}

struct OutputLock {
    path: PathBuf,
    file: Option<File>,
}

impl OutputLock {
    fn acquire(out: &Path) -> io::Result<Self> {
        let path = out.join(".cs-convert.lock");
        let file = OpenOptions::new().write(true).create_new(true).open(&path)?;
        Ok(Self {
            path,
            file: Some(file),
        })
    }
}

impl Drop for OutputLock {
    fn drop(&mut self) {
        drop(self.file.take());
        let _ = fs::remove_file(&self.path);
    }
}

pub(crate) fn write(out: &Path, package: Package, report: &Report) -> FormatResult<()> {
    fs::create_dir_all(out)?;
    let _lock = OutputLock::acquire(out)?;
    let mut report_file = tempfile::NamedTempFile::new_in(out)?;
    serde_json::to_writer_pretty(&mut report_file, report)?;
    report_file.write_all(b"\n")?;
    report_file.flush()?;

    let report_path = out.join(REPORT);
    check_destination(&report_path, false)?;
    if report.stopped_early {
        report_file.persist(report_path)?;
        return Ok(());
    }

    let stage = tempfile::tempdir_in(out)?;
    let new = stage.path().join("package");
    let previous = stage.path().join("previous");
    let target = out.join(PACKAGE_NAME);
    package.write(&new)?;

    let replacing = check_destination(&target, true)?;
    if replacing {
        fs::rename(&target, &previous)?;
    }
    let result = fs::rename(&new, &target).and_then(|()| {
        if let Err(error) = report_file.persist(report_path) {
            // Move the new package back out of the way so the old one can be restored.
            fs::rename(&target, &new)?;
            return Err(error.error);
        }
        Ok(())
    });
    if let Err(error) = result {
        if replacing && let Err(rollback) = fs::rename(&previous, &target) {
            let recovery = stage.keep().join("previous");
            return Err(format!(
                "publishing output failed ({error}); restoring the previous package failed ({rollback}); previous package is at {}",
                recovery.display(),
            ).into());
        }
        return Err(error.into());
    }
    Ok(())
}

fn check_destination(path: &Path, directory: bool) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta) if (directory && meta.is_dir()) || (!directory && meta.is_file()) => Ok(true),
        Ok(_) => Err(io::Error::new(
            ErrorKind::AlreadyExists,
            format!("unexpected file type at {}", path.display()),
        )),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn merge_table(target: &mut toml::Table, source: &toml::Table, id: &str) -> FormatResult<()> {
    for (key, value) in source {
        match (target.get_mut(key), value) {
            (Some(toml::Value::Table(into)), toml::Value::Table(from)) => merge_table(into, from, id)?,
            (Some(existing), _) if existing != value => {
                return Err(format!("{id}: `{key}` is generated twice with different values").into());
            }
            (Some(_), _) => {}
            (None, _) => {
                target.insert(key.clone(), value.clone());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod merge_tests {
    use super::*;

    /// Q-2300: `put_all` replaces the assets the package holds and adds the rest together; an asset that changes its
    /// classification or clashes with another is still refused.
    #[test]
    fn q_2300_put_all_replaces_held_assets_and_adds_the_rest() {
        use cs_pack_core::Role;
        let table = |text: &str| -> toml::Table { toml::from_str(text).unwrap() };
        let asset = |id: &str, role, text: &str| {
            ValidatedAsset::toml(id, AssetKind::Profile, role, &table(text)).unwrap()
        };
        let mut package = Package::default();
        package
            .add(vec![asset("profile/a.toml", Role::Client, "v = 1")])
            .unwrap();
        package
            .put_all(vec![
                asset("profile/a.toml", Role::Client, "v = 2"),
                asset("profile/b.toml", Role::Client, "v = 3"),
            ])
            .unwrap();
        assert_eq!(package.peek("profile/a.toml").unwrap().bytes, b"v = 2\n");
        assert!(package.peek("profile/b.toml").is_some());
        assert!(
            package
                .put_all(vec![asset("profile/a.toml", Role::Server, "v = 4")])
                .is_err()
        );
        assert!(
            package
                .put_all(vec![
                    asset("profile/c.toml", Role::Client, "v = 5"),
                    asset("profile/c.toml", Role::Client, "v = 6"),
                ])
                .is_err()
        );
    }

    /// TST-044 (Q-1532, PKG-034): a `profile/world/` file declared `both` or `client` is refused.
    #[test]
    fn pkg_034_profile_world_files_must_be_server() {
        let table: toml::Table = toml::from_str("[sale_board]\nposts = 500").unwrap();
        for role in [cs_pack_core::Role::Both, cs_pack_core::Role::Client] {
            let error = Package::default()
                .merge_toml("profile/world/boards.toml", AssetKind::Profile, role, &table)
                .unwrap_err()
                .to_string();
            assert!(error.contains("must have role server"), "{error}");
        }
        Package::default()
            .merge_toml(
                "profile/world/boards.toml",
                AssetKind::Profile,
                cs_pack_core::Role::Server,
                &table,
            )
            .unwrap();
    }

    #[test]
    fn merge_toml_fills_other_groups_and_refuses_a_clash() {
        let mut package = Package::default();
        let id = "profile/ui/quests_party.toml";
        let first: toml::Table = toml::from_str("[nqp.menu]\npage_size = 10").unwrap();
        let second: toml::Table =
            toml::from_str("[nqp.helper]\nalways = ['a']\n[nqp.menu]\npage_size = 10").unwrap();
        package
            .merge_toml(id, AssetKind::Profile, cs_pack_core::Role::Client, &first)
            .unwrap();
        package
            .merge_toml(id, AssetKind::Profile, cs_pack_core::Role::Client, &second)
            .unwrap();
        let merged: toml::Table =
            toml::from_slice(&package.asset(&id.parse().unwrap()).unwrap().bytes).unwrap();
        assert_eq!(merged["nqp"]["menu"]["page_size"].as_integer(), Some(10));
        assert_eq!(merged["nqp"]["helper"]["always"][0].as_str(), Some("a"));
        let clash: toml::Table = toml::from_str("[nqp.menu]\npage_size = 9").unwrap();
        assert!(
            package
                .merge_toml(id, AssetKind::Profile, cs_pack_core::Role::Client, &clash)
                .is_err()
        );
    }
}
