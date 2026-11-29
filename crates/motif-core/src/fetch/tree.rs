//! Checks on the paths and files of a fetched repository.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::Limits;

/// Why a repository path is not one motif writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum PathError {
    /// The path is not UTF-8.
    #[error("is not UTF-8")]
    NotUtf8,
    /// The path is longer than the limit.
    #[error("is too long")]
    TooLong,
    /// The path has more folders than the limit.
    #[error("is nested too deeply")]
    TooDeep,
    /// The path is empty, absolute, or has an empty, `.` or `..` component.
    #[error("leaves its folder or has an empty component")]
    NotPlain,
    /// A component is `.git` in some letter case, which git itself reserves.
    #[error("has a .git component")]
    GitDir,
    /// The path has a control character, which could rewrite a terminal
    /// line when the path is printed.
    #[error("has a control character")]
    Control,
}

/// Checks that `path`, as git lists it, is a plain relative path that stays
/// inside the folder it is written to.
///
/// # Errors
///
/// Returns a [`PathError`] for the first problem found.
pub fn check_path<'a>(path: &'a [u8], limits: &Limits) -> Result<&'a str, PathError> {
    let path = std::str::from_utf8(path).map_err(|_| PathError::NotUtf8)?;
    if path.len() > limits.max_path_len {
        return Err(PathError::TooLong);
    }
    let mut depth = 0;
    for component in path.split('/') {
        check_component(component)?;
        depth += 1;
    }
    if depth > limits.max_depth {
        return Err(PathError::TooDeep);
    }
    Ok(path)
}

/// Checks one component of a path.
fn check_component(component: &str) -> Result<(), PathError> {
    if component.is_empty() || component == "." || component == ".." {
        return Err(PathError::NotPlain);
    }
    if component.eq_ignore_ascii_case(".git") {
        return Err(PathError::GitDir);
    }
    if component.chars().any(char::is_control) {
        return Err(PathError::Control);
    }
    Ok(())
}

/// What a checked folder holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TreeSummary {
    /// The number of files.
    pub files: usize,
    /// The total size of the files, in bytes.
    pub bytes: u64,
}

/// The error returned when a folder breaks a rule of [`check_tree`].
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum TreeError {
    /// An entry is a symbolic link.
    #[error("{} is a symbolic link", path.display())]
    Symlink {
        /// The entry.
        path: PathBuf,
    },
    /// An entry is neither a regular file nor a folder.
    #[error("{} is not a regular file or folder", path.display())]
    Special {
        /// The entry.
        path: PathBuf,
    },
    /// An entry's name or position breaks a path rule.
    #[error("{} {kind}", path.display())]
    Path {
        /// The entry.
        path: PathBuf,
        /// The rule broken.
        kind: PathError,
    },
    /// A file is larger than the limit.
    #[error("{} is larger than {limit} bytes", path.display())]
    FileTooLarge {
        /// The file.
        path: PathBuf,
        /// The limit.
        limit: u64,
    },
    /// The folder holds more files than the limit.
    #[error("the repository has more than {limit} files")]
    TooManyFiles {
        /// The limit.
        limit: usize,
    },
    /// The files add up to more than the limit.
    #[error("the repository's files add up to more than {limit} bytes")]
    TooLarge {
        /// The limit.
        limit: u64,
    },
    /// The folder could not be read.
    #[error("cannot read {}", path.display())]
    Io {
        /// The entry being read.
        path: PathBuf,
        /// The underlying error.
        #[source]
        source: io::Error,
    },
}

