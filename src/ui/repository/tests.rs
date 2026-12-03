use super::*;
use crate::git::{WorkingContent, WorkingSide};

#[test]
fn refresh_reads_new_local_commits_and_branches_without_losing_selection() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let git = |args: &[&str]| {
        crate::process::run(
            std::process::Command::new("/usr/bin/git")
                .current_dir(dir.path())
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_AUTHOR_NAME", "Fixture")
                .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
                .env("GIT_COMMITTER_NAME", "Fixture")
                .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
                .args(args),
            8192,
        )
    };
    git(&["init", "--initial-branch=demo", "--template="])?;
    git(&["commit", "--allow-empty", "-m", "Before refresh"])?;
    let ctx = egui::Context::default();
    let mut app = RepoView::with_engine(Err("Not needed by this fixture".into()));
    let wait = |app: &mut RepoView| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while app.pending.is_some() && std::time::Instant::now() < deadline {
            app.receive(&ctx);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(
            app.pending.is_none() && app.error.is_none(),
            "{:?}",
            app.error
        );
    };
    app.open(&ctx, dir.path().to_owned());
    wait(&mut app);
    assert_eq!(app.commits.len(), 1);
    assert_eq!(app.selected, Some(0));
    let original = app.commits[0].id.clone();
    git(&["commit", "--allow-empty", "-m", "After refresh"])?;
    git(&["branch", "new-branch"])?;
    app.refresh(&ctx);
    wait(&mut app);
    assert!(
        app.refs
            .iter()
            .any(|reference| reference.name == "Branch: new-branch")
    );
    assert_eq!(app.commits[0].subject, "After refresh");
    assert_eq!(app.commits[app.selected.unwrap()].id, original);
    Ok(())
}

#[test]
fn returning_to_a_commit_reopens_its_last_selected_file() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let git = |args: &[&str]| {
        crate::process::run(
            std::process::Command::new("/usr/bin/git")
                .current_dir(dir.path())
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_AUTHOR_NAME", "Fixture")
                .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
                .env("GIT_COMMITTER_NAME", "Fixture")
                .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
                .args(args),
            8192,
        )
    };
    git(&["init", "--initial-branch=demo", "--template="])?;
    std::fs::create_dir(dir.path().join("src"))?;
    for (message, text) in [("Earlier", "one\n"), ("Later", "two\n")] {
        std::fs::write(dir.path().join("README.md"), text)?;
        std::fs::write(dir.path().join("src/target.txt"), text)?;
        git(&["add", "."])?;
        git(&["commit", "-m", message])?;
    }
    let ctx = egui::Context::default();
    let mut app = RepoView::with_engine(Err("Not needed by this fixture".into()));
    let wait = |app: &mut RepoView| {
        let deadline = Instant::now() + Duration::from_secs(5);
        while app.pending.is_some() {
            assert!(Instant::now() < deadline);
            app.receive(&ctx);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(app.error.is_none(), "{:?}", app.error);
        assert!(app.view.is_some());
    };
    fn selected(app: &RepoView) -> &std::ffi::OsStr {
        &app.files[app.file.unwrap()].new_path
    }
    app.open(&ctx, dir.path().to_owned());
    wait(&mut app);
    assert_eq!(selected(&app), "README.md");
    let later = app.commits[0].id.clone();
    let file = app
        .files
        .iter()
        .position(|file| file.new_path == "src/target.txt")
        .unwrap();
    app.choose_file(&ctx, file);
    wait(&mut app);
    app.select_history_commit(&ctx, 1);
    wait(&mut app);
    assert_eq!(selected(&app), "README.md");
    app.choose_file(&ctx, app.file.unwrap());
    app.collapsed_dirs.insert("src".into());
    git(&["commit", "--allow-empty", "-m", "New tip"])?;
    app.refresh(&ctx);
    wait(&mut app);
    let index = app
        .commits
        .iter()
        .position(|commit| commit.id == later)
        .unwrap();
    assert_eq!(index, 1);
    app.select_history_commit(&ctx, index);
    wait(&mut app);
    assert_eq!(selected(&app), "src/target.txt");
    assert!(!app.collapsed_dirs.contains(std::path::Path::new("src")));
    assert!(app.reveal_selected_file);
    Ok(())
}

