use super::*;
use eframe::{
    App as _,
    egui::{Key, Modifiers},
};
use std::time::{Duration, Instant};

fn git_repo(directory: &Path) -> anyhow::Result<()> {
    git(
        directory,
        &["init", "--initial-branch=trunk", "--template="],
    )
}

fn git(directory: &Path, args: &[&str]) -> anyhow::Result<()> {
    crate::process::run(
        std::process::Command::new("/usr/bin/git")
            .current_dir(directory)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "Fixture")
            .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
            .env("GIT_COMMITTER_NAME", "Fixture")
            .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
            .args(args),
        8192,
    )?;
    Ok(())
}

fn focus(ctx: &egui::Context) {
    ctx.run_ui(
        egui::RawInput {
            focused: true,
            ..Default::default()
        },
        |_| {},
    )
    .textures_delta
    .clear();
}

fn poll_until(app: &mut App, ctx: &egui::Context, ready: impl Fn(&App) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !ready(app) {
        assert!(
            Instant::now() < deadline,
            "Repository tabs did not finish updating"
        );
        app.poll_tabs(ctx);
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn press(app: &mut App, ctx: &egui::Context, key: Key, mods: Modifiers) {
    let mut input = egui::RawInput {
        events: vec![egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: mods,
        }],
        ..Default::default()
    };
    app.raw_input_hook(ctx, &mut input);
    assert!(input.events.is_empty());
}

#[test]
fn shortcuts_switch_numbered_tabs_and_close_the_active_tab() {
    let ctx = egui::Context::default();
    let mut app = App::with_engine(Err("Not needed".into()));
    for id in 0..3 {
        let mut view = RepoView::with_engine(Err("Not needed".into()));
        view.id = id;
        app.tabs.push(Tab {
            directory: Some(format!("repo-{id}").into()),
            view,
        });
    }
    let mac_cmd = Modifiers {
        mac_cmd: true,
        command: true,
        ..Modifiers::NONE
    };
    press(&mut app, &ctx, Key::Num2, mac_cmd);
    assert_eq!(app.active, 1);
    press(&mut app, &ctx, Key::Num9, mac_cmd);
    assert_eq!(app.active, 1);
    let ctrl = Modifiers {
        ctrl: true,
        ..Modifiers::NONE
    };
    press(&mut app, &ctx, Key::Tab, ctrl);
    assert_eq!(app.active, 2);
    press(&mut app, &ctx, Key::Tab, ctrl);
    assert_eq!(app.active, 0);
    press(&mut app, &ctx, Key::Tab, ctrl | Modifiers::SHIFT);
    assert_eq!(app.active, 2);
    app.close(&ctx, 0, false);
    assert_eq!(app.tabs[app.active].view.id, 2);
    press(&mut app, &ctx, Key::W, mac_cmd);
    assert_eq!(app.tabs[app.active].view.id, 1);
    press(&mut app, &ctx, Key::W, mac_cmd);
    assert!(app.tabs.is_empty());
}

#[test]
fn command_f_focuses_file_search_and_native_select_all_can_clear_it() {
    let ctx = egui::Context::default();
    let mut app = App::with_engine(Err("Not needed".into()));
    let mut view = RepoView::with_engine(Err("Not needed".into()));
    view.repo = Some(crate::git::Repo(".".into()));
    app.tabs.push(Tab {
        directory: Some(".".into()),
        view,
    });
    let cmd = Modifiers {
        mac_cmd: true,
        command: true,
        ..Modifiers::NONE
    };
    let key = |key, modifiers| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };
    let frame = |app: &mut App, events| {
        let mut input = egui::RawInput {
            events,
            ..Default::default()
        };
        app.raw_input_hook(&ctx, &mut input);
        ctx.run_ui(input, |ui| app.tabs[0].view.files_panel(ui))
            .textures_delta
            .clear();
    };
    for erase in [Key::Backspace, Key::Delete] {
        app.tabs[0]
            .view
            .restore_file_query("KNOWLEDGE_TRANSFER".into());
        frame(&mut app, vec![key(Key::F, cmd)]);
        assert!(app.tabs[0].view.file_search.has_focus(&ctx));
        frame(
            &mut app,
            vec![key(Key::A, cmd), key(erase, Modifiers::NONE)],
        );
        assert!(app.tabs[0].view.saved_file_query().is_empty());
    }
}

