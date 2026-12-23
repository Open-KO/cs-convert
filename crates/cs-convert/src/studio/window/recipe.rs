//! CONV-057: the recipe tab. The output of a build, saving and loading recipes, and building one: the window's build
//! runs what `cs-convert build <recipe>` runs, with `--pack` as a check box.

use std::{num::NonZeroU64, path::PathBuf};

use cs_tool_shell::{Button, CheckBox, FileFilter, PickKind, PickRequest, Rect, TextField, Ui};

use super::{Action, Options, PickPurpose, Picking, Rows, cells, label, note, output_of, right_cells};
use crate::{
    cli::pack::Release,
    studio::{Output, Recipe, Studio},
};

pub(crate) struct RecipeTab {
    pub(crate) out: TextField,
    pick_out: Button,
    pub(crate) realm: TextField,
    pub(crate) channel: TextField,
    pub(crate) package: TextField,
    pub(crate) path: TextField,
    pick_save: Button,
    pick_load: Button,
    /// What the dialogs of the three pick buttons show.
    requests: [(PickPurpose, PickKind, PickRequest); 3],
    save: Button,
    load: Button,
    pub(crate) pack: CheckBox,
    pub(crate) number: TextField,
    pub(crate) created: TextField,
    build: Button,
    /// The `convert` options of the loaded recipe, kept as they are.
    pub(crate) options: Options,
}

impl RecipeTab {
    pub(crate) fn new(studio: &Studio) -> Self {
        let field = |text: String, placeholder: &str| {
            let mut field = TextField::new(text);
            field.placeholder = placeholder.into();
            field
        };
        let recipes = studio.workspace().recipes_dir();
        let toml = || FileFilter {
            name: "Recipes".into(),
            extensions: vec!["toml".into()],
        };
        Self {
            out: field(String::new(), "Output folder (convert --out)"),
            pick_out: Button::new("Choose..."),
            realm: field(String::new(), "Realm, for packing"),
            channel: field(String::new(), "Channel, for packing"),
            package: field(String::new(), "Package name@version (optional)"),
            path: field(recipes.join("recipe.toml").display().to_string(), "Recipe file"),
            pick_save: Button::new("Save as..."),
            pick_load: Button::new("Open..."),
            requests: [
                (
                    PickPurpose::Output,
                    PickKind::Folder,
                    PickRequest {
                        title: "Choose the output folder".into(),
                        ..PickRequest::default()
                    },
                ),
                (
                    PickPurpose::SaveRecipe,
                    PickKind::File,
                    PickRequest {
                        title: "Save the recipe as (an existing file is replaced)".into(),
                        start: Some(recipes.clone()),
                        filters: vec![toml()],
                    },
                ),
                (
                    PickPurpose::LoadRecipe,
                    PickKind::File,
                    PickRequest {
                        title: "Open a recipe".into(),
                        start: Some(recipes),
                        filters: vec![toml()],
                    },
                ),
            ],
            save: Button::new("Save"),
            load: Button::new("Load"),
            pack: CheckBox::new("Pack a release into <output>/store (--pack)", false),
            number: field("1".into(), "Release number"),
            created: field(String::new(), "Release time, RFC 3339 (or SOURCE_DATE_EPOCH)"),
            build: Button::new("Build"),
            options: Vec::new(),
        }
    }

    /// The output the fields give.
    pub(crate) fn output(&self) -> Result<Output, String> {
        output_of(
            self.out.text(),
            self.realm.text(),
            self.channel.text(),
            self.package.text(),
        )
    }

    pub(crate) fn options(&self) -> Options {
        self.options.clone()
    }

    /// The release to pack, when packing is on.
    pub(crate) fn pack_release(&self, recipe: &Recipe) -> Result<Option<Release>, String> {
        if !self.pack.checked {
            return Ok(None);
        }
        let number: NonZeroU64 = self.number.text().trim().parse().map_err(|_| {
            format!(
                "the release number {:?} is not a whole number from 1",
                self.number.text()
            )
        })?;
        let created = self.created.text().trim();
        Release::from_recipe(recipe, number, (!created.is_empty()).then_some(created)).map(Some)
    }

    /// Fills the fields from a loaded recipe.
    pub(crate) fn take(&mut self, recipe: &Recipe) {
        let text = |value: &Option<String>| value.clone().unwrap_or_default();
        self.out.set_text(recipe.output.dir.display().to_string());
        self.realm.set_text(text(&recipe.output.realm));
        self.channel.set_text(text(&recipe.output.channel));
        self.package.set_text(text(&recipe.output.package));
        self.options = recipe
            .options
            .iter()
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
    }

