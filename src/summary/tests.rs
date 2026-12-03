use super::*;
use std::{fs, os::unix::fs::PermissionsExt};

const PATCH: &str = "diff --git a/file b/file\n--- a/file\n+++ b/file\n@@ -1 +1 @@\n-old\n+new\n";
const PAID: &str = r#"{"loggedIn":true,"authMethod":"claude.ai","apiProvider":"firstParty","subscriptionType":"max"}"#;

#[test]
fn requires_a_bounded_single_file_text_patch() {
    assert!(validate_patch(PATCH).is_ok());
    for invalid in [
        String::new(),
        PATCH.repeat(2),
        format!("{PATCH}{}", "x".repeat(MAX_PATCH)),
        "diff --git a/file b/file\nBinary files a/file and b/file differ\n".into(),
    ] {
        assert!(validate_patch(&invalid).is_err());
    }
    assert!(validate_patch(&format!("{PATCH}+Binary files x and y differ\n")).is_ok());
}

#[test]
fn requires_subscription_auth() {
    assert!(subscription_login(PAID));
    for status in [
        PAID.replace("true", "false"),
        PAID.replace("claude.ai", "api_key"),
        PAID.replace("firstParty", "bedrock"),
        PAID.replace("max", "free"),
        "not json".into(),
    ] {
        assert!(!subscription_login(&status));
    }
}

fn fake_claude(dir: &Path, auth: &str, print: &str) -> PathBuf {
    let path = dir.join("claude");
    fs::write(
        &path,
        format!(
            "#!/bin/sh\nset -eu\ntest \"$PWD\" != \"$HOME\"\ntest ! -e .git\ntest \"${{ANTHROPIC_API_KEY-unset}}\" = unset\ntest \"$1 $2\" = '--safe-mode --restricted'\nshift 2\nif [ \"$*\" = 'auth status --json' ]; then\n  printf '%s\\n' '{auth}'\n  exit\nfi\n{print}\n"
        ),
    )
    .unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    path
}

#[test]
fn sends_exact_patch_only_on_stdin_with_tools_disabled() {
    let home = tempfile::tempdir().unwrap();
    let path = fake_claude(
        home.path(),
        PAID,
        r#"test "$1 $2 $3 $4 $5" = '--print --output-format text --no-session-persistence --tools'
           test -z "$6"
           test "$7" = '--strict-mcp-config'
           test "${12}" = '--system-prompt'
           test "$#" -eq 13
           exec /bin/cat"#,
    );
    assert_eq!(run_claude(&path, home.path(), PATCH).unwrap(), PATCH.trim());
}

#[test]
fn rejected_auth_does_not_launch_print() {
    let home = tempfile::tempdir().unwrap();
    let marker = home.path().join("called");
    let path = fake_claude(home.path(), "{}", r#"touch "$HOME/called""#);
    let error = run_claude(&path, home.path(), PATCH).unwrap_err();
    assert!(error.to_string().contains("Nothing was sent"));
    assert!(!marker.exists());
}

#[test]
fn limits_cli_output_and_runtime() {
    let overflow = run(
        Command::new("/usr/bin/yes").arg("test"),
        Stdio::null(),
        Duration::from_secs(3),
    )
    .unwrap_err();
    assert!(overflow.to_string().contains("too large"));
    let timeout = run(
        Command::new("/bin/sleep").arg("30"),
        Stdio::null(),
        Duration::from_millis(60),
    )
    .unwrap_err();
    assert!(timeout.to_string().contains("timed out"));
}
