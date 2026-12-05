//! Running git with every feature that could run code or reach elsewhere
//! turned off.
//!
//! motif clones into a bare repository, so git never checks out a working
//! tree: no checkout hooks, attribute filters, symbolic links or submodules
//! come into play. The files are then read out of the object store one blob
//! at a time and written by motif itself, after their paths are checked.

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use super::tree;
use super::{FetchError, Limits, Remote, SkipReason, Skipped};

/// Configuration passed to every git command with `-c`.
///
/// Only `https` is allowed as a transport, hooks point at `/dev/null`, and
/// objects are checked as they arrive so that git refuses trees with paths
/// such as `..` or `.git`. A redirect is followed only on the first request,
/// as git does by default, and only to `https`.
const CONFIG: &[&str] = &[
    "protocol.allow=never",
    "protocol.https.allow=always",
    "core.hooksPath=/dev/null",
    "core.symlinks=false",
    "core.fsmonitor=false",
    "core.askPass=",
    "credential.helper=",
    "submodule.recurse=false",
    "transfer.fsckObjects=true",
    "http.followRedirects=initial",
    "http.lowSpeedLimit=1000",
    "http.lowSpeedTime=30",
];

/// Variables passed through from motif's environment: a proxy and a
/// certificate store are the user's choice. Everything else is cleared.
const PASS_THROUGH: &[&str] = &[
    "PATH",
    "https_proxy",
    "HTTPS_PROXY",
    "no_proxy",
    "NO_PROXY",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
];

/// How often a running command is checked against its limits.
const POLL: Duration = Duration::from_millis(50);

/// How often the size of a clone is measured.
const MEASURE: Duration = Duration::from_millis(250);

/// The most of git's error output kept for a message, in bytes.
const MAX_STDERR: u64 = 16 * 1024;

/// One entry of a commit's tree, as `git ls-tree` lists it.
#[derive(Debug)]
struct Entry {
    mode: String,
    oid: String,
    path: String,
}

/// git, run against one bare repository in a fetch's work folder.
#[derive(Debug)]
pub(super) struct Git<'a> {
    work: &'a Path,
    repo: PathBuf,
    allow_file: bool,
    limits: &'a Limits,
}

impl<'a> Git<'a> {
    /// Prepares to fetch into the work folder `work`, which must be empty.
    pub(super) fn new(work: &'a Path, remote: &Remote, limits: &'a Limits) -> Self {
        Self {
            work,
            repo: work.join("git"),
            allow_file: remote.is_local(),
            limits,
        }
    }

    /// Returns a git command that works on the clone.
    fn command(&self) -> Command {
        let mut cmd = self.bare_command();
        cmd.arg("--git-dir").arg(&self.repo);
        cmd
    }

    /// Returns a git command with motif's configuration and a clean
    /// environment whose home folder is empty.
    fn bare_command(&self) -> Command {
        let mut cmd = Command::new("git");
        cmd.env_clear();
        for name in PASS_THROUGH {
            if let Some(value) = std::env::var_os(name) {
                cmd.env(name, value);
            }
        }
        cmd.env("HOME", self.work.join("home"))
            .env("LC_ALL", "C")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_LFS_SKIP_SMUDGE", "1")
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_PROTOCOL_FROM_USER", "0");
        for setting in CONFIG {
            cmd.arg("-c").arg(setting);
        }
        if self.allow_file {
            cmd.args([
                "-c",
                "protocol.file.allow=always",
                "-c",
                "uploadpack.allowFilter=true",
            ]);
        }
        cmd
    }