#[test]
fn escape_restores_the_pane_for_arrow_navigation_without_clearing_search() {
    use crate::{git::File, navigation::Target};

    let ctx = egui::Context::default();
    let mut app = App::with_engine(Err("Not needed".into()));
    let mut view = RepoView::with_engine(Err("Not needed".into()));
    view.repo = Some(crate::git::Repo(".".into()));
    view.has_working_tree = true;
    view.set_files(
        ["first.txt", "matching.txt"]
            .map(|path| File {
                status: "M".into(),
                old_path: path.into(),
                new_path: path.into(),
                old: None,
                new: None,
            })
            .into(),
    );
    view.restore_file_query("match".into());
    app.tabs.push(Tab {
        directory: Some(".".into()),
        view,
    });
    let cmd = Modifiers {
        mac_cmd: true,
        command: true,
        ..Modifiers::NONE
    };
    for (before, after) in [
        (Target::Reference, Target::Reference),
        (Target::Diff, Target::Diff),
        (Target::File(0), Target::File(1)),
    ] {
        app.tabs[0].view.keyboard = Some(before);
        press(&mut app, &ctx, Key::F, cmd);
        ctx.run_ui(egui::RawInput::default(), |ui| {
            app.tabs[0].view.files_panel(ui)
        })
        .textures_delta
        .clear();
        assert!(app.tabs[0].view.file_search.has_focus(&ctx));
        press(&mut app, &ctx, Key::Escape, Modifiers::NONE);
        assert!(!app.tabs[0].view.file_search.has_focus(&ctx));
        assert_eq!(app.tabs[0].view.keyboard, Some(after));
        assert_eq!(app.tabs[0].view.saved_file_query(), "match");
        if after == Target::Reference {
            press(&mut app, &ctx, Key::ArrowDown, Modifiers::NONE);
            app.tabs[0].view.navigate(&ctx);
            assert_eq!(app.tabs[0].view.keyboard, Some(Target::Current));
        }
    }
}

#[test]
fn double_click_opens_the_picker_only_after_the_new_tab_is_drawn() {
    let ctx = egui::Context::default();
    let mut app = App::with_engine(Err("Not needed".into()));
    app.apply(&ctx, Action::NewTabAndOpen, false);
    assert!(app.tabs[app.active].path().is_none());
    let frame = ctx.cumulative_frame_nr();
    assert!(!app.picker_due(frame));
    assert!(app.picker_due(frame + 1));
    assert!(!app.picker_due(frame + 2));
    assert!(app.tabs[app.active].path().is_none());
}

#[test]
fn new_empty_tab_is_selected_and_reused_when_opening_a_repository() -> anyhow::Result<()> {
    let ctx = egui::Context::default();
    let mut app = App::with_engine(Err("Not needed".into()));
    let mac_cmd = Modifiers {
        mac_cmd: true,
        command: true,
        ..Modifiers::NONE
    };
    press(&mut app, &ctx, Key::T, mac_cmd);
    app.apply(&ctx, Action::NewTab, false);
    assert_eq!(app.active, 1);
    let id = app.tabs[1].view.id;
    assert!(app.tabs[1].path().is_none());
    assert!(app.tabs[1].view.pending.is_none());
    assert!(!app.open_requested);
    let repo = tempfile::tempdir()?;
    git_repo(repo.path())?;
    app.open(&ctx, repo.path().to_owned());
    assert_eq!(app.tabs.len(), 2);
    assert_eq!(app.tabs[1].view.id, id);
    poll_until(&mut app, &ctx, |app| app.tabs[1].view.repo.is_some());
    assert!(app.tabs[0].path().is_none());
    Ok(())
}

#[test]
fn returning_to_working_tree_reopens_selected_file_and_falls_back_when_removed()
-> anyhow::Result<()> {
    let repo = tempfile::tempdir()?;
    git_repo(repo.path())?;
    git(repo.path(), &["commit", "--allow-empty", "-m", "Baseline"])?;
    let removed = repo.path().join("z.txt");
    std::fs::write(repo.path().join("a.txt"), "first\n")?;
    std::fs::write(&removed, "second\n")?;
    let ctx = egui::Context::default();
    focus(&ctx);
    let mut app = App::with_engine(Err("Not needed".into()));
    app.open(&ctx, repo.path().to_owned());
    poll_until(&mut app, &ctx, |app| {
        app.tabs[0].view.working_files.is_some()
    });
    let view = &mut app.tabs[0].view;
    view.select_working_tree(&ctx);
    let file = view
        .files
        .iter()
        .position(|file| file.new_path == "z.txt")
        .unwrap();
    view.choose_file(&ctx, file);
    view.select_history_commit(&ctx, 0);
    view.select_working_tree(&ctx);
    let selected = |app: &App, path: &str| {
        app.tabs[0]
            .view
            .working_selection()
            .is_some_and(|item| item.file.path == path)
    };
    assert!(selected(&app, "z.txt"));
    std::fs::remove_file(removed)?;
    let view = &mut app.tabs[0].view;
    view.next_check = None;
    view.snapshot = None;
    poll_until(&mut app, &ctx, |app| {
        selected(app, "a.txt") && app.tabs[0].view.view.is_some()
    });
    let view = &mut app.tabs[0].view;
    view.select_history_commit(&ctx, 0);
    view.select_working_tree(&ctx);
    assert!(selected(&app, "a.txt"));
    Ok(())
}

