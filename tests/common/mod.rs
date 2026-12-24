//! Shared helpers for integration tests.
//!
//! Every test runs the real `kit` binary against a temporary repository with
//! an isolated HOME so the user's own Git configuration is never touched.
//! `git` is used only as an independent oracle to verify compatibility.

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use tempfile::TempDir;

pub const KIT: &str = env!("CARGO_BIN_EXE_kit");

pub struct Env {
    /// Holds repositories, remotes and scratch directories.
    pub root: TempDir,
    /// Isolated HOME with no user Git identity.
    pub home: TempDir,
    /// Main repository path (`<root>/repo`).
    pub repo: PathBuf,
}

impl Env {
    pub fn new() -> Env {
        let root = TempDir::new().expect("tempdir");
        let home = TempDir::new().expect("home tempdir");
        let repo = root.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        Env { root, home, repo }
    }

    /// An empty environment where the repository has not been created yet.
    pub fn bare_env() -> Env {
        Env::new()
    }

    pub fn path(&self, rel: &str) -> PathBuf {
        self.repo.join(rel)
    }

    fn configure(&self, cmd: &mut Command) {
        cmd.env("HOME", self.home.path())
            .env("XDG_CONFIG_HOME", self.home.path().join(".config"))
            .env("XDG_CACHE_HOME", self.home.path().join(".cache"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("LC_ALL", "C")
            .env("TZ", "UTC")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .env_remove("KIT_EDITOR")
            .env_remove("KIT_THEME")
            .env_remove("KIT_MOUSE")
            .env_remove("KIT_PULL_STRATEGY")
            .env_remove("KIT_DEFAULT_BRANCH")
            .env_remove("KIT_CONFIG_FILE")
            .env_remove("EDITOR")
            .env_remove("VISUAL")
            .stdin(Stdio::null());
    }

    /// Run the `kit` binary in `cwd`.
    pub fn kit_in(&self, cwd: &Path, args: &[&str]) -> Output {
        let mut cmd = Command::new(KIT);
        self.configure(&mut cmd);
        cmd.current_dir(cwd);
        cmd.args(args);
        cmd.output().expect("run kit")
    }

    /// Run `kit` in the main repository.
    pub fn kit(&self, args: &[&str]) -> Output {
        self.kit_in(&self.repo, args)
    }

    /// Run `kit` in the main repository with extra environment variables.
    pub fn kit_env(&self, args: &[&str], envs: &[(&str, &str)]) -> Output {
        let mut cmd = Command::new(KIT);
        self.configure(&mut cmd);
        cmd.current_dir(&self.repo);
        cmd.args(args);
        for (k, v) in envs {
            cmd.env(k, v);
        }
        cmd.output().expect("run kit")
    }

    /// Run `kit` in `cwd` with extra environment variables.
    pub fn kit_in_env(&self, cwd: &Path, args: &[&str], envs: &[(&str, &str)]) -> Output {
        let mut cmd = Command::new(KIT);
        self.configure(&mut cmd);
        cmd.current_dir(cwd);
        cmd.args(args);
        for (k, v) in envs {
            cmd.env(k, v);
        }
        cmd.output().expect("run kit")
    }

    /// Run `kit` in the main repository, requiring success, returning stdout.
    pub fn ok(&self, args: &[&str]) -> String {
        let out = self.kit(args);
        assert!(
            out.status.success(),
            "kit {:?} failed with {:?}\nstdout:\n{}\nstderr:\n{}",
            args,
            out.status.code(),
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).to_string()
    }

    /// Run `kit` expecting a specific exit code; returns (stdout, stderr).
    pub fn fail_code(&self, args: &[&str], code: i32) -> (String, String) {
        let out = self.kit(args);
        assert_eq!(
            out.status.code(),
            Some(code),
            "kit {:?} exit code mismatch\nstdout:\n{}\nstderr:\n{}",
            args,
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        (
            String::from_utf8_lossy(&out.stdout).to_string(),
            String::from_utf8_lossy(&out.stderr).to_string(),
        )
    }

    /// Run `git` in `cwd` (oracle only).
    pub fn git_in(&self, cwd: &Path, args: &[&str]) -> Output {
        let mut cmd = Command::new("git");
        self.configure(&mut cmd);
        cmd.current_dir(cwd);
        cmd.args(args);
        cmd.output().expect("run git")
    }

    /// Run `git` in the main repository, requiring success.
    pub fn git(&self, args: &[&str]) -> String {
        let out = self.git_in(&self.repo, args);
        assert!(
            out.status.success(),
            "git {:?} failed\nstdout:\n{}\nstderr:\n{}",
            args,
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).to_string()
    }

    /// Create the main repository with `kit init` and a local identity.
    pub fn init_repo(&self) {
        std::fs::create_dir_all(&self.repo).unwrap();
        self.ok(&["init"]);
        self.set_identity(&self.repo);
    }

    pub fn set_identity(&self, dir: &Path) {
        let out = self.kit_in(dir, &["config", "set", "user.name", "Kit Tester"]);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let out = self.kit_in(dir, &["config", "set", "user.email", "tester@example.com"]);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    pub fn write(&self, rel: &str, contents: &str) {
        let p = self.repo.join(rel);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(p, contents).unwrap();
    }

    pub fn write_in(&self, dir: &Path, rel: &str, contents: &str) {
        let p = dir.join(rel);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(p, contents).unwrap();
    }

    pub fn read(&self, rel: &str) -> String {
        std::fs::read_to_string(self.repo.join(rel)).unwrap()
    }

    /// Stage everything and commit with the given message.
    pub fn commit_all(&self, msg: &str) -> String {
        self.ok(&["add", "."]);
        self.ok(&["commit", "-m", msg]);
        self.git(&["rev-parse", "HEAD"]).trim().to_string()
    }

    /// Create an initial commit with a single tracked file.
    pub fn seed_commit(&self) -> String {
        self.write("README.md", "hello\n");
        self.commit_all("initial commit")
    }

    /// Create a bare repository at `<root>/<name>.git` with the given HEAD branch.
    pub fn bare_remote(&self, name: &str, head: &str) -> PathBuf {
        let path = self.root.path().join(format!("{name}.git"));
        let out = Command::new("git")
            .args(["init", "--bare", "-q", "-b", head])
            .arg(&path)
            .env("HOME", self.home.path())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .expect("git init --bare");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        path
    }

    /// Clone `<url>` into `<root>/<name>` with `kit clone`.
    pub fn clone_to(&self, url: &Path, name: &str) -> PathBuf {
        let dest = self.root.path().join(name);
        let out = self.kit_in(
            self.root.path(),
            &["clone", url.to_str().unwrap(), dest.to_str().unwrap()],
        );
        assert!(
            out.status.success(),
            "clone failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        self.set_identity(&dest);
        dest
    }
}

pub fn parse_json(s: &str) -> serde_json::Value {
    serde_json::from_str(s).unwrap_or_else(|e| panic!("invalid JSON: {e}\n{s}"))
}