    /// Makes a shallow, bare clone of the default branch, leaving out blobs
    /// larger than the file limit where the server supports it.
    pub(super) fn clone(&self, remote: &Remote) -> Result<(), FetchError> {
        let template = self.work.join("template");
        for dir in [template.as_path(), &self.work.join("home")] {
            fs::create_dir(dir).map_err(|source| FetchError::Io {
                path: dir.to_owned(),
                source,
            })?;
        }
        let mut template_arg = OsString::from("--template=");
        template_arg.push(&template);
        let mut cmd = self.bare_command();
        cmd.args([
            "clone",
            "--bare",
            "--quiet",
            "--depth=1",
            "--single-branch",
            "--no-tags",
            "--no-recurse-submodules",
        ])
        .arg(format!(
            "--filter=blob:limit={}",
            self.limits.max_file_bytes
        ))
        .arg(template_arg)
        .arg("--")
        .arg(remote.as_str())
        .arg(&self.repo);
        let errors = self.work.join("clone.log");
        let watch = Watch {
            timeout: self.limits.timeout,
            size: Some((&self.repo, self.limits.max_repo_bytes)),
        };
        let status = run(cmd, None, &errors, &watch, |_| ())?.0;
        if !status.success() {
            return Err(FetchError::Git {
                step: "clone",
                message: last_line(&errors),
            });
        }
        // A clone can finish between two measurements.
        if folder_size(&self.repo) > self.limits.max_repo_bytes {
            return Err(FetchError::RepoTooLarge {
                limit: self.limits.max_repo_bytes,
            });
        }
        Ok(())
    }

    /// Asks the host which commit the default branch of `remote` points at,
    /// without cloning anything.
    pub(super) fn remote_head(&self, remote: &Remote) -> Result<String, FetchError> {
        let home = self.work.join("home");
        fs::create_dir(&home).map_err(|source| FetchError::Io { path: home, source })?;
        let mut cmd = self.bare_command();
        cmd.args(["ls-remote", "--quiet", "--", remote.as_str(), "HEAD"]);
        let out = self.output(cmd, "ls-remote", None)?;
        let unexpected = || FetchError::Unexpected { step: "ls-remote" };
        let text = String::from_utf8(out).map_err(|_| unexpected())?;
        let mut lines = text.lines();
        match (lines.next().and_then(|l| l.split_once('\t')), lines.next()) {
            (Some((oid, "HEAD")), None) if is_oid(oid) => Ok(oid.to_owned()),
            _ => Err(unexpected()),
        }
    }

    /// Returns the commit the clone points at.
    pub(super) fn head(&self) -> Result<String, FetchError> {
        let mut cmd = self.command();
        cmd.args(["rev-parse", "--verify", "--quiet", "HEAD^{commit}"]);
        let out = self.output(cmd, "rev-parse", None)?;
        let commit = String::from_utf8(out)
            .ok()
            .map(|s| s.trim_end().to_owned())
            .filter(|s| is_oid(s))
            .ok_or(FetchError::Unexpected { step: "rev-parse" })?;
        Ok(commit)
    }

    /// Writes every regular file of the commit into `dest`, which must not
    /// exist, and returns what was left out.
    pub(super) fn extract(&self, commit: &str, dest: &Path) -> Result<Vec<Skipped>, FetchError> {
        let entries = self.list(commit)?;
        let mut skipped = Vec::new();
        let mut blobs = Vec::new();
        for entry in entries {
            match entry.mode.as_str() {
                "100644" | "100755" => blobs.push(entry),
                "120000" => skipped.push(Skipped {
                    path: entry.path,
                    reason: SkipReason::Symlink,
                }),
                "160000" => skipped.push(Skipped {
                    path: entry.path,
                    reason: SkipReason::Submodule,
                }),
                _ => return Err(FetchError::Unexpected { step: "ls-tree" }),
            }
        }

        let sizes = self.sizes(&blobs)?;
        let mut total = 0_u64;
        let mut wanted = Vec::new();
        for (entry, size) in blobs.into_iter().zip(sizes) {
            match size {
                Some(size) if size <= self.limits.max_file_bytes => {
                    total += size;
                    if total > self.limits.max_total_bytes {
                        return Err(FetchError::TooLarge {
                            limit: self.limits.max_total_bytes,
                        });
                    }
                    wanted.push((entry, size));
                }
                // Blobs over the filter's limit were never downloaded.
                _ => skipped.push(Skipped {
                    path: entry.path,
                    reason: SkipReason::TooLarge,
                }),
            }
        }

        fs::create_dir(dest).map_err(|source| FetchError::Io {
            path: dest.to_owned(),
            source,
        })?;
        self.write_blobs(&wanted, dest)?;
        Ok(skipped)
    }

