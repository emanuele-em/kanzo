//! `kanzo connect` registers `kanzo mcp` with every coding agent it finds, through the agent's
//! own command. Kanzo never edits another program's config file: a wrong merge there would
//! break the agent.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Result, bail};

struct Agent {
    name: &'static str,
    cli: &'static str,
    /// Succeeds only when Kanzo is already registered. For an agent whose `add` would
    /// replace the entry without saying so.
    check: &'static [&'static str],
    /// The command that starts Kanzo is added after these.
    add: &'static [&'static str],
    /// How the agent ends its own options, if it needs to.
    separator: Option<&'static str>,
}

/// Only agents whose command was checked against their `--help` or their source. All three
/// write the user's config, so Kanzo is there in every folder.
const AGENTS: &[Agent] = &[
    Agent {
        name: "Claude Code",
        cli: "claude",
        check: &[],
        add: &["mcp", "add", "kanzo", "--scope", "user"],
        separator: Some("--"),
    },
    Agent {
        name: "Codex",
        cli: "codex",
        check: &["mcp", "get", "kanzo"],
        add: &["mcp", "add", "kanzo"],
        separator: Some("--"),
    },
    // Its default scope is the project, and it has no command to ask for one server.
    Agent {
        name: "Gemini CLI",
        cli: "gemini",
        check: &[],
        add: &["mcp", "add", "--scope", "user", "kanzo"],
        separator: None,
    },
];

/// npm installs an agent on Windows as `claude.cmd`, which `Command` doesn't find by its bare name.
const EXTENSIONS: &[&str] = if cfg!(windows) { &["exe", "cmd", "bat"] } else { &[""] };

fn find(cli: &str, path: &OsStr) -> Option<PathBuf> {
    std::env::split_paths(path)
        .flat_map(|dir| EXTENSIONS.iter().map(move |ext| dir.join(cli).with_extension(ext)))
        .find(|file| file.is_file())
}

enum Outcome {
    Connected,
    Already,
    Failed(String),
}

fn register(agent: &Agent, cli: &Path, kanzo: &OsStr) -> Outcome {
    if !agent.check.is_empty() && Command::new(cli).args(agent.check).output().is_ok_and(|out| out.status.success()) {
        return Outcome::Already;
    }
    let out = match Command::new(cli).args(agent.add).args(agent.separator).arg(kanzo).arg("mcp").output() {
        Ok(out) => out,
        Err(e) => return Outcome::Failed(e.to_string()),
    };
    if out.status.success() {
        return Outcome::Connected;
    }
    let [err, printed] = [out.stderr, out.stdout].map(|bytes| String::from_utf8_lossy(&bytes).trim().to_string());
    // Claude Code refuses a name it has: "MCP server kanzo already exists in user config".
    if err.contains("already exists") || printed.contains("already exists") {
        return Outcome::Already;
    }
    Outcome::Failed(if err.is_empty() { printed } else { err })
}

/// Connects the agents found in `path`, and returns what to tell the user and how many failed.
fn connect_in(path: &OsStr, exe: &Path, port: u16) -> (String, usize) {
    // The bare name survives an update that moves the program; the full path is for a Kanzo
    // that agents could not find otherwise.
    let on_path = find("kanzo", path).is_some();
    let kanzo = if on_path { OsStr::new("kanzo") } else { exe.as_os_str() };
    let mut report = String::new();
    let mut failed = 0;
    for agent in AGENTS {
        let outcome = match find(agent.cli, path) {
            None => "not installed".to_string(),
            Some(cli) => match register(agent, &cli, kanzo) {
                Outcome::Connected => "connected".to_string(),
                Outcome::Already => "already connected".to_string(),
                Outcome::Failed(why) => {
                    failed += 1;
                    format!("failed: {why}")
                }
            },
        };
        report += &format!("{}: {outcome}\n", agent.name);
    }
    if !on_path {
        report += &format!("\nkanzo is not on your PATH, so agents start it as {}.\n", exe.display());
    }
    report += &format!(
        "\nOther MCP clients: run `{} mcp`, or use the running board at http://localhost:{port}/mcp.\n\
         Restart your agents. Then ask: \"take the next task from kanzo and do it.\"",
        kanzo.display()
    );
    (report, failed)
}

