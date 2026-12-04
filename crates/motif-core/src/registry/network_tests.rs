//! Checks every port in the embedded registry against its upstream source.
//!
//! Runs only when `MOTIF_REGISTRY_NETWORK` is set. For each port it
//! downloads the pinned file and checks that the name is there: the file
//! exists (a Neovim colorscheme), it lists a Zed theme of that name and mode,
//! it contains the expected text, or for an Obsidian theme, the community
//! theme list names it with its repository and mode and its CSS has the
//! classes. Then it checks that what provides each port exists: the Zed
//! extension in Zed's extension index, the JetBrains plugin in the
//! Marketplace and the packages in the AUR. Requests are made one at a
//! time, and each file is downloaded once.

use std::collections::{BTreeSet, HashMap};
use std::fmt::Write as _;
use std::time::Duration;

use serde_json::Value;

use super::{Install, Port, PortKind, Registry, Variant};
use crate::http;

/// Obsidian's list of community themes, at a pinned commit.
const OBSIDIAN_THEMES: &str = "https://raw.githubusercontent.com/obsidianmd/obsidian-releases/22ad70cb46e3772999cbc6a8dbd11c1c03e1ff2a/community-css-themes.json";

/// Zed's extension index and its submodules, at a pinned commit.
const ZED_EXTENSIONS: &str = "https://raw.githubusercontent.com/zed-industries/extensions/4bb96184380da86d03147829ac274043c250b41c";

/// The largest file downloaded.
const LIMIT: u64 = 16 * 1024 * 1024;

/// Downloads files once each, retrying failures that may be the network's.
#[derive(Default)]
struct Files(HashMap<String, Result<String, String>>);

impl Files {
    fn get(&mut self, url: &str) -> Result<&str, String> {
        let entry = self
            .0
            .entry(url.to_owned())
            .or_insert_with(|| download(url));
        entry.as_deref().map_err(Clone::clone)
    }
}

fn download(url: &str) -> Result<String, String> {
    let mut last = String::new();
    for attempt in 0..3 {
        if attempt > 0 {
            std::thread::sleep(Duration::from_secs(5));
        }
        match http::get(url, LIMIT) {
            Ok(bytes) => {
                return String::from_utf8(bytes).map_err(|_| format!("{url} is not UTF-8"));
            }
            Err(err) => {
                last = format!("{url}: {err}");
                // A missing file is an answer, not a failure to retry.
                if last.contains("404") {
                    break;
                }
            }
        }
    }
    Err(last)
}