    /// Lists the commit's tree, checking each path and the number of
    /// entries.
    fn list(&self, commit: &str) -> Result<Vec<Entry>, FetchError> {
        let mut cmd = self.command();
        cmd.args(["ls-tree", "-r", "-z", "--full-tree", commit]);
        let out = self.output(cmd, "ls-tree", None)?;
        let mut entries = Vec::new();
        for record in out.split(|&b| b == 0).filter(|r| !r.is_empty()) {
            if entries.len() == self.limits.max_files {
                return Err(FetchError::TooManyFiles {
                    limit: self.limits.max_files,
                });
            }
            let unexpected = || FetchError::Unexpected { step: "ls-tree" };
            let tab = record
                .iter()
                .position(|&b| b == b'\t')
                .ok_or_else(unexpected)?;
            let (meta, path) = (&record[..tab], &record[tab + 1..]);
            let meta = std::str::from_utf8(meta).map_err(|_| unexpected())?;
            let mut fields = meta.split(' ');
            let (Some(mode), Some(_kind), Some(oid), None) =
                (fields.next(), fields.next(), fields.next(), fields.next())
            else {
                return Err(unexpected());
            };
            if !is_oid(oid) {
                return Err(unexpected());
            }
            let path =
                tree::check_path(path, self.limits).map_err(|kind| FetchError::UnsafePath {
                    path: String::from_utf8_lossy(path).into_owned(),
                    kind,
                })?;
            entries.push(Entry {
                mode: mode.to_owned(),
                oid: oid.to_owned(),
                path: path.to_owned(),
            });
        }
        Ok(entries)
    }

    /// Returns each blob's size, or `None` for a blob the partial clone
    /// left out.
    fn sizes(&self, blobs: &[Entry]) -> Result<Vec<Option<u64>>, FetchError> {
        let mut cmd = self.command();
        cmd.args([
            "cat-file",
            "--batch-check=%(objectname) %(objecttype) %(objectsize)",
        ]);
        let input = oid_lines(blobs.iter().map(|e| e.oid.as_str()));
        let out = self.output(cmd, "cat-file", Some(input))?;
        let unexpected = || FetchError::Unexpected { step: "cat-file" };
        let text = String::from_utf8(out).map_err(|_| unexpected())?;
        let lines: Vec<&str> = text.lines().collect();
        if lines.len() != blobs.len() {
            return Err(unexpected());
        }
        lines
            .iter()
            .zip(blobs)
            .map(|(line, entry)| {
                let mut fields = line.split(' ');
                match (fields.next(), fields.next(), fields.next()) {
                    (Some(oid), Some("missing"), None) if oid == entry.oid => Ok(None),
                    (Some(oid), Some("blob"), Some(size)) if oid == entry.oid => {
                        size.parse().map(Some).map_err(|_| unexpected())
                    }
                    _ => Err(unexpected()),
                }
            })
            .collect()
    }

    /// Streams the blobs out of the repository into files under `dest`.
    fn write_blobs(&self, blobs: &[(Entry, u64)], dest: &Path) -> Result<(), FetchError> {
        let mut cmd = self.command();
        cmd.args(["cat-file", "--batch"]);
        let input = oid_lines(blobs.iter().map(|(e, _)| e.oid.as_str()));
        let errors = self.work.join("cat-file.log");
        let watch = Watch {
            timeout: self.limits.timeout,
            size: None,
        };
        let (status, written) = run(cmd, Some(input), &errors, &watch, |stdout| {
            let mut reader = BufReader::new(stdout);
            for (entry, size) in blobs {
                copy_blob(&mut reader, entry, *size, dest)?;
            }
            Ok::<(), FetchError>(())
        })?;
        written?;
        if !status.success() {
            return Err(FetchError::Git {
                step: "cat-file",
                message: last_line(&errors),
            });
        }
        Ok(())
    }