pub fn connect(port: u16) -> Result<()> {
    let exe = crate::update::lasting(std::env::current_exe()?);
    let (report, failed) = connect_in(&std::env::var_os("PATH").unwrap_or_default(), &exe, port);
    println!("{report}");
    if failed > 0 {
        bail!("{failed} of your agents did not take Kanzo; add it with the command in the README");
    }
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    /// A stand-in for an agent's program: it writes each call's arguments to `<name>.log`.
    fn fake(dir: &Path, name: &str, body: &str) {
        let file = dir.join(name);
        std::fs::write(&file, format!("#!/bin/sh\necho \"$*\" >> \"$0.log\"\n{body}\n")).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn calls(dir: &Path, name: &str) -> Vec<String> {
        let log = std::fs::read_to_string(dir.join(format!("{name}.log"))).unwrap_or_default();
        log.lines().map(str::to_string).collect()
    }

    fn connect_to(dir: &Path) -> (String, usize) {
        connect_in(dir.as_os_str(), Path::new("/opt/kanzo/bin/kanzo"), 4353)
    }

    #[test]
    fn every_installed_agent_gets_its_own_add_command() {
        let tmp = tempfile::tempdir().unwrap();
        for cli in ["kanzo", "claude", "gemini"] {
            fake(tmp.path(), cli, "");
        }
        // Codex answers `get` with an error until the server is added.
        fake(tmp.path(), "codex", "[ \"$2\" != get ]");
        let (report, failed) = connect_to(tmp.path());
        assert_eq!(failed, 0);
        assert!(report.starts_with("Claude Code: connected\nCodex: connected\nGemini CLI: connected\n"), "{report}");
        assert!(report.contains("http://localhost:4353/mcp"), "{report}");
        assert!(report.ends_with("Then ask: \"take the next task from kanzo and do it.\""), "{report}");
        assert_eq!(calls(tmp.path(), "claude"), ["mcp add kanzo --scope user -- kanzo mcp"]);
        assert_eq!(calls(tmp.path(), "codex"), ["mcp get kanzo", "mcp add kanzo -- kanzo mcp"]);
        assert_eq!(calls(tmp.path(), "gemini"), ["mcp add --scope user kanzo kanzo mcp"]);
        assert!(calls(tmp.path(), "kanzo").is_empty());
    }

    #[test]
    fn a_second_run_says_already_connected_and_adds_nothing_twice() {
        let tmp = tempfile::tempdir().unwrap();
        fake(tmp.path(), "kanzo", "");
        fake(tmp.path(), "claude", "echo 'MCP server kanzo already exists in user config' >&2; exit 1");
        fake(tmp.path(), "codex", "");
        let (report, failed) = connect_to(tmp.path());
        assert_eq!(failed, 0);
        assert!(
            report.starts_with("Claude Code: already connected\nCodex: already connected\nGemini CLI: not installed\n"),
            "{report}"
        );
        assert_eq!(calls(tmp.path(), "codex"), ["mcp get kanzo"]);
    }

    #[test]
    fn an_agent_that_refuses_is_reported_with_its_own_error() {
        let tmp = tempfile::tempdir().unwrap();
        fake(tmp.path(), "kanzo", "");
        fake(tmp.path(), "claude", "echo 'not allowed by enterprise policy' >&2; exit 1");
        fake(tmp.path(), "gemini", "");
        let (report, failed) = connect_to(tmp.path());
        assert_eq!(failed, 1);
        assert!(report.contains("Claude Code: failed: not allowed by enterprise policy\n"), "{report}");
        // One agent's refusal doesn't stop the next.
        assert!(report.contains("Codex: not installed\nGemini CLI: connected\n"), "{report}");
    }

    #[test]
    fn a_kanzo_that_is_not_on_the_path_is_registered_by_its_full_path() {
        let tmp = tempfile::tempdir().unwrap();
        fake(tmp.path(), "claude", "");
        let (report, _) = connect_to(tmp.path());
        assert_eq!(calls(tmp.path(), "claude"), ["mcp add kanzo --scope user -- /opt/kanzo/bin/kanzo mcp"]);
        assert!(report.contains("kanzo is not on your PATH, so agents start it as /opt/kanzo/bin/kanzo."), "{report}");
        assert!(report.contains("run `/opt/kanzo/bin/kanzo mcp`"), "{report}");
    }

    #[test]
    fn no_agent_installed_still_says_how_to_connect_one() {
        let tmp = tempfile::tempdir().unwrap();
        fake(tmp.path(), "kanzo", "");
        let (report, failed) = connect_to(tmp.path());
        assert_eq!(failed, 0);
        assert!(report.starts_with("Claude Code: not installed\nCodex: not installed\nGemini CLI: not installed\n"));
        assert!(report.contains("Other MCP clients: run `kanzo mcp`"), "{report}");
    }
}
