//! How a connection reaches `rgv-serve`: normally an `ssh` process (ADR 0010, "Transport"); in
//! tests a local `rgv-serve` process or an in-process server.

use std::{
    io::{self, Read, Write},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    thread,
};

use crate::location::Target;

/// Set in the environment of the askpass program `ssh` runs, so RGV recognises that it was
/// started to ask the user something rather than to open a window.
pub const ASKPASS_MARKER: &str = "RGV_SSH_ASKPASS";

/// Bytes of the transport's diagnostics (`ssh`'s stderr) kept for error messages.
const DIAGNOSTIC_BYTES: usize = 4096;

/// One open byte stream to a server.
pub struct Link {
    pub reader: Box<dyn Read + Send>,
    pub writer: Box<dyn Write + Send>,
    /// The process behind the link, killed when the connection is dropped.
    pub child: Option<Child>,
    /// The tail of the transport's own messages (`ssh`'s stderr), for errors.
    pub diagnostics: Arc<Mutex<Vec<u8>>>,
}

/// Opens links to servers.
pub trait Connector: Send + Sync {
    /// Starts `rgv-serve --stdio` on `target` and returns its stdin and stdout.
    ///
    /// # Errors
    /// When the transport cannot be started at all (no `ssh` program, for example). A server
    /// that cannot be reached shows up later, as a link that closes before the handshake.
    fn connect(&self, target: &Target) -> io::Result<Link>;
}

/// The command that starts `rgv-serve` on a host, as the remote shell will run it.
pub type ServerCommand = Arc<dyn Fn(&Target) -> String + Send + Sync>;

/// Connects with the system's `ssh`, so the user's keys, agent, `~/.ssh/config`, jump hosts and
/// connection sharing all apply.
pub struct SshConnector {
    pub program: String,
    pub server_command: ServerCommand,
    /// A program `ssh` runs to ask the user for a password, a one-time code or whether to
    /// trust a new host key (`SSH_ASKPASS`, forced). `None` allows only logins that need no
    /// answer (keys, agent, Kerberos): `ssh` then runs in batch mode.
    pub askpass: Option<std::path::PathBuf>,
}

impl SshConnector {
    /// `ssh`, running the command in `RGV_SERVE_COMMAND` (default `rgv-serve`) on every host.
    #[must_use]
    pub fn from_environment() -> Self {
        let command = std::env::var("RGV_SERVE_COMMAND")
            .ok()
            .filter(|command| !command.trim().is_empty())
            .unwrap_or_else(|| "rgv-serve".to_owned());
        Self {
            program: std::env::var("RGV_SSH").unwrap_or_else(|_| "ssh".to_owned()),
            server_command: Arc::new(move |_| command.clone()),
            askpass: None,
        }
    }

    /// The arguments given to `ssh` for `target`.
    #[must_use]
    pub fn arguments(&self, target: &Target) -> Vec<String> {
        let mut arguments = vec!["-T".to_owned()];
        if self.askpass.is_none() {
            // Without an askpass program a prompt would wait on a terminal RGV does not have:
            // only logins that need no answer are allowed.
            arguments.push("-o".to_owned());
            arguments.push("BatchMode=yes".to_owned());
        }
        arguments.extend([
            "-o".to_owned(),
            "ServerAliveInterval=15".to_owned(),
            "-o".to_owned(),
            "ServerAliveCountMax=4".to_owned(),
        ]);
        if let Some(port) = target.port {
            arguments.push("-p".to_owned());
            arguments.push(port.to_string());
        }
        arguments.push(match &target.user {
            Some(user) => format!("{user}@{}", target.host),
            None => target.host.clone(),
        });
        arguments.push("--".to_owned());
        arguments.push(format!("{} --stdio", (self.server_command)(target)));
        arguments
    }
}

impl Connector for SshConnector {
    fn connect(&self, target: &Target) -> io::Result<Link> {
        let mut command = Command::new(&self.program);
        command.args(self.arguments(target));
        if let Some(askpass) = &self.askpass {
            // OpenSSH 8.4 and later use the program even without DISPLAY when told to;
            // older versions need DISPLAY set.
            command
                .env("SSH_ASKPASS", askpass)
                .env("SSH_ASKPASS_REQUIRE", "force")
                .env(ASKPASS_MARKER, "1");
            if std::env::var_os("DISPLAY").is_none() {
                command.env("DISPLAY", ":0");
            }
        }
        spawn(command)
    }
}

/// Runs a local program as the server: `rgv-serve --stdio` without `ssh`. For tests and for
/// serving files on the same machine through the same code path.
pub struct ProcessConnector {
    pub program: std::path::PathBuf,
}

impl Connector for ProcessConnector {
    fn connect(&self, _target: &Target) -> io::Result<Link> {
        let mut command = Command::new(&self.program);
        command.arg("--stdio");
        spawn(command)
    }
}

fn spawn(mut command: Command) -> io::Result<Link> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let stdin = child.stdin.take().expect("stdin was piped");
    let stdout = child.stdout.take().expect("stdout was piped");
    let mut stderr = child.stderr.take().expect("stderr was piped");
    let diagnostics = Arc::new(Mutex::new(Vec::new()));
    let tail = Arc::clone(&diagnostics);
    thread::Builder::new()
        .name("rgv-remote-diagnostics".into())
        .spawn(move || {
            let mut buffer = [0_u8; 1024];
            while let Ok(read) = stderr.read(&mut buffer) {
                if read == 0 {
                    break;
                }
                let mut tail = tail
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                tail.extend_from_slice(&buffer[..read]);
                let excess = tail.len().saturating_sub(DIAGNOSTIC_BYTES);
                tail.drain(..excess);
            }
        })?;
    Ok(Link {
        reader: Box::new(stdout),
        writer: Box::new(stdin),
        child: Some(child),
        diagnostics,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssh_is_asked_for_the_target_and_the_server_command() {
        let connector = SshConnector {
            program: "ssh".to_owned(),
            server_command: Arc::new(|_| "/opt/rgv/bin/rgv-serve".to_owned()),
            askpass: None,
        };
        let target = Target {
            user: Some("me".to_owned()),
            host: "cluster".to_owned(),
            port: Some(2222),
        };
        let arguments = connector.arguments(&target);
        assert_eq!(arguments[0], "-T");
        assert!(arguments.contains(&"BatchMode=yes".to_owned()));
        let tail = &arguments[arguments.len() - 5..];
        assert_eq!(
            tail,
            [
                "-p",
                "2222",
                "me@cluster",
                "--",
                "/opt/rgv/bin/rgv-serve --stdio"
            ]
        );
        // With a program to ask the user, ssh may prompt.
        let mut connector = connector;
        connector.askpass = Some("/Applications/RGV.app/Contents/MacOS/rgv-desktop".into());
        assert!(
            !connector
                .arguments(&target)
                .contains(&"BatchMode=yes".to_owned())
        );
    }
}