    /// Runs a local command and returns its output, which is one line or
    /// record per tree entry and so is bounded by the file limit.
    fn output(
        &self,
        cmd: Command,
        step: &'static str,
        input: Option<Vec<u8>>,
    ) -> Result<Vec<u8>, FetchError> {
        let errors = self.work.join(format!("{step}.log"));
        let watch = Watch {
            timeout: self.limits.timeout,
            size: None,
        };
        let limit = (self.limits.max_files as u64 + 1) * (self.limits.max_path_len as u64 + 160);
        let (status, out) = run(cmd, input, &errors, &watch, |stdout| {
            let mut out = Vec::new();
            stdout.take(limit + 1).read_to_end(&mut out)?;
            Ok(out)
        })?;
        let out = out.map_err(|source| FetchError::Io {
            path: self.repo.clone(),
            source,
        })?;
        if out.len() as u64 > limit {
            return Err(FetchError::TooManyFiles {
                limit: self.limits.max_files,
            });
        }
        if !status.success() {
            return Err(FetchError::Git {
                step,
                message: last_line(&errors),
            });
        }
        Ok(out)
    }
}

/// Reads one blob of `cat-file --batch` output and writes it to its path
/// under `dest`.
fn copy_blob(
    reader: &mut BufReader<ChildStdout>,
    entry: &Entry,
    size: u64,
    dest: &Path,
) -> Result<(), FetchError> {
    let unexpected = || FetchError::Unexpected { step: "cat-file" };
    let io_error = |path: &Path| {
        let path = path.to_owned();
        move |source| FetchError::Io { path, source }
    };
    let mut header = String::new();
    (&mut *reader)
        .take(256)
        .read_line(&mut header)
        .map_err(|_| unexpected())?;
    if header != format!("{} blob {size}\n", entry.oid) {
        return Err(unexpected());
    }

    let path = dest.join(&entry.path);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(io_error(parent))?;
    }
    // The paths were checked and every folder above was made here, so the
    // file is created new, without the executable bit, and never through a
    // link.
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o644)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&path)
        .map_err(io_error(&path))?;
    let copied = io::copy(&mut (&mut *reader).take(size), &mut file).map_err(io_error(&path))?;
    if copied != size {
        return Err(unexpected());
    }
    let mut newline = [0_u8];
    reader.read_exact(&mut newline).map_err(|_| unexpected())?;
    if newline != *b"\n" {
        return Err(unexpected());
    }
    Ok(())
}

/// Limits on a running command.
#[derive(Debug)]
struct Watch<'a> {
    timeout: Duration,
    /// A folder whose size is capped, and the cap.
    size: Option<(&'a Path, u64)>,
}

