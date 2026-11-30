//! RGV as `ssh`'s askpass program (ADR 0010, phase 2).
//!
//! When RGV connects to a server, `ssh` may need to ask the user something: a password, a
//! one-time code, or whether to trust a host key it has not seen before. RGV has no terminal,
//! so it points `SSH_ASKPASS` at its own executable. `ssh` then runs RGV with the question as
//! its only argument and [`ASKPASS_MARKER`] in the environment; RGV shows the question in the
//! platform's own dialog, prints the answer for `ssh` and exits, without opening a window.

use std::{
    io::Write as _,
    process::{Command, ExitCode, Stdio},
};

use rgv_remote_client::ASKPASS_MARKER;

/// What `ssh` wants: an answer typed by the user, or a yes/no confirmation
/// (`SSH_ASKPASS_PROMPT=confirm`, for example an agent key that needs confirming).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Question {
    Secret,
    Text,
    Confirm,
}

fn question(prompt: &str, kind: Option<&str>) -> Question {
    if kind == Some("confirm") {
        return Question::Confirm;
    }
    let lower = prompt.to_ascii_lowercase();
    // A host-key question is answered in the clear ("yes" or a fingerprint).
    if lower.contains("(yes/no") || lower.contains("continue connecting") {
        return Question::Text;
    }
    if [
        "password",
        "passphrase",
        "passcode",
        "pin",
        "code",
        "token",
        "otp",
        "response",
    ]
    .iter()
    .any(|word| lower.contains(word))
    {
        Question::Secret
    } else {
        Question::Text
    }
}

/// Runs the askpass mode when `ssh` started this process for it; `None` otherwise.
pub(crate) fn run_if_requested() -> Option<ExitCode> {
    std::env::var_os(ASKPASS_MARKER)?;
    let prompt = std::env::args_os().nth(1).map_or_else(
        || "ssh needs an answer:".to_owned(),
        |prompt| prompt.to_string_lossy().into_owned(),
    );
    let kind = std::env::var("SSH_ASKPASS_PROMPT").ok();
    let question = question(&prompt, kind.as_deref());
    Some(match ask(&prompt, question) {
        Some(answer) => {
            let mut stdout = std::io::stdout();
            if question != Question::Confirm {
                let _ = writeln!(stdout, "{answer}");
            }
            ExitCode::SUCCESS
        }
        None => ExitCode::FAILURE,
    })
}

/// Runs `program` and returns its first line of output when it succeeded. Used by the Unix dialogs.
#[cfg_attr(not(unix), allow(dead_code))]
fn answer_from(mut command: Command) -> Option<String> {
    let output = command
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    Some(text.lines().next().unwrap_or_default().to_owned())
}

#[cfg(target_os = "macos")]
fn ask(prompt: &str, question: Question) -> Option<String> {
    // The prompt travels as an argument, never inside the script text.
    let script = match question {
        Question::Secret => {
            "on run argv\n display dialog (item 1 of argv) default answer \"\" with hidden answer \
             with title \"RGV: connecting to a server\" with icon note\n return text returned of \
             result\nend run"
        }
        Question::Text => {
            "on run argv\n display dialog (item 1 of argv) default answer \"\" with title \"RGV: \
             connecting to a server\" with icon note\n return text returned of result\nend run"
        }
        Question::Confirm => {
            "on run argv\n display dialog (item 1 of argv) buttons {\"No\", \"Yes\"} default \
             button \"Yes\" cancel button \"No\" with title \"RGV: connecting to a server\"\n \
             return \"yes\"\nend run"
        }
    };
    let mut command = Command::new("osascript");
    command.arg("-e").arg(script).arg(prompt);
    answer_from(command)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn ask(prompt: &str, question: Question) -> Option<String> {
    let title = "RGV: connecting to a server";
    let available = |program: &str| {
        std::env::var_os("PATH").is_some_and(|path| {
            std::env::split_paths(&path).any(|directory| directory.join(program).is_file())
        })
    };
    if available("zenity") {
        let mut command = Command::new("zenity");
        command.arg(format!("--title={title}"));
        match question {
            Question::Secret => command.args(["--entry", "--hide-text"]),
            Question::Text => command.arg("--entry"),
            Question::Confirm => command.arg("--question"),
        };
        command.arg(format!("--text={prompt}"));
        return answer_from(command);
    }
    if available("kdialog") {
        let mut command = Command::new("kdialog");
        command.arg("--title").arg(title);
        match question {
            Question::Secret => command.arg("--password"),
            Question::Text => command.arg("--inputbox"),
            Question::Confirm => command.arg("--yesno"),
        };
        command.arg(prompt);
        return answer_from(command);
    }
    // The askpass programs distributions ship with OpenSSH.
    for program in [
        "/usr/libexec/openssh/ssh-askpass",
        "/usr/lib/ssh/ssh-askpass",
        "/usr/lib/openssh/gnome-ssh-askpass",
        "/usr/bin/ssh-askpass",
    ] {
        if std::path::Path::new(program).is_file() {
            let mut command = Command::new(program);
            command.arg(prompt);
            command.env_remove(ASKPASS_MARKER);
            return answer_from(command);
        }
    }
    None
}

#[cfg(not(unix))]
fn ask(_prompt: &str, _question: Question) -> Option<String> {
    None
}

/// The askpass program to give `ssh`: this executable, on systems where RGV can ask.
pub(crate) fn program() -> Option<std::path::PathBuf> {
    if cfg!(unix) {
        std::env::current_exe().ok()
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn questions_are_classified_from_ssh_prompts() {
        assert_eq!(
            question("coultoa@login006's password: ", None),
            Question::Secret
        );
        assert_eq!(
            question(
                "Enter passphrase for key '/home/me/.ssh/id_ed25519': ",
                None
            ),
            Question::Secret
        );
        assert_eq!(question("Verification code: ", None), Question::Secret);
        assert_eq!(
            question(
                "The authenticity of host 'login006' can't be established.\nAre you sure you \
                 want to continue connecting (yes/no/[fingerprint])? ",
                None
            ),
            Question::Text
        );
        assert_eq!(
            question("Allow use of key id_ed25519?", Some("confirm")),
            Question::Confirm
        );
    }
}
