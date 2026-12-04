//! `motif registry`: lists the themes motif knows the ports of.

use std::fmt::Write as _;
use std::io::{self, Write};

use motif_core::registry::{Family, Registry, Variant};

/// List the themes whose own ports motif knows.
///
/// Prints each theme's name, mode and the programs it has a port for. When
/// `motif import` recognizes one of these themes, from any format, the
/// palette names its ports in place of the themes motif generates. --json
/// prints everything: the match rules, and for each port its name, the
/// upstream file and commit it was checked at, and what provides it.
#[derive(Debug, clap::Args)]
#[command(after_help = "\
Examples:
  motif registry
  motif registry gruvbox
  motif registry --json 'Rose Pine' | jq '.[].ports.nvim'")]
pub(crate) struct Args {
    /// List only themes whose name, family or match rules contain QUERY,
    /// ignoring case.
    #[arg(value_name = "QUERY")]
    query: Option<String>,

    /// Print a JSON list with every detail of each theme.
    #[arg(long)]
    json: bool,
}

/// The error returned when the registry cannot be listed.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ListError {
    #[error("cannot write to standard output")]
    Stdout(#[source] io::Error),
}

/// Runs `motif registry`.
pub(crate) fn run(args: &Args) -> Result<(), ListError> {
    let registry = Registry::builtin();
    let variants = match &args.query {
        Some(query) => registry.search(query),
        None => registry.variants().collect(),
    };
    let text = if args.json {
        json(&variants)
    } else {
        table(&variants)
    };
    let mut stdout = io::stdout().lock();
    match stdout
        .write_all(text.as_bytes())
        .and_then(|()| stdout.flush())
    {
        Err(err) if err.kind() != io::ErrorKind::BrokenPipe => Err(ListError::Stdout(err)),
        _ => Ok(()),
    }
}

/// Returns the variants as three aligned columns: name, mode and ports.
fn table(variants: &[(&Family, &Variant)]) -> String {
    let width = variants
        .iter()
        .map(|(_, v)| v.name.chars().count())
        .max()
        .unwrap_or(0);
    let mut out = String::new();
    for (_, variant) in variants {
        let pad = width - variant.name.chars().count();
        out.push_str(&variant.name);
        out.extend(std::iter::repeat_n(' ', pad + 2));
        let _ = write!(out, "{:<5}  ", variant.mode.as_str());
        let kinds: Vec<&str> = variant.ports.iter().map(|p| p.kind.as_str()).collect();
        out.push_str(&kinds.join(" "));
        out.push('\n');
    }
    out
}

/// Returns the variants as a JSON list, each with its family and its ports
/// keyed by kind.
fn json(variants: &[(&Family, &Variant)]) -> String {
    let list: Vec<serde_json::Value> = variants
        .iter()
        .map(|(family, variant)| {
            let ports: serde_json::Map<String, serde_json::Value> = variant
                .ports
                .iter()
                .map(|port| {
                    let mut value = serde_json::to_value(port).unwrap_or_default();
                    if let Some(object) = value.as_object_mut() {
                        object.remove("kind");
                    }
                    (port.kind.as_str().to_owned(), value)
                })
                .collect();
            serde_json::json!({
                "family": family.name,
                "name": variant.name,
                "mode": variant.mode.as_str(),
                "match": variant.rules,
                "ports": ports,
            })
        })
        .collect();
    let mut out = serde_json::to_string_pretty(&list).unwrap_or_default();
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aligns_the_table() {
        let registry = Registry::builtin();
        let variants = registry.search("ayu");
        assert_eq!(
            table(&variants),
            "\
Ayu Dark    dark   nvim zed
Ayu Mirage  dark   nvim zed obsidian
Ayu Light   light  nvim zed obsidian
"
        );
        assert_eq!(table(&[]), "");
    }

    #[test]
    fn lists_every_detail_as_json() {
        let registry = Registry::builtin();
        let parsed: serde_json::Value =
            serde_json::from_str(&json(&registry.search("Catppuccin Mocha"))).unwrap();
        let mocha = &parsed[0];
        assert_eq!(mocha["family"], "Catppuccin");
        assert_eq!(mocha["mode"], "dark");
        assert_eq!(mocha["match"]["schemes"][0], "catppuccin-mocha");
        assert_eq!(mocha["ports"]["nvim"]["name"], "catppuccin-mocha");
        assert_eq!(
            mocha["ports"]["nvim"]["upstream"]["repo"],
            "catppuccin/nvim"
        );
        assert_eq!(mocha["ports"]["nvim"]["install"]["from"], "neovim_plugin");
        assert_eq!(
            mocha["ports"]["gtk"]["install"]["name"],
            "catppuccin-gtk-theme-mocha"
        );
        assert_eq!(mocha["ports"]["obsidian"]["classes"][0], "ctp-mocha");
        assert!(mocha["ports"]["nvim"].get("kind").is_none());
    }
}