#[test]
fn saved_session_reopens_tabs_commits_and_files() -> anyhow::Result<()> {
    use crate::git::WorkingSide;
    #[derive(Default)]
    struct Storage(std::collections::HashMap<String, String>);
    impl eframe::Storage for Storage {
        fn get_string(&self, key: &str) -> Option<String> {
            self.0.get(key).cloned()
        }
        fn set_string(&mut self, key: &str, value: String) {
            self.0.insert(key.into(), value);
        }
        fn remove_string(&mut self, key: &str) {
            self.0.remove(key);
        }
        fn flush(&mut self) {}
    }
    let first = tempfile::tempdir()?;
    let second = tempfile::tempdir()?;
    let work = second.path().join("two.txt");
    git_repo(first.path())?;
    git_repo(second.path())?;
    for path in ["a.txt", "z.txt"] {
        std::fs::write(first.path().join(path), "one\n")?;
    }
    git(first.path(), &["add", "."])?;
    git(first.path(), &["commit", "-m", "Saved commit"])?;
    git(
        first.path(),
        &["commit", "--allow-empty", "-m", "Branch tip"],
    )?;
    git(first.path(), &["branch", "saved-branch"])?;
    std::fs::write(second.path().join("one.txt"), "first\n")?;
    std::fs::write(&work, "staged\n")?;
    git(second.path(), &["add", "two.txt"])?;
    std::fs::write(&work, "unstaged\n")?;

    let ctx = egui::Context::default();
    focus(&ctx);
    let mut app = App::with_engine(Err("Not needed".into()));
    app.open(&ctx, first.path().to_owned());
    app.open(&ctx, second.path().to_owned());
    app.new_tab(&ctx, false);
    poll_until(&mut app, &ctx, |app| {
        app.tabs[0].view.repo.is_some() && app.tabs[1].view.working_files.is_some()
    });
    let first_view = &mut app.tabs[0].view;
    let branch = first_view
        .refs
        .iter()
        .position(|r| r.name == "Branch: saved-branch")
        .unwrap();
    first_view.history(&ctx, branch, false);
    poll_until(&mut app, &ctx, |app| app.tabs[0].view.pending.is_none());
    app.tabs[0].view.select_history_commit(&ctx, 1);
    poll_until(&mut app, &ctx, |app| app.tabs[0].view.files.len() == 2);
    let first_view = &mut app.tabs[0].view;
    let saved_id = first_view.commits[1].id.clone();
    let file = first_view
        .files
        .iter()
        .position(|file| file.new_path == "z.txt")
        .unwrap();
    first_view.choose_file(&ctx, file);
    let working = &mut app.tabs[1].view;
    working.select_working_tree(&ctx);
    let file = working
        .files
        .iter()
        .position(|file| file.new_path == "two.txt")
        .unwrap();
    working.choose_working_file(&ctx, file, WorkingSide::Staged, None);
    app.activate(&ctx, 1, false);
    app.colour_syntax = true;
    let mut storage = Storage::default();
    app.save(&mut storage);
    drop(app);

    let ctx = egui::Context::default();
    focus(&ctx);
    let mut reopened = App::with_engine(Err("Not needed".into()));
    reopened.restore_session(&ctx, &storage);
    assert!(reopened.colour_syntax);
    assert_eq!(reopened.active, 1);
    assert_eq!(reopened.tabs.len(), 3);
    poll_until(&mut reopened, &ctx, |app| {
        app.tabs[0].view.view.is_some() && app.tabs[1].view.view.is_some()
    });
    let first_view = &reopened.tabs[0].view;
    assert_eq!(
        first_view.refs[first_view.reference].name,
        "Branch: saved-branch"
    );
    assert_eq!(
        first_view.commits[first_view.selected.unwrap()].id,
        saved_id
    );
    assert_eq!(first_view.files[first_view.file.unwrap()].new_path, "z.txt");
    let working = &reopened.tabs[1].view;
    assert!(working.show_working_tree);
    assert_eq!(working.files[working.file.unwrap()].new_path, "two.txt");
    assert_eq!(working.working_side, WorkingSide::Staged);
    assert!(reopened.tabs[2].path().is_none());
    Ok(())
}