/// Checks every entry under `root` without following symbolic links: each
/// must be a regular file or a folder with a plain name, within the depth,
/// size and count limits.
///
/// motif runs this on the files it extracts from a repository before any
/// source reads them, so that a mistake in extraction cannot let anything
/// else through.
///
/// # Errors
///
/// Returns a [`TreeError`] for the first entry that breaks a rule.
pub fn check_tree(root: &Path, limits: &Limits) -> Result<TreeSummary, TreeError> {
    let mut summary = TreeSummary::default();
    let mut pending = vec![(root.to_path_buf(), 0_usize)];
    while let Some((dir, depth)) = pending.pop() {
        let io_error = |path: &Path| {
            let path = path.to_owned();
            move |source| TreeError::Io { path, source }
        };
        for entry in fs::read_dir(&dir).map_err(io_error(&dir))? {
            let entry = entry.map_err(io_error(&dir))?;
            let path = entry.path();
            let path_error = |kind| TreeError::Path {
                path: path.clone(),
                kind,
            };
            let name = entry.file_name();
            let name = name
                .to_str()
                .ok_or_else(|| path_error(PathError::NotUtf8))?;
            check_component(name).map_err(path_error)?;
            if depth + 1 > limits.max_depth {
                return Err(path_error(PathError::TooDeep));
            }
            let relative_len = path.as_os_str().len() - root.as_os_str().len() - 1;
            if relative_len > limits.max_path_len {
                return Err(path_error(PathError::TooLong));
            }

            let metadata = fs::symlink_metadata(&path).map_err(io_error(&path))?;
            let kind = metadata.file_type();
            if kind.is_symlink() {
                return Err(TreeError::Symlink { path });
            } else if kind.is_dir() {
                pending.push((path, depth + 1));
            } else if kind.is_file() {
                summary.files += 1;
                if summary.files > limits.max_files {
                    return Err(TreeError::TooManyFiles {
                        limit: limits.max_files,
                    });
                }
                if metadata.len() > limits.max_file_bytes {
                    return Err(TreeError::FileTooLarge {
                        path,
                        limit: limits.max_file_bytes,
                    });
                }
                summary.bytes += metadata.len();
                if summary.bytes > limits.max_total_bytes {
                    return Err(TreeError::TooLarge {
                        limit: limits.max_total_bytes,
                    });
                }
            } else {
                return Err(TreeError::Special { path });
            }
        }
    }
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::os::unix::fs::symlink;
    use tempfile::TempDir;

    fn small() -> Limits {
        Limits {
            max_files: 3,
            max_file_bytes: 10,
            max_total_bytes: 15,
            max_depth: 3,
            max_path_len: 40,
            ..Limits::default()
        }
    }

    #[test]
    fn accepts_plain_paths() {
        let limits = Limits::default();
        for path in [
            "colors.toml",
            "backgrounds/1-ocean.png",
            "a b/ü.txt",
            ".gitignore",
            "..x",
            ".github/workflows/ci.yml",
        ] {
            assert_eq!(check_path(path.as_bytes(), &limits), Ok(path), "{path}");
        }
    }

    #[test]
    fn refuses_paths_that_leave_the_folder() {
        let limits = small();
        for (path, error) in [
            (&b""[..], PathError::NotPlain),
            (b"/etc/passwd", PathError::NotPlain),
            (b"../x", PathError::NotPlain),
            (b"a/../../x", PathError::NotPlain),
            (b"a/./x", PathError::NotPlain),
            (b"a//x", PathError::NotPlain),
            (b"a/", PathError::NotPlain),
            (b".git/hooks/post-checkout", PathError::GitDir),
            (b"a/.GIT/config", PathError::GitDir),
            (b"a\nb", PathError::Control),
            (b"a\x1b[2Jb", PathError::Control),
            (b"\xff", PathError::NotUtf8),
            (b"a/b/c/d", PathError::TooDeep),
        ] {
            assert_eq!(check_path(path, &limits), Err(error), "{path:?}");
        }
        let long = "a".repeat(41);
        assert_eq!(
            check_path(long.as_bytes(), &limits),
            Err(PathError::TooLong)
        );
    }

    #[test]
    fn checks_a_plain_tree() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path();
        fs::create_dir_all(root.join("a/b")).unwrap();
        fs::write(root.join("x"), "12345").unwrap();
        fs::write(root.join("a/b/y"), "1234567890").unwrap();
        assert_eq!(
            check_tree(root, &small()).unwrap(),
            TreeSummary {
                files: 2,
                bytes: 15
            }
        );
    }

    #[test]
    fn refuses_symlinks_anywhere() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path();
        fs::create_dir(root.join("a")).unwrap();
        symlink("/etc", root.join("a/etc")).unwrap();
        assert!(matches!(
            check_tree(root, &small()),
            Err(TreeError::Symlink { .. })
        ));
    }

    #[test]
    fn refuses_special_files() {
        let tmp = TempDir::new().unwrap();
        let made = std::process::Command::new("mkfifo")
            .arg(tmp.path().join("fifo"))
            .status()
            .unwrap();
        assert!(made.success());
        assert!(matches!(
            check_tree(tmp.path(), &small()),
            Err(TreeError::Special { .. })
        ));
    }

    #[test]
    fn enforces_the_limits() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path();
        fs::write(root.join("big"), "12345678901").unwrap();
        assert!(matches!(
            check_tree(root, &small()),
            Err(TreeError::FileTooLarge { limit: 10, .. })
        ));
        fs::write(root.join("big"), "1234567890").unwrap();
        fs::write(root.join("more"), "1234567890").unwrap();
        assert!(matches!(
            check_tree(root, &small()),
            Err(TreeError::TooLarge { limit: 15 })
        ));
        fs::remove_file(root.join("big")).unwrap();
        for name in ["1", "2", "3"] {
            fs::write(root.join(name), "").unwrap();
        }
        assert!(matches!(
            check_tree(root, &small()),
            Err(TreeError::TooManyFiles { limit: 3 })
        ));
    }

    #[test]
    fn enforces_the_depth() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path();
        fs::create_dir_all(root.join("a/b/c")).unwrap();
        check_tree(root, &small()).unwrap();
        fs::create_dir(root.join("a/b/c/d")).unwrap();
        assert!(matches!(
            check_tree(root, &small()),
            Err(TreeError::Path {
                kind: PathError::TooDeep,
                ..
            })
        ));
    }

    proptest! {
        #[test]
        fn accepted_paths_stay_inside(bytes in prop::collection::vec(
            prop::sample::select(vec![b'a', b'.', b'/', b'\n', 0xff, b'G']), 0..24)
        ) {
            let limits = Limits::default();
            if let Ok(path) = check_path(&bytes, &limits) {
                let path = Path::new(path);
                prop_assert!(path.is_relative());
                prop_assert!(path.components().all(|c| matches!(c, std::path::Component::Normal(_))));
                prop_assert_eq!(path.components().count(), path.to_str().unwrap().split('/').count());
                prop_assert!(!path.components().any(|c| c.as_os_str().eq_ignore_ascii_case(".git")));
            }
        }

        #[test]
        fn never_panics(s in "\\PC{0,64}") {
            let _ = check_path(s.as_bytes(), &Limits::default());
        }
    }
}
