//! Runs `motif registry` as a user would.

use std::process::{Command, Output};

fn motif(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_motif"))
        .args(args)
        .env_clear()
        .output()
        .expect("motif runs")
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).expect("UTF-8 stdout")
}

#[test]
fn lists_the_registry() {
    let all = motif(&["registry"]);
    assert!(all.status.success());
    assert_eq!(all.stderr, b"");
    let lines = stdout(&all).lines().count();
    assert!(lines >= 50, "{lines} entries");

    let rose = motif(&["registry", "ROSE PINE"]);
    assert_eq!(
        stdout(&rose),
        "\
Rosé Pine       dark   nvim zed gtk obsidian
Rosé Pine Moon  dark   nvim zed gtk obsidian
Rosé Pine Dawn  light  nvim zed gtk obsidian
"
    );

    let none = motif(&["registry", "no such theme"]);
    assert!(none.status.success());
    assert_eq!(none.stdout, b"");
}

#[test]
fn prints_json_for_scripts() {
    let output = motif(&["registry", "--json", "gruvbox-dark-hard"]);
    assert!(output.status.success());
    let list: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
    let entries = list.as_array().expect("a list");
    assert_eq!(entries.len(), 1);
    let hard = &entries[0];
    assert_eq!(hard["name"], "Gruvbox Dark Hard");
    assert_eq!(hard["ports"]["zed"]["install"]["from"], "builtin");
    assert_eq!(
        hard["ports"]["jetbrains"]["upstream"]["file"],
        "src/main/resources/gruvbox_dark_hard.xml"
    );
    let commit = hard["ports"]["nvim"]["upstream"]["commit"]
        .as_str()
        .expect("a commit");
    assert_eq!(commit.len(), 40);
}

#[test]
fn rejects_bad_usage() {
    assert_eq!(motif(&["registry", "a", "b"]).status.code(), Some(2));
    assert_eq!(motif(&["registry", "--frobnicate"]).status.code(), Some(2));
}
