use assert_cmd::Command;
use predicates::prelude::*;
use std::fs;
use std::io::{Read, Write};
use std::process::Stdio;
use std::time::Duration;
use tempfile::TempDir;

fn logscope(dir: &TempDir) -> Command {
    let mut cmd = Command::cargo_bin("logscope").unwrap();
    cmd.current_dir(dir.path());
    cmd
}

fn logs() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("api.log"),
        concat!(
            r#"{"time":"2026-12-01T10:00:00.000Z","level":"info","msg":"GET /health","status":200}"#, "\n",
            r#"{"time":"2026-12-01T10:00:02.000Z","level":"error","msg":"upstream timeout","status":504}"#, "\n",
            r#"{"time":"2026-12-01T10:00:04.000Z","level":"warn","msg":"slow request","status":200,"ms":1900}"#, "\n",
        ),
    )
    .unwrap();
    fs::write(
        dir.path().join("worker.log"),
        "ts=2026-12-01T10:00:01.000Z level=info msg=\"job done\" job=email\n\
         ts=2026-12-01T10:00:03.000Z level=error msg=\"job failed\" job=charge err=\"card declined\"\n",
    )
    .unwrap();
    dir
}

#[test]
fn help_has_examples() {
    let dir = logs();
    logscope(&dir)
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("Examples:"))
        .stdout(predicate::str::contains("--where"));
}

#[test]
fn print_mode_merges_files_by_time() {
    let dir = logs();
    let out = logscope(&dir)
        .args(["api.log", "worker.log", "--print", "--color", "never"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let text = String::from_utf8(out).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 5);
    assert_eq!(
        lines[0],
        "10:00:00.000 INFO  api.log GET /health  status=200"
    );
    assert_eq!(
        lines[1],
        "10:00:01.000 INFO  worker.log job done  job=email"
    );
    assert!(lines[3].contains("ERROR worker.log job failed  job=charge  err=card declined"));
}

#[test]
fn filters_level_field_and_regex() {
    let dir = logs();
    logscope(&dir)
        .args([
            "api.log",
            "worker.log",
            "-p",
            "--color",
            "never",
            "-l",
            "error",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("upstream timeout"))
        .stdout(predicate::str::contains("job failed"))
        .stdout(predicate::str::contains("GET /health").not());
    logscope(&dir)
        .args([
            "api.log",
            "-p",
            "--color",
            "never",
            "-w",
            "status=200",
            "-w",
            "ms~19",
        ])
        .assert()
        .success()
        .stdout("10:00:04.000 WARN  slow request  status=200  ms=1900\n");
    logscope(&dir)
        .args([
            "api.log",
            "worker.log",
            "-p",
            "--color",
            "never",
            "-g",
            "TIMEOUT|DECLINED",
        ])
        .assert()
        .success()
        .stdout(predicate::str::is_empty());
    logscope(&dir)
        .args([
            "api.log",
            "worker.log",
            "-p",
            "--color",
            "never",
            "-g",
            "timeout|declined",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("upstream timeout"))
        .stdout(predicate::str::contains("card declined"));
}

#[test]
fn json_lines_output() {
    let dir = logs();
    let out = logscope(&dir)
        .args(["worker.log", "--print", "--json"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let first: serde_json::Value =
        serde_json::from_str(String::from_utf8(out).unwrap().lines().next().unwrap()).unwrap();
    assert_eq!(first["file"], "worker.log");
    assert_eq!(first["format"], "logfmt");
    assert_eq!(first["level"], "info");
    assert_eq!(first["message"], "job done");
}

#[test]
fn stats_command() {
    let dir = logs();
    logscope(&dir)
        .args(["stats", "api.log", "worker.log"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Total 5 lines"))
        .stdout(predicate::str::contains("Top warnings/errors"));
    let out = logscope(&dir)
        .args(["stats", "api.log", "worker.log", "--json"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let v: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(v["total"], 5);
    assert_eq!(v["by_level"]["error"], 2);
    assert_eq!(v["by_source"], serde_json::json!([3, 2]));
}

#[test]
fn snapshot_renders_tui_with_keys() {
    let dir = logs();
    logscope(&dir)
        .args([
            "snapshot",
            "api.log",
            "worker.log",
            "--plain",
            "--width",
            "120",
            "--height",
            "24",
        ])
        .args(["--keys", "lll"])
        .assert()
        .success()
        .stdout(predicate::str::contains("level≥WARN"))
        .stdout(predicate::str::contains("3 / 5 lines"))
        .stdout(predicate::str::contains("Top warnings/errors"));
}

#[test]
fn follow_prints_appended_lines() {
    let dir = logs();
    let path = dir.path().join("live.log");
    fs::write(&path, "").unwrap();
    let mut child = std::process::Command::new(assert_cmd::cargo::cargo_bin("logscope"))
        .current_dir(dir.path())
        .args([
            "live.log",
            "--print",
            "--follow",
            "--color",
            "never",
            "--interval",
            "50",
            "-l",
            "warn",
        ])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_millis(800));
    let mut f = fs::OpenOptions::new().append(true).open(&path).unwrap();
    writeln!(f, "level=info msg=\"hidden by filter\" n=1").unwrap();
    writeln!(f, "level=error msg=\"disk full\" mount=/var").unwrap();
    drop(f);
    std::thread::sleep(Duration::from_millis(1500));
    child.kill().unwrap();
    child.wait().unwrap();
    let mut out = String::new();
    child
        .stdout
        .take()
        .unwrap()
        .read_to_string(&mut out)
        .unwrap();
    assert!(out.contains("ERROR disk full  mount=/var"), "{out}");
    assert!(!out.contains("hidden by filter"));
}

#[test]
fn errors() {
    let dir = logs();
    logscope(&dir)
        .args(["missing.log", "-p"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("no such file"));
    logscope(&dir)
        .args(["api.log", "-p", "-w", "nonsense"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("invalid field filter"));
    logscope(&dir)
        .args(["api.log", "-p", "-g", "("])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("invalid regex"));
}

#[test]
fn reads_stdin_in_print_mode_and_stats() {
    let dir = logs();
    let input =
        "{\"level\":\"info\",\"msg\":\"ok\"}\nlevel=error msg=\"boom\" code=7\nplain WARN line\n";
    logscope(&dir)
        .args(["-", "-p", "--color", "never", "-l", "warn"])
        .write_stdin(input)
        .assert()
        .success()
        .stdout("ERROR boom  code=7\nWARN  plain WARN line\n");
    logscope(&dir)
        .args(["stats", "-", "--json"])
        .write_stdin(input)
        .assert()
        .success()
        .stdout(predicate::str::contains("\"total\": 3"))
        .stdout(predicate::str::contains("\"stdin\""));
    logscope(&dir)
        .args(["-", "api.log", "-p"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("cannot be combined"));
}