#[test]
fn background_checks_notice_files_and_commits_without_resetting_the_view() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let git = |args: &[&str]| {
        crate::process::run(
            std::process::Command::new("/usr/bin/git")
                .current_dir(dir.path())
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_AUTHOR_NAME", "Fixture")
                .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
                .env("GIT_COMMITTER_NAME", "Fixture")
                .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
                .args(args),
            8192,
        )
    };
    git(&["init", "--initial-branch=demo", "--template="])?;
    git(&["commit", "--allow-empty", "-m", "Baseline"])?;
    let ctx = egui::Context::default();
    let focus = |focused| {
        ctx.run_ui(
            egui::RawInput {
                focused,
                ..Default::default()
            },
            |_| {},
        )
        .textures_delta
        .clear();
    };
    focus(true);
    let mut app = RepoView::with_engine(Err("Not needed by this fixture".into()));
    app.open(&ctx, dir.path().to_owned());
    let wait = |app: &mut RepoView| {
        let deadline = Instant::now() + Duration::from_secs(5);
        while app.pending.is_some() || app.snapshot.is_some() {
            assert!(
                Instant::now() < deadline,
                "Repository worker did not finish"
            );
            app.receive(&ctx);
            app.check_repository(&ctx, true);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(app.error.is_none(), "{:?}", app.error);
    };
    let check = |app: &mut RepoView| {
        app.next_check = Some(Instant::now());
        app.check_repository(&ctx, true);
        assert!(app.snapshot.is_some());
        wait(app);
    };
    wait(&mut app);
    assert!(
        app.working_files
            .as_ref()
            .unwrap()
            .as_ref()
            .unwrap()
            .is_empty()
    );
    let original = app.commits[0].id.clone();
    app.select_working_tree(&ctx);
    assert!(app.show_working_tree);
    let serial = app.serial;
    git(&["branch", "aaa"])?;
    check(&mut app);
    assert!(app.refs.iter().any(|r| r.name == "Branch: aaa"));
    assert_eq!(
        app.serial, serial,
        "Ref-list changes need no history reload"
    );

    let lockfile = dir.path().join("package-lock.json");
    std::fs::write(&lockfile, "local changes\n")?;
    check(&mut app);
    assert_eq!(app.files.len(), 1);
    assert_eq!(app.files[app.file.unwrap()].new_path, "package-lock.json");
    assert_eq!(app.working_selection().unwrap().file.index, b'?');
    fn bytes(app: &RepoView) -> &WorkingContent {
        app.working_bytes.as_ref().unwrap().as_deref().unwrap()
    }
    assert_eq!(
        bytes(&app).after.as_deref(),
        Some(b"local changes\n".as_slice())
    );
    assert!(app.view.is_some());

    let unchanged = app.serial;
    check(&mut app);
    assert_eq!(
        app.serial, unchanged,
        "An unchanged poll must not rerender the diff"
    );

    std::fs::write(&lockfile, "another edit with the same status\n")?;
    app.next_check = Some(Instant::now());
    app.check_repository(&ctx, true);
    let deadline = Instant::now() + Duration::from_secs(5);
    while app.pending.is_none() {
        assert!(Instant::now() < deadline, "No live diff update started");
        app.check_repository(&ctx, true);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(app.pending, Some(super::super::jobs::UPDATING_WORKING_DIFF));
    assert!(
        app.view.is_some(),
        "Keep the visible diff during live refresh"
    );
    assert_eq!(
        bytes(&app).after.as_deref(),
        Some(b"local changes\n".as_slice())
    );
    wait(&mut app);
    assert_eq!(
        bytes(&app).after.as_deref(),
        Some(b"another edit with the same status\n".as_slice())
    );
    git(&["add", "package-lock.json"])?;
    std::fs::write(&lockfile, "unstaged change\n")?;
    check(&mut app);
    assert_eq!(app.working_side, WorkingSide::Unstaged);
    assert_eq!(
        bytes(&app).after.as_deref(),
        Some(b"unstaged change\n".as_slice())
    );
    app.choose_working_file(&ctx, app.file.unwrap(), WorkingSide::Staged, None);
    wait(&mut app);
    assert!(bytes(&app).before.is_none());
    assert_eq!(
        bytes(&app).after.as_deref(),
        Some(b"another edit with the same status\n".as_slice())
    );

    git(&["add", "package-lock.json"])?;
    check(&mut app);
    assert_eq!(app.working_side, WorkingSide::Staged);
    assert_eq!(
        bytes(&app).after.as_deref(),
        Some(b"unstaged change\n".as_slice())
    );
    git(&["reset", "-q", "HEAD", "--", "package-lock.json"])?;
    check(&mut app);
    assert_eq!(app.working_side, WorkingSide::Unstaged);
    assert_eq!(app.working_selection().unwrap().file.index, b'?');
    git(&["add", "package-lock.json"])?;
    git(&["commit", "-m", "Lockfile changed"])?;
    check(&mut app);
    assert!(
        app.working_files
            .as_ref()
            .unwrap()
            .as_ref()
            .unwrap()
            .is_empty()
    );
    assert_eq!(app.commits[0].subject, "Lockfile changed");
    assert_eq!(app.commits[app.selected.unwrap()].id, original);
    assert!(app.show_working_tree);
    focus(false);
    app.check_repository(&ctx, true);
    assert!(app.snapshot.is_none() && app.next_check.is_none());
    focus(true);
    app.check_repository(&ctx, true);
    assert!(app.snapshot.is_some());
    wait(&mut app);
    app.select_history_commit(&ctx, app.selected.unwrap());
    assert!(!app.show_working_tree);
    Ok(())
}

#[test]
fn refresh_tracks_refs_by_name_not_tip_or_position() {
    let refs = [
        Ref {
            name: "Current checkout (new)".into(),
            target: "new-tip".into(),
        },
        Ref {
            name: "Branch: a".into(),
            target: "a-tip".into(),
        },
        Ref {
            name: "Branch: b".into(),
            target: "moved-tip".into(),
        },
    ];
    assert_eq!(refreshed_ref(&refs, Some("Branch: b")), 2);
    assert_eq!(refreshed_ref(&refs, Some("Branch: deleted")), 0);
    assert_eq!(refreshed_ref(&refs, None), 0);
}