/// Runs `cmd`, feeding it `input`, sending its errors to the file `errors`
/// and handing its output to `read` on another thread. The command is
/// killed when it runs past the watch's timeout or its folder grows past
/// the cap.
fn run<T: Send>(
    mut cmd: Command,
    input: Option<Vec<u8>>,
    errors: &Path,
    watch: &Watch<'_>,
    read: impl FnOnce(ChildStdout) -> T + Send,
) -> Result<(ExitStatus, T), FetchError> {
    let io_error = |source| FetchError::Io {
        path: errors.to_owned(),
        source,
    };
    // A file, not a pipe: a helper git starts may outlive a killed git and
    // keep a pipe open, which would block a reader.
    let stderr = File::create(errors).map_err(io_error)?;
    cmd.stdin(if input.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    })
    .stdout(Stdio::piped())
    .stderr(stderr);
    let mut child = cmd.spawn().map_err(|source| {
        if source.kind() == io::ErrorKind::NotFound {
            FetchError::NoGit
        } else {
            FetchError::Io {
                path: PathBuf::from("git"),
                source,
            }
        }
    })?;
    let stdin = child.stdin.take();
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(FetchError::Unexpected { step: "spawn" });
    };

    thread::scope(|scope| {
        let writer = scope.spawn(move || {
            if let (Some(mut stdin), Some(input)) = (stdin, input) {
                // A command that stops reading early closes the pipe; its
                // exit status reports why.
                let _ = stdin.write_all(&input);
            }
        });
        let reader = scope.spawn(move || read(stdout));
        let status = supervise(&mut child, watch);
        let _ = writer.join();
        let output = reader.join();
        let status = status?;
        match output {
            Ok(output) => Ok((status, output)),
            Err(panic) => std::panic::resume_unwind(panic),
        }
    })
}

/// Waits for `child`, killing it if it breaks the watch's limits.
fn supervise(child: &mut Child, watch: &Watch<'_>) -> Result<ExitStatus, FetchError> {
    let start = Instant::now();
    let mut measured = start;
    let wait_error = |source| FetchError::Io {
        path: PathBuf::from("git"),
        source,
    };
    loop {
        if let Some(status) = child.try_wait().map_err(wait_error)? {
            return Ok(status);
        }
        let breach = if start.elapsed() > watch.timeout {
            Some(FetchError::Timeout {
                seconds: watch.timeout.as_secs(),
            })
        } else if let Some((dir, cap)) = watch.size
            && measured.elapsed() >= MEASURE
        {
            measured = Instant::now();
            (folder_size(dir) > cap).then_some(FetchError::RepoTooLarge { limit: cap })
        } else {
            None
        };
        if let Some(err) = breach {
            let _ = child.kill();
            let _ = child.wait();
            return Err(err);
        }
        thread::sleep(POLL);
    }
}

/// Returns the total size of the files under `dir`, without following
/// symbolic links. Entries that vanish while it counts are skipped.
fn folder_size(dir: &Path) -> u64 {
    let mut total = 0;
    let mut pending = vec![dir.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(metadata) = fs::symlink_metadata(entry.path()) else {
                continue;
            };
            if metadata.is_dir() {
                pending.push(entry.path());
            } else {
                total += metadata.len();
            }
        }
    }
    total
}

/// Returns the last line git wrote to the error file, with control
/// characters replaced so that it prints safely.
fn last_line(errors: &Path) -> String {
    let mut text = Vec::new();
    if let Ok(file) = File::open(errors) {
        let len = file.metadata().map_or(0, |m| m.len());
        let mut reader = BufReader::new(file);
        // Only the end of a long error file matters.
        if len > MAX_STDERR {
            let _ = io::copy(&mut (&mut reader).take(len - MAX_STDERR), &mut io::sink());
        }
        let _ = reader.take(MAX_STDERR).read_to_end(&mut text);
    }
    let text = String::from_utf8_lossy(&text);
    let line = text
        .lines()
        .map(str::trim)
        .rfind(|l| !l.is_empty())
        .unwrap_or("git gave no reason");
    line.chars()
        .map(|c| if c.is_control() { '?' } else { c })
        .collect()
}

/// Returns object names, one per line, as `cat-file --batch` reads them.
fn oid_lines<'a>(oids: impl Iterator<Item = &'a str>) -> Vec<u8> {
    let mut input = Vec::new();
    for oid in oids {
        input.extend_from_slice(oid.as_bytes());
        input.push(b'\n');
    }
    input
}

/// Reports whether `s` is a SHA-1 or SHA-256 object name.
fn is_oid(s: &str) -> bool {
    matches!(s.len(), 40 | 64) && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}