#[test]
fn detection_runs_before_the_window_regains_focus() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    git_repo(dir.path())?;
    let ctx = egui::Context::default();
    focus(&ctx);
    let mut app = App::with_engine(Err("Not needed".into()));
    app.open(&ctx, dir.path().to_owned());
    poll_until(&mut app, &ctx, |app| {
        app.tabs[0].view.working_files.is_some()
    });
    std::fs::write(dir.path().join("edited.txt"), "changed in another app")?;
    app.tabs[0].view.next_check = Some(Instant::now());
    let mut hidden = egui::RawInput {
        focused: false,
        ..Default::default()
    };
    hidden
        .viewports
        .get_mut(&egui::ViewportId::ROOT)
        .unwrap()
        .minimized = Some(true);
    // Exercise the same logic path without doing a UI pass or showing the window.
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let _ = ctx.run_logic(&hidden, |ctx| app.poll_tabs(ctx));
        if app.tabs[0]
            .label(app.clock.elapsed().as_secs_f64() + 20.0)
            .indicator
            .bell
            == 1.0
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "no notification while the app was hidden"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(!app.window_focused);
    assert_eq!(
        app.tabs[0].label(app.clock.elapsed().as_secs_f64()).changes,
        1
    );
    focus(&ctx);
    app.poll_tabs(&ctx);
    assert_eq!(
        app.tabs[0]
            .label(app.clock.elapsed().as_secs_f64() + 20.0)
            .indicator
            .bell,
        0.0
    );
    Ok(())
}

#[test]
fn background_repositories_report_changes_until_selected() -> anyhow::Result<()> {
    let first = tempfile::tempdir()?;
    let second = tempfile::tempdir()?;
    git_repo(first.path())?;
    git_repo(second.path())?;
    std::fs::write(first.path().join("one.txt"), "already dirty\n")?;
    let ctx = egui::Context::default();
    focus(&ctx);
    let mut app = App::with_engine(Err("Not needed".into()));
    app.open(&ctx, first.path().to_owned());
    app.open(&ctx, second.path().to_owned());
    poll_until(&mut app, &ctx, |app| {
        app.tabs.iter().all(|tab| tab.view.working_files.is_some())
    });
    let first_id = app.tabs[0].view.id;
    assert_eq!(app.tabs[0].label(0.0).changes, 1);
    assert_eq!(app.tabs[0].label(0.0).indicator.bell, 0.0);
    app.tabs[0].view.select_working_tree(&ctx);
    assert!(app.tabs[0].view.show_working_tree);
    assert!(!app.tabs[1].view.show_working_tree);
    assert_eq!(app.active, 1);

    for file in ["one.txt", "two.txt", "three.txt"] {
        std::fs::write(first.path().join(file), "changed\n")?;
    }
    app.tabs[0].view.next_check = None;
    poll_until(&mut app, &ctx, |app| app.tabs[0].label(0.0).changes == 3);
    assert_eq!(app.tabs[1].label(0.0).changes, 0);
    assert_eq!(app.active, 1);
    let after_flash = app.clock.elapsed().as_secs_f64() + 10.0;
    assert_eq!(app.tabs[0].label(after_flash).indicator.bell, 1.0);
    assert_eq!(app.tabs[0].label(after_flash).indicator.flash, 0.0);
    app.open(&ctx, first.path().to_owned());
    assert_eq!(app.tabs[0].label(after_flash).indicator.bell, 0.0);
    assert_eq!(app.tabs.len(), 2);
    assert_eq!(app.tabs[app.active].view.id, first_id);
    assert!(app.tabs[app.active].view.show_working_tree);

    // Editing an already-dirty file should notify even when the count and Git status stay the same.
    app.activate(&ctx, 1, false);
    std::fs::write(
        first.path().join("one.txt"),
        "updated while in the background\n",
    )?;
    app.tabs[0].view.next_check = None;
    poll_until(&mut app, &ctx, |app| {
        app.tabs[0].label(after_flash).indicator.bell > 0.0
    });
    assert_eq!(app.tabs[0].label(after_flash).changes, 3);
    Ok(())
}
