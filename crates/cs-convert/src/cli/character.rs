//! CONV-068: `cs-convert character <look.toml> --out <file.glb> [--blender <path>]`, the Character tab's export
//! without the window.
//!
//! It reads and checks the look (CONV-067), converts the look's source's character data as the tab does (its tables
//! whole, into a temporary folder that is removed afterwards), checks the look against that data and dresses it as
//! the tab does (ENG-165's shared dresser, each item's assets converted on demand), checking the clips it names
//! against the body's clip slots. Then it builds the same export request as the tab (the look's clips, else the clip
//! shown: the weapon's stance) and writes ENG-166's `.glb` from the same package, so the bytes are the tab's. With a
//! Blender program (`--blender`, the studio's setting of the same name, or `blender` on the search path) it saves the
//! `.blend` beside it.
//!
//! Exit codes (CONV-068, Q-1859): 0 when the file is written; 2 when the look is invalid or the source cannot dress
//! it (an unknown row, slot, item or clip); 1 when the export fails, the `.blend` included (the `.glb` is kept).
//! There is no viewport here: the clip slots a look is checked against are the shared dresser's, the function the
//! viewport's `clip_slots()` takes its list from (the profile's player bindings for the looks row, then the general
//! ones, then the clip table's names), so the list is the same without a GPU.

use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

use clap::{Args, ValueHint};

use super::{CommandError, CommandResult};
use crate::{
    plugin::Registry,
    studio::{
        Settings, Workspace,
        character::{
            self, CharacterModel, DressError, Dresser, ExportJobSpec, Look, blend, dressing_of, export,
            export_clips,
        },
    },
};

#[derive(Args)]
pub(super) struct CharacterArgs {
    /// The look to dress: a looks file (TOML) saved by the studio's Character tab.
    #[arg(value_hint = ValueHint::FilePath)]
    look: PathBuf,
    /// The glTF binary to write (`.glb`).
    #[arg(long, value_name = "FILE.glb", value_hint = ValueHint::FilePath)]
    out: PathBuf,
    /// A Blender program, to save a `.blend` beside the `.glb`. It is never installed or downloaded.
    #[arg(long, value_name = "PATH", value_hint = ValueHint::ExecutablePath)]
    blender: Option<PathBuf>,
}

fn bad(why: String) -> CommandError {
    (2, why.into())
}

fn failed(why: String) -> CommandError {
    (1, why.into())
}

/// Runs `cs-convert character`. The warnings of the package's build and its profile's load (ENG-164) that matter to a
/// character are written to `warnings`, one per line, in the order they came, as `cs-convert build` writes its
/// packing warnings.
pub(super) fn run(
    registry: &Registry,
    args: &CharacterArgs,
    out: &mut dyn Write,
    warnings: &mut dyn Write,
) -> CommandResult {
    if !args
        .out
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("glb"))
    {
        return Err(bad(format!(
            "--out {}: give a file ending in .glb",
            args.out.display()
        )));
    }
    let look = Look::load(&args.look).map_err(|error| bad(format!("{}: {error}", args.look.display())))?;
    let temp =
        tempfile::tempdir().map_err(|error| failed(format!("cannot make a temporary folder: {error}")))?;
    let (package, model) = source_model(registry, &look, temp.path())?;
    let wrong = |error: character::LookError| bad(format!("{}: {error}", args.look.display()));
    model.check(&look).map_err(wrong)?;

    // ENG-165: the look dressed with the engine's shared dresser, as the tab dresses it, each item's assets converted
    // on demand; the clip shown is the weapon's stance, as in the tab before a clip is chosen.
    let dressing = dressing_of(&model, &look).map_err(wrong)?;
    let mut dresser = Dresser::new(package, look.source.clone(), temp.path().join("dress"));
    let dressed = dresser
        .dress(registry, &dressing, true, Default::default())
        .map_err(|error| {
            let why = format!("{}: {error}", args.look.display());
            match error {
                DressError::Undressable(_) => bad(why),
                DressError::Failed(_) => failed(why),
            }
        })?;
    for warning in &dressed.warnings {
        let _ = writeln!(warnings, "{warning}");
    }
    let slots: Vec<String> = dressed.clip_slots.iter().map(|slot| slot.name.clone()).collect();
    if let Some(clip) = look.clips.iter().find(|clip| !slots.contains(clip)) {
        return Err(bad(format!(
            "{}: the body has no clip slot {clip}",
            args.look.display()
        )));
    }

    // ENG-166: the same request the tab builds for this look, from the same package.
    let clips = export_clips(false, &look.clips, dressed.dressing.clip.as_deref(), &slots);
    let settings = Workspace::default_dir()
        .map(|dir| Settings::read(&dir))
        .unwrap_or_default();
    let path_var = std::env::var_os("PATH");
    let blender = blend::find_blender(
        args.blender.as_deref(),
        settings.blender.as_deref(),
        path_var.as_deref(),
    );
    let spec = ExportJobSpec {
        package: dressed.export.clone(),
        request: export::request(&dressed.dressing, clips),
        out: args.out.clone(),
        source: look.source.clone(),
        blender,
        search_path: false,
        blender_timeout: blend::TIMEOUT,
    };
    let written = export::run(spec, &AtomicBool::new(false))
        .map_err(|error| (error.code(), format!("{}: {error}", args.look.display()).into()))?;
    let _ = writeln!(out, "wrote {} ({} bytes)", written.glb.display(), written.bytes);
    match written.blend {
        None => Ok(0),
        Some(Ok(blend)) => {
            let _ = writeln!(out, "wrote {}", blend.display());
            Ok(0)
        }
        Some(Err(failure)) => Err(failed(format!(
            "the .blend was not saved (the .glb is kept): {failure}"
        ))),
    }
}

/// The character data of the look's source, converted into `temp`: its folder package and the model read from it.
fn source_model(
    registry: &Registry,
    look: &Look,
    temp: &Path,
) -> Result<(PathBuf, CharacterModel), CommandError> {
    let tables = character::convert_tables(
        registry,
        &look.source,
        None,
        &temp.join("data"),
        Default::default(),
    );
    let Some(package) = tables.package else {
        let first = tables
            .report
            .first()
            .map_or("see its report", String::as_str)
            .to_owned();
        return Err((
            tables.code.max(1),
            format!(
                "the character data of {} did not convert: {first}",
                look.source.display()
            )
            .into(),
        ));
    };
    let model = CharacterModel::read(&package)
        .map_err(|error| failed(format!("the character data does not read: {error}")))?;
    Ok((package, model))
}
