use crate::process::run;
use anyhow::{Context, Result, ensure};
use eframe::egui;
use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
    process::Command,
};

fn setting_id() -> egui::Id {
    egui::Id::unique("diffdog.external-editor-app")
}

fn is_app(path: &Path) -> bool {
    path.is_absolute()
        && path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
        && path.is_dir()
}

fn editor(ctx: &egui::Context) -> Option<PathBuf> {
    ctx.data_mut(|data| data.get_persisted::<PathBuf>(setting_id()))
        .filter(|path| is_app(path))
}

pub(super) fn edit_label(ctx: &egui::Context) -> String {
    editor(ctx)
        .and_then(|app| {
            app.file_stem()
                .map(|name| name.to_string_lossy().into_owned())
        })
        .map_or_else(
            || "Open in Editor".to_owned(),
            |name| format!("Open in {name}"),
        )
}

pub(super) fn choose_editor(ctx: &egui::Context) -> Result<bool> {
    let directory = editor(ctx)
        .and_then(|path| path.parent().map(Path::to_owned))
        .unwrap_or_else(|| PathBuf::from("/Applications"));
    let Some(path) = rfd::FileDialog::new()
        .set_title("Choose a text editor")
        .set_directory(directory)
        .add_filter("Applications", &["app"])
        .pick_file()
    else {
        return Ok(false);
    };
    ensure!(
        is_app(&path),
        "Choose an installed macOS application (.app)"
    );
    ctx.data_mut(|data| data.insert_persisted(setting_id(), path));
    Ok(true)
}

#[derive(Clone, Copy)]
pub(super) enum FileAction {
    Reveal,
    Edit,
}

pub(super) fn available_path(root: &Path, path: &OsStr) -> Option<PathBuf> {
    let relative = Path::new(path);
    if relative.as_os_str().is_empty()
        || !relative
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(_)))
    {
        return None;
    }
    let path = root.join(relative);
    // Reject an intermediate symlink leaving the repository. Reveal a final
    // symlink itself in Finder, rather than substituting its destination.
    path.parent()?
        .canonicalize()
        .ok()?
        .starts_with(root)
        .then_some(())?;
    path.symlink_metadata().ok()?;
    Some(path)
}

pub(super) fn can_edit(root: &Path, path: &Path) -> bool {
    path.canonicalize()
        .is_ok_and(|target| target.starts_with(root) && target.is_file())
}

pub(super) fn command(
    ctx: &egui::Context,
    action: FileAction,
    root: &Path,
    relative: &OsStr,
) -> Result<Command> {
    let path = available_path(root, relative).context("The file is not present in the checkout")?;
    let mut command = Command::new("/usr/bin/open");
    match action {
        FileAction::Reveal => {
            command.arg("-R");
        }
        FileAction::Edit => {
            ensure!(
                can_edit(root, &path),
                "The file is not a regular file in the checkout"
            );
            if let Some(app) = editor(ctx) {
                command.arg("-a").arg(app);
            } else {
                command.arg("-t");
            }
        }
    }
    command.arg(path);
    Ok(command)
}

pub(super) fn launch(mut command: Command) -> Result<()> {
    run(&mut command, 8192)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{ffi::OsString, fs, os::unix::fs::symlink};

    #[test]
    fn finder_and_editor_use_literal_checkout_paths() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let file = OsStr::new("-file with spaces $(literal).txt");
        fs::write(root.join(file), "demo")?;
        let ctx = egui::Context::default();
        let args = |action| -> Result<Vec<OsString>> {
            Ok(command(&ctx, action, &root, file)?
                .get_args()
                .map(OsStr::to_owned)
                .collect())
        };
        assert_eq!(
            args(FileAction::Reveal)?,
            ["-R".into(), root.join(file).into_os_string()]
        );
        assert_eq!(edit_label(&ctx), "Open in Editor");
        assert_eq!(
            args(FileAction::Edit)?,
            ["-t".into(), root.join(file).into_os_string()]
        );
        let app = root.join("Custom Editor.app");
        fs::create_dir(&app)?;
        ctx.data_mut(|data| data.insert_persisted(setting_id(), app.clone()));
        assert_eq!(edit_label(&ctx), "Open in Custom Editor");
        assert_eq!(
            args(FileAction::Edit)?,
            [
                "-a".into(),
                app.clone().into_os_string(),
                root.join(file).into_os_string()
            ]
        );

        fs::remove_dir(app)?;
        assert_eq!(edit_label(&ctx), "Open in Editor");
        assert_eq!(
            args(FileAction::Edit)?,
            ["-t".into(), root.join(file).into_os_string()]
        );

        let outside = tempfile::tempdir()?;
        fs::write(outside.path().join("private.txt"), "outside checkout")?;
        symlink(outside.path(), root.join("linked-dir"))?;
        symlink(outside.path().join("private.txt"), root.join("linked-file"))?;
        assert!(
            command(
                &ctx,
                FileAction::Reveal,
                &root,
                OsStr::new("linked-dir/private.txt")
            )
            .is_err()
        );
        assert!(command(&ctx, FileAction::Reveal, &root, OsStr::new("linked-file")).is_ok());
        assert!(command(&ctx, FileAction::Edit, &root, OsStr::new("linked-file")).is_err());
        assert!(command(&ctx, FileAction::Edit, &root, OsStr::new("deleted.txt")).is_err());
        Ok(())
    }
}