#[test]
fn every_port_exists_upstream() {
    if std::env::var_os("MOTIF_REGISTRY_NETWORK").is_none() {
        return;
    }
    let registry = Registry::builtin();
    let mut files = Files::default();
    let mut failures = Vec::new();
    let mut ports = 0;
    for (family, variant) in registry.variants() {
        for port in &variant.ports {
            ports += 1;
            if let Err(message) = check_port(&mut files, variant, port) {
                failures.push(format!(
                    "{}: {} {}: {message}",
                    family.file, variant.name, port.kind
                ));
            }
        }
    }
    let installs: BTreeSet<&Install> = registry
        .variants()
        .flat_map(|(_, v)| v.ports.iter().map(|p| &p.install))
        .collect();
    failures.extend(check_installs(&mut files, registry, &installs));

    eprintln!(
        "checked {ports} ports and {} sources of them in {} downloads",
        installs.len(),
        files.0.len()
    );
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

fn check_port(files: &mut Files, variant: &Variant, port: &Port) -> Result<(), String> {
    let upstream = &port.upstream;
    let text = files.get(&upstream.url())?.to_owned();
    for expected in &upstream.expect {
        if !text.contains(expected.as_str()) {
            return Err(format!("{} does not contain {expected:?}", upstream.file));
        }
    }
    match port.kind {
        PortKind::Zed => check_zed(&text, variant, port),
        PortKind::Obsidian => check_obsidian(files, &text, variant, port),
        _ => Ok(()),
    }
}

fn check_zed(text: &str, variant: &Variant, port: &Port) -> Result<(), String> {
    let json: Value = serde_json::from_str(text).map_err(|err| err.to_string())?;
    let themes = json["themes"].as_array().ok_or("has no themes")?;
    let theme = themes
        .iter()
        .find(|t| t["name"] == port.name.as_str())
        .ok_or_else(|| format!("{} has no theme {:?}", port.upstream.file, port.name))?;
    if theme["appearance"] != variant.mode.as_str() {
        return Err(format!("{:?} is not a {} theme", port.name, variant.mode));
    }
    Ok(())
}

fn check_obsidian(
    files: &mut Files,
    css: &str,
    variant: &Variant,
    port: &Port,
) -> Result<(), String> {
    for class in &port.classes {
        if !css.contains(&format!(".{class}")) {
            return Err(format!("{} has no class {class}", port.upstream.file));
        }
    }
    let list: Value =
        serde_json::from_str(files.get(OBSIDIAN_THEMES)?).map_err(|e| e.to_string())?;
    let entry = list
        .as_array()
        .and_then(|themes| themes.iter().find(|t| t["name"] == port.name.as_str()))
        .ok_or_else(|| format!("Obsidian lists no community theme {:?}", port.name))?;
    let repo = entry["repo"].as_str().unwrap_or_default();
    if !repo.eq_ignore_ascii_case(&port.upstream.repo) {
        return Err(format!("Obsidian's {:?} comes from {repo}", port.name));
    }
    let has_mode = entry["modes"]
        .as_array()
        .is_some_and(|modes| modes.iter().any(|m| m == variant.mode.as_str()));
    if !has_mode {
        return Err(format!(
            "Obsidian's {:?} has no {} mode",
            port.name, variant.mode
        ));
    }
    Ok(())
}

fn check_installs(
    files: &mut Files,
    registry: &Registry,
    installs: &BTreeSet<&Install>,
) -> Vec<String> {
    let mut failures = Vec::new();
    let mut aur = Vec::new();
    for install in installs {
        let result = match install {
            Install::ZedExtension(id) => check_zed_extension(files, registry, id),
            Install::JetbrainsPlugin(id) => {
                let url = format!("https://plugins.jetbrains.com/plugins/list?pluginId={id}");
                files.get(&url).and_then(|xml| {
                    if xml.contains(&format!("<id>{id}</id>")) {
                        Ok(())
                    } else {
                        Err("is not in the JetBrains Marketplace".to_owned())
                    }
                })
            }
            Install::Aur(name) => {
                aur.push(name.as_str());
                Ok(())
            }
            Install::Pacman(name) => {
                let url = format!("https://archlinux.org/packages/search/json/?name={name}");
                files.get(&url).and_then(|json| {
                    if json.contains(&format!("\"pkgname\": \"{name}\"")) {
                        Ok(())
                    } else {
                        Err("is not an Arch Linux package".to_owned())
                    }
                })
            }
            // A build is shown to exist by the port's expected text.
            Install::Builtin
            | Install::NeovimPlugin(_)
            | Install::ObsidianTheme(_)
            | Install::Build(_) => Ok(()),
        };
        if let Err(message) = result {
            failures.push(format!("{install}: {message}"));
        }
    }
    if !aur.is_empty() {
        let mut url = "https://aur.archlinux.org/rpc/v5/info?".to_owned();
        for name in &aur {
            let _ = write!(url, "arg[]={name}&");
        }
        match files.get(&url).map(serde_json::from_str::<Value>) {
            Ok(Ok(json)) => {
                let found: Vec<&str> = json["results"]
                    .as_array()
                    .map(|r| r.iter().filter_map(|p| p["Name"].as_str()).collect())
                    .unwrap_or_default();
                for name in aur.iter().filter(|n| !found.contains(n)) {
                    failures.push(format!("the AUR package {name} does not exist"));
                }
            }
            Ok(Err(err)) => failures.push(format!("the AUR answered with invalid JSON: {err}")),
            Err(err) => failures.push(err),
        }
    }
    // A built-in Zed theme must come from Zed itself.
    for (_, variant) in registry.variants() {
        for port in &variant.ports {
            if port.install == Install::Builtin && port.upstream.repo != "zed-industries/zed" {
                failures.push(format!(
                    "{}: {} is built in, but not from Zed",
                    variant.name, port.name
                ));
            }
        }
    }
    failures
}

/// Checks that Zed's extension index has `id` and that its submodule is a
/// repository a port of that extension names.
fn check_zed_extension(files: &mut Files, registry: &Registry, id: &str) -> Result<(), String> {
    let index = files
        .get(&format!("{ZED_EXTENSIONS}/extensions.toml"))?
        .to_owned();
    let header = format!("[{id}]");
    let section = index
        .split_once(&format!("\n{header}\n"))
        .map(|(_, rest)| rest)
        .ok_or("is not in Zed's extension index")?;
    let submodule = section
        .lines()
        .find_map(|line| line.strip_prefix("submodule = "))
        .map(|s| s.trim_matches('"').to_owned())
        .ok_or("has no submodule in Zed's index")?;
    let modules = files.get(&format!("{ZED_EXTENSIONS}/.gitmodules"))?;
    let url = modules
        .split("[submodule ")
        .find(|block| block.contains(&format!("path = {submodule}\n")))
        .and_then(|block| block.lines().find_map(|l| l.trim().strip_prefix("url = ")))
        .ok_or("has no URL in Zed's .gitmodules")?
        .to_lowercase();
    let repos: BTreeSet<String> = registry
        .variants()
        .flat_map(|(_, v)| v.ports.iter())
        .filter(|p| p.install == Install::ZedExtension(id.to_owned()))
        .map(|p| p.upstream.repo.to_lowercase())
        .collect();
    if repos.iter().all(|repo| url.contains(repo.as_str())) {
        Ok(())
    } else {
        let repos: Vec<String> = repos.into_iter().collect();
        Err(format!("is built from {url}, not {}", repos.join(", ")))
    }
}