    /// What the dialog of a recipe button shows.
    pub(crate) fn request(&self, purpose: PickPurpose) -> Option<(PickKind, PickRequest)> {
        self.requests
            .iter()
            .find(|(asked, ..)| *asked == purpose)
            .map(|(_, kind, request)| (*kind, request.clone()))
    }

    /// Takes a path chosen in the dialog of a recipe button: the field, then the save or load.
    pub(crate) fn picked(&mut self, purpose: PickPurpose, path: PathBuf, actions: &mut Vec<Action>) {
        match purpose {
            PickPurpose::Output => self.out.set_text(path.display().to_string()),
            PickPurpose::SaveRecipe => {
                self.path.set_text(path.display().to_string());
                actions.push(Action::SaveRecipe(path));
            }
            PickPurpose::LoadRecipe => {
                self.path.set_text(path.display().to_string());
                actions.push(Action::LoadRecipe(path));
            }
            _ => {}
        }
    }

    fn recipe_path(&self) -> Option<PathBuf> {
        let path = self.path.text().trim();
        (!path.is_empty()).then(|| PathBuf::from(path))
    }

    /// The names of the options the recipe carries as the choices stand (Q-2219: the "maps from" choice adds or drops
    /// `server-maps`), for the tab's note.
    pub(crate) fn option_names(&self, studio: &Studio) -> Vec<String> {
        studio
            .recipe_options(self.options())
            .into_iter()
            .map(|(name, _)| name)
            .collect()
    }

    pub(crate) fn show(
        &mut self,
        ui: &mut Ui<'_>,
        rect: Rect,
        studio: &Studio,
        building: bool,
        picking: Picking,
        actions: &mut Vec<Action>,
    ) {
        let mut rows = Rows::new(ui, rect);
        label(ui, rows.next(), "Output");
        let (out, [pick]) = right_cells(ui, rows.next(), [110.0]);
        self.out.show(ui, out);
        let ready = picking == Picking::Ready;
        self.pick_out.enabled = ready;
        if self.pick_out.show(ui, pick) {
            actions.push(Action::Pick(PickPurpose::Output));
        }
        let [realm, channel, package] = cells(ui, rows.next(), [180.0, 140.0, 0.0]);
        self.realm.show(ui, realm);
        self.channel.show(ui, channel);
        self.package.show(ui, package);
        let names = self.option_names(studio);
        if !names.is_empty() {
            note(
                ui,
                rows.next(),
                &format!("Options the recipe carries: {}", names.join(", ")),
            );
        }

        label(ui, rows.next(), "Recipe file");
        let (path, [save_as, open]) = right_cells(ui, rows.next(), [110.0, 110.0]);
        self.path.show(ui, path);
        self.pick_save.enabled = ready;
        if self.pick_save.show(ui, save_as) {
            actions.push(Action::Pick(PickPurpose::SaveRecipe));
        }
        self.pick_load.enabled = ready;
        if self.pick_load.show(ui, open) {
            actions.push(Action::Pick(PickPurpose::LoadRecipe));
        }
        let [save, load, _] = cells(ui, rows.next(), [110.0, 110.0, 0.0]);
        let path = self.recipe_path();
        self.save.enabled = path.is_some();
        self.load.enabled = path.is_some();
        if self.save.show(ui, save)
            && let Some(path) = &path
        {
            actions.push(Action::SaveRecipe(path.clone()));
        }
        if self.load.show(ui, load)
            && let Some(path) = path
        {
            actions.push(Action::LoadRecipe(path));
        }

        label(ui, rows.next(), "Build");
        self.pack.show(ui, rows.next());
        if self.pack.checked {
            let [number, created] = cells(ui, rows.next(), [140.0, 0.0]);
            self.number.show(ui, number);
            self.created.show(ui, created);
        }
        let [build, hint] = cells(ui, rows.next(), [110.0, 0.0]);
        self.build.enabled = !building;
        if self.build.show(ui, build) {
            actions.push(Action::Build);
        }
        note(
            ui,
            hint,
            if building {
                "Building..."
            } else {
                "Runs cs-convert build on the current choices; the sources are only read."
            },
        );
    }
}
