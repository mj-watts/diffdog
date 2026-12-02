use super::*;
use eframe::{
    App as _,
    egui::{Key, Modifiers},
};
use std::time::{Duration, Instant};

fn git_repo(directory: &Path) -> anyhow::Result<()> {
    crate::process::run(
        std::process::Command::new("/usr/bin/git")
            .current_dir(directory)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .args(["init", "--initial-branch=trunk", "--template="]),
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
fn background_badge_updates_and_each_repo_keeps_its_own_view() -> anyhow::Result<()> {
    let first = tempfile::tempdir()?;
    let second = tempfile::tempdir()?;
    git_repo(first.path())?;
    git_repo(second.path())?;
    let ctx = egui::Context::default();
    focus(&ctx);
    let mut app = App::with_engine(Err("Not needed".into()));
    app.open(&ctx, first.path().to_owned());
    app.open(&ctx, second.path().to_owned());
    poll_until(&mut app, &ctx, |app| {
        app.tabs.iter().all(|tab| tab.view.working_files.is_some())
    });
    let first_id = app.tabs[0].view.id;
    app.tabs[0].view.select_working_tree(&ctx);
    assert!(app.tabs[0].view.show_working_tree);
    assert!(!app.tabs[1].view.show_working_tree);
    assert_eq!(app.active, 1);

    for file in ["one.txt", "two.txt", "three.txt"] {
        std::fs::write(first.path().join(file), "changed\n")?;
    }
    app.tabs[0].view.next_check = None;
    poll_until(&mut app, &ctx, |app| app.tabs[0].label().changes == 3);
    assert_eq!(app.tabs[1].label().changes, 0);
    assert_eq!(app.active, 1);
    app.open(&ctx, first.path().to_owned());
    assert_eq!(app.tabs.len(), 2);
    assert_eq!(app.tabs[app.active].view.id, first_id);
    assert!(app.tabs[app.active].view.show_working_tree);
    Ok(())
}
