use std::path::PathBuf;
use std::process::{Command, Output};

fn questport(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_questport")).args(args).output().unwrap()
}

struct TempFile(PathBuf);

impl TempFile {
    fn new(name: &str, contents: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("questport-cli-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, contents).unwrap();
        TempFile(path)
    }

    fn path(&self) -> &str {
        self.0.to_str().unwrap()
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

#[test]
fn version() {
    let o = questport(&["--version"]);
    assert!(o.status.success());
    assert!(stdout(&o).contains(env!("CARGO_PKG_VERSION")));
}

#[test]
fn check_passes() {
    let f = TempFile::new(
        "pass.json",
        r#"{"platform": "android", "build_bytes": 10, "build_raw_bytes": 0}"#,
    );
    let o = questport(&["check", f.path()]);
    assert_eq!(o.status.code(), Some(0));
    assert!(stdout(&o).contains("upload estimate: 0.0 MB (from the last build)"), "{}", stdout(&o));
}

#[test]
fn check_fails_over_the_limit() {
    let f = TempFile::new(
        "over.json",
        r#"{"platform": "android", "build_bytes": 120000000, "build_raw_bytes": 0}"#,
    );
    let o = questport(&["check", f.path()]);
    assert_eq!(o.status.code(), Some(1));
    assert!(stdout(&o).contains("error upload-size"), "{}", stdout(&o));
}

#[test]
fn check_reports_bad_input() {
    let o = questport(&["check", "does-not-exist.json"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&o.stderr).starts_with("questport: "));

    let pc = TempFile::new("pc.json", r#"{"platform": "pc"}"#);
    assert_eq!(questport(&["check", pc.path()]).status.code(), Some(2));
}

#[test]
fn command_is_required() {
    assert_eq!(questport(&[]).status.code(), Some(2));
}
